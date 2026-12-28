use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use prost::Message as _;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tokio_tungstenite::tungstenite::Message;

use crate::Error;
use crate::event::{Event, Host, StopReason};
use crate::net::{Net, Ws};
use crate::proto::webcast::im;

/// When to reconnect.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Reconnect {
    /// Never: the first failure or drop ends the session.
    Never,
    /// After a drop during the LIVE, retry after `start`, doubling up to `max` while attempts fail. A failed first
    /// attempt, the end of the LIVE, or a retry that finds the channel offline ends the session.
    Backoff { start: Duration, max: Duration },
    /// Always retry after this interval, including a failed first attempt and after the LIVE ends (waits for the next
    /// LIVE).
    Every(Duration),
}

impl Default for Reconnect {
    fn default() -> Self {
        Reconnect::Backoff { start: Duration::from_secs(5), max: Duration::from_secs(60) }
    }
}

impl Reconnect {
    fn delay(self, retry: u32) -> Option<Duration> {
        match self {
            Reconnect::Never => None,
            Reconnect::Backoff { start, max } => Some(start.saturating_mul(1 << retry.min(16)).min(max)),
            Reconnect::Every(d) => Some(d),
        }
    }
}

/// Settings for listening to one channel.
///
/// ```no_run
/// # async fn demo() {
/// let mut live = tiktok_live::Client::new("channel").start();
/// while let Some(ev) = live.next().await {
///     if let tiktok_live::Event::Chat(c) = ev {
///         println!("{}: {}", c.user.name(), c.content);
///     }
/// }
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Client {
    handle: String,
    reconnect: Reconnect,
    proxy: Option<String>,
    dump: Option<PathBuf>,
}

impl Client {
    /// `handle`: the channel's @handle, with or without the @.
    pub fn new(handle: impl Into<String>) -> Self {
        let handle = handle.into();
        Client {
            handle: handle.trim_start_matches('@').to_string(),
            reconnect: Reconnect::default(),
            proxy: None,
            dump: None,
        }
    }
    /// Reconnect policy (default: [`Reconnect::default`], backoff 5 → 60 seconds).
    pub fn reconnect(mut self, r: Reconnect) -> Self {
        self.reconnect = r;
        self
    }
    /// Route all traffic through an HTTP proxy: `http://host:port` or `http://user:pass@host:port`. The WebSocket goes
    /// through an HTTP `CONNECT` tunnel. Other schemes fail every attempt with [`Error::Other`].
    pub fn proxy(mut self, url: impl Into<String>) -> Self {
        self.proxy = Some(url.into());
        self
    }
    /// Save each raw room message to `dir/<method>/<n>.bin` (at most 40 per type), for studying message layouts.
    pub fn dump_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dump = Some(dir.into());
        self
    }
    /// Start connecting in the background; read events with [`Session::next`].
    ///
    /// Up to 1024 unread events are buffered. When full, the session waits for the reader (nothing is dropped); a
    /// reader that stalls long enough lets the connection time out, and the session reconnects per its policy.
    ///
    /// # Panics
    ///
    /// Outside a Tokio runtime.
    pub fn start(self) -> Session {
        let (tx, rx) = mpsc::channel(1024);
        let policy = Arc::new(Mutex::new(self.reconnect));
        let task = tokio::spawn(run(self, policy.clone(), tx));
        Session { rx, control: Control { policy, task: task.abort_handle() } }
    }
}

/// A running session. Dropping it disconnects.
pub struct Session {
    rx: mpsc::Receiver<Event>,
    control: Control,
}

impl Session {
    /// The next event; `None` after [`Event::Stopped`] or once stopped.
    pub async fn next(&mut self) -> Option<Event> {
        self.rx.recv().await
    }
    /// A handle to change the reconnect policy or stop the session from elsewhere.
    pub fn control(&self) -> Control {
        self.control.clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.stop();
    }
}

/// A cloneable handle to a running [`Session`].
#[derive(Debug, Clone)]
pub struct Control {
    policy: Arc<Mutex<Reconnect>>,
    task: AbortHandle,
}

impl Control {
    /// Applies from the next reconnect decision.
    pub fn set_reconnect(&self, r: Reconnect) {
        *self.policy.lock().unwrap_or_else(|e| e.into_inner()) = r;
    }
    /// Disconnect now; no more events.
    pub fn stop(&self) {
        self.task.abort();
    }
}

type Tx = mpsc::Sender<Event>;

enum Close {
    /// TikTok said the LIVE ended.
    Ended,
    /// The socket closed or failed.
    Dropped,
    /// Nobody reads events anymore.
    Abandoned,
}

async fn run(c: Client, policy: Arc<Mutex<Reconnect>>, tx: Tx) {
    let policy = || *policy.lock().unwrap_or_else(|e| e.into_inner());
    let emit = async |e: Event| tx.send(e).await.is_ok();
    let mut attempt = 0;
    loop {
        if !emit(Event::Connecting { attempt }).await {
            return;
        }
        match connect(&c).await {
            Ok((room_id, host, ws)) => {
                emit(Event::Connected { room_id, host }).await;
                match listen(ws, &tx, c.dump.as_deref()).await {
                    Close::Abandoned => return,
                    Close::Ended if !matches!(policy(), Reconnect::Every(_)) => {
                        emit(Event::Stopped { reason: StopReason::Ended }).await;
                        return;
                    }
                    Close::Ended => {}
                    Close::Dropped => {
                        emit(Event::Disconnected).await;
                    }
                }
                attempt = 0;
            }
            Err(error) => {
                let offline = error == Error::NotLive;
                emit(Event::Failed { attempt, error }).await;
                let retry = match policy() {
                    Reconnect::Never => false,
                    Reconnect::Backoff { .. } => attempt > 0 && !offline,
                    Reconnect::Every(_) => true,
                };
                if !retry {
                    let reason = if attempt > 0 && offline { StopReason::Ended } else { StopReason::Disconnected };
                    emit(Event::Stopped { reason }).await;
                    return;
                }
            }
        }
        let Some(delay) = policy().delay(attempt) else {
            emit(Event::Stopped { reason: StopReason::Disconnected }).await;
            return;
        };
        attempt += 1;
        emit(Event::Reconnecting { attempt, delay }).await;
        tokio::time::sleep(delay).await;
    }
}

