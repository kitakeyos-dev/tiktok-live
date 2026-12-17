//! A tour of the API: connect, follow the connection's life, read the common events.
//!
//! `cargo run --example listen -- <channel> [proxy]`, e.g. `cargo run --example listen -- someone`.
//! Stops after 5 minutes, or with Ctrl+C.

use std::time::Duration;

use tiktok_live::{Client, Error, Event, Reconnect};

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let channel = args.next().expect("usage: listen <channel> [proxy]");

    let mut client = Client::new(channel)
        // Default: after a drop, retry after 5 s, doubling up to 60 s. `Reconnect::Every(..)` also waits for the
        // channel's next LIVE; `Reconnect::Never` ends the session at the first drop.
        .reconnect(Reconnect::Backoff { start: Duration::from_secs(5), max: Duration::from_secs(60) });
    if let Some(proxy) = args.next() {
        client = client.proxy(proxy); // "http://user:pass@host:port", used for HTTP and the WebSocket
    }

    // `start` returns at once; the session connects in the background. Dropping it disconnects.
    let mut live = client.start();

    // Another task can stop the session (or change the reconnect policy) through a `Control`.
    let control = live.control();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(300)).await;
        control.stop();
    });

    let mut coins = 0;
    while let Some(ev) = live.next().await {
        match ev {
            // ---- connection life ----
            Event::Connected { room_id, host } => println!("connected to {} (room {room_id})", host.nickname),
            Event::Failed { error: Error::NotLive, .. } => println!("the channel is not live"),
            Event::Failed { error, attempt } => println!("attempt {attempt} failed: {error}"),
            Event::Reconnecting { delay, .. } => println!("reconnecting in {delay:?}"),
            Event::Ended => println!("the LIVE ended"),
            // Always the last event; `next()` returns `None` after it.
            Event::Stopped { reason } => println!("stopped: {reason:?}"),

            // ---- room messages: TikTok's own types, see the `proto` module ----
            Event::Chat(c) => {
                let u = &c.user;
                // Badges: 8 = TikTok level, 10 = fan club (level of the fan club badge).
                println!("[lv{} fan{}] {}: {}", u.level(8), u.level(10), u.name(), c.content);
            }
            Event::Gift(g) => {
                // A combo gift arrives as one message per tap, then a final one with `repeat_end == 1`.
                // Either add up `fan_ticket_count` (coins per message) or read `repeat_count` on the final one.
                coins += g.fan_ticket_count;
                if g.repeat_end == 1 {
                    println!("{} sent {} x{} ({coins} coins so far)", g.user.name(), g.gift.name, g.repeat_count);
                }
            }
            Event::Social(s) if s.is_follow() => println!("{} followed", s.user.name()),
            Event::Social(s) if s.is_share() => println!("{} shared the LIVE", s.user.name()),
            Event::Member(m) => println!("{} joined ({} watching)", m.user.name(), m.member_count),
            Event::RoomUserSeq(r) => println!("{} watching, {} in total", r.total, r.total_user),
            Event::SubNotify(s) => println!("{} became a Super Fan", s.user.name()),
            Event::LinkMicArmies(a) => {
                // PK scores, by host id.
                let scores: Vec<_> =
                    a.armies.iter().map(|(host, army)| format!("{host}: {}", army.host_score)).collect();
                println!("PK {}", scores.join(" vs "));
            }
            // Everything else (likes, PK updates, ...): just the type here; `examples/json.rs` prints everything.
            other => println!("  ({})", other.kind()),
        }
    }
}