/// Look up the room, then open the socket; `DEVICE_BLOCKED` usually clears with a fresh cookie.
async fn connect(c: &Client) -> Result<(String, Host, Ws), Error> {
    let net = Net::new(c.proxy.as_deref())?;
    let room = net.room(&c.handle).await?;
    let mut tries = 0;
    loop {
        let ttwid = net.ttwid().await?;
        match net.socket(&room.id, &ttwid).await {
            Err(Error::DeviceBlocked) if tries < 2 => {
                tries += 1;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            r => return r.map(|ws| (room.id, room.host, ws)),
        }
    }
}

/// Room messages of one frame (payload gunzipped when needed).
fn messages(frame: &[u8]) -> Vec<im::Message> {
    let Ok(f) = im::PushFrame::decode(frame) else { return Vec::new() };
    if f.payload_type != "msg" {
        return Vec::new();
    }
    let mut payload = f.payload;
    if payload.starts_with(&[0x1f, 0x8b, 8]) {
        let mut out = Vec::new();
        if flate2::read::GzDecoder::new(&payload[..]).read_to_end(&mut out).is_err() {
            return Vec::new();
        }
        payload = out;
    }
    im::Response::decode(&payload[..]).map(|b| b.messages).unwrap_or_default()
}

/// Forward room messages until the socket closes. The server drops clients that stay silent for ~20 seconds; any
/// binary frame counts, so an empty one goes out every 8 seconds.
async fn listen(ws: Ws, tx: &Tx, dump: Option<&Path>) -> Close {
    let (mut out, mut inp) = ws.split();
    let mut beat = tokio::time::interval(Duration::from_secs(8));
    loop {
        tokio::select! {
            m = inp.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    for item in messages(&b) {
                        if let Some(dir) = dump {
                            save(dir, &item.method, &item.payload);
                        }
                        let ev = Event::from_message(&item.method, &item.payload);
                        let ended = matches!(ev, Event::Ended);
                        let cut = cut_off(&ev);
                        if tx.send(ev).await.is_err() || (cut && tx.send(Event::Ended).await.is_err()) {
                            return Close::Abandoned;
                        }
                        if ended || cut {
                            let _ = out.send(Message::Close(None)).await;
                            return Close::Ended;
                        }
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Close::Dropped,
                Some(Ok(_)) => {}
            },
            _ = beat.tick() => {
                if out.send(Message::Binary(Vec::new().into())).await.is_err() {
                    return Close::Dropped;
                }
            }
        }
    }
}

fn save(dir: &Path, method: &str, body: &[u8]) {
    let dir = dir.join(method);
    let _ = std::fs::create_dir_all(&dir);
    let n = std::fs::read_dir(&dir).map_or(0, Iterator::count);
    if n < 40 {
        let _ = std::fs::write(dir.join(format!("{n}.bin")), body);
    }
}

/// TikTok ended the LIVE itself (`action` 4). The event goes out first, as it says why; [`Event::Ended`] follows.
fn cut_off(ev: &Event) -> bool {
    matches!(ev, Event::Control(c) if c.action == 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff() {
        let r = Reconnect::default();
        let s = |n| r.delay(n).unwrap().as_secs();
        assert_eq!((s(0), s(1), s(2), s(3), s(4), s(30)), (5, 10, 20, 40, 60, 60));
        assert_eq!(Reconnect::Every(Duration::from_secs(7)).delay(9), Some(Duration::from_secs(7)));
        assert_eq!(Reconnect::Never.delay(0), None);
    }

    #[test]
    fn gzip_frame_to_events() {
        let payload = im::ControlMessage { action: 3, ..Default::default() }.encode_to_vec();
        let batch = im::Response {
            messages: vec![im::Message { method: "WebcastControlMessage".into(), payload, ..Default::default() }],
            ..Default::default()
        };
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &batch.encode_to_vec()).unwrap();
        let frame = im::PushFrame { payload_type: "msg".into(), payload: gz.finish().unwrap(), ..Default::default() }
            .encode_to_vec();
        let items = messages(&frame);
        assert_eq!(items.len(), 1);
        assert!(matches!(Event::from_message(&items[0].method, &items[0].payload), Event::Ended));
        // The first frame answers the room entry and carries no room messages.
        let first =
            im::PushFrame { payload_type: "im_enter_room_resp".into(), payload: vec![1, 2], ..Default::default() }
                .encode_to_vec();
        assert!(messages(&first).is_empty());
    }

    #[test]
    fn tiktok_ending_the_live_ends_the_session() {
        let control = |action| Event::from_message("WebcastControlMessage", &[0x10, action]);
        assert!(cut_off(&control(4)));
        assert!(!cut_off(&control(1)) && !cut_off(&control(2)));
        assert!(matches!(control(3), Event::Ended));
    }
}
