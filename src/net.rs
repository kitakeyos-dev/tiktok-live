//! Connecting, as worked out in PROTOCOL.md: room lookup → `ttwid` cookie → WebSocket.

use std::time::Duration;

use percent_encoding::percent_decode_str;
use serde_json::Value;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, http::HeaderValue};

use crate::error::{Error, other};
use crate::event::Host;

pub(crate) type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// TikTok answers the room lookup only for a desktop browser User-Agent.
const BROWSER: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const SOCKET: &str = "wss://webcast-ws.tiktok.com/webcast/im/ws_proxy/ws_reuse_supplement/";

pub(crate) struct Net {
    http: reqwest::Client,
    proxy: Option<url::Url>,
}

pub(crate) struct Room {
    pub id: String,
    pub host: Host,
}

impl Net {
    pub fn new(proxy: Option<&str>) -> Result<Net, Error> {
        let proxy = match proxy.map(url::Url::parse) {
            None => None,
            Some(Ok(u)) if u.scheme() == "http" && u.host_str().is_some() => Some(u),
            Some(_) => return Err(other("proxy must be an http://[user:pass@]host:port URL")),
        };
        let mut b = reqwest::Client::builder().user_agent(BROWSER).timeout(Duration::from_secs(20));
        if let Some(p) = &proxy {
            b = b.proxy(reqwest::Proxy::all(p.as_str()).map_err(other)?);
        }
        Ok(Net { http: b.build().map_err(other)?, proxy })
    }

    /// Room id, live status and host in one request.
    pub async fn room(&self, handle: &str) -> Result<Room, Error> {
        let v: Value = self
            .http
            .get("https://www.tiktok.com/api-live/user/room/")
            .query(&[("uniqueId", handle), ("aid", "1988"), ("sourceType", "54")])
            .send()
            .await
            .map_err(other)?
            .json()
            .await
            .map_err(other)?;
        match v["statusCode"].as_i64() {
            Some(0) => {}
            Some(19881007) => return Err(Error::UserNotFound),
            code => return Err(Error::Other(format!("room lookup failed ({code:?}: {})", v["message"]))),
        }
        let user = &v["data"]["user"];
        let id = user["roomId"].as_str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
        let live = v["data"]["liveRoom"]["status"].as_i64().or(user["status"].as_i64()) == Some(2);
        match id {
            Some(id) if live => Ok(Room {
                id: id.into(),
                host: Host {
                    nickname: user["nickname"].as_str().unwrap_or_default().into(),
                    avatar: user["avatarThumb"].as_str().unwrap_or_default().into(),
                },
            }),
            _ => Err(Error::NotLive),
        }
    }

    /// A fresh `ttwid` cookie (the only one the socket needs).
    pub async fn ttwid(&self) -> Result<String, Error> {
        let r = self.http.get("https://www.tiktok.com/live").send().await.map_err(other)?;
        r.headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|h| h.to_str().ok()?.split(';').next()?.strip_prefix("ttwid="))
            .find(|v| !v.is_empty())
            .map(String::from)
            .ok_or_else(|| other("TikTok did not set a ttwid cookie"))
    }

    pub async fn socket(&self, room: &str, ttwid: &str) -> Result<Ws, Error> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("room_id", room),
                ("aid", "1988"),
                ("device_platform", "web"),
                ("live_id", "12"),
                ("ws_direct", "1"),
                ("version_code", "1"),
                ("compress", "gzip"),
            ])
            .finish();
        let mut req = format!("{SOCKET}?{query}").into_client_request().map_err(other)?;
        req.headers_mut().insert("Cookie", HeaderValue::from_str(&format!("ttwid={ttwid}")).map_err(other)?);
        // Without a User-Agent the server answers DEVICE_BLOCKED.
        req.headers_mut().insert("User-Agent", HeaderValue::from_static(BROWSER));
        let handshake = async {
            match &self.proxy {
                None => tokio_tungstenite::connect_async(req).await,
                Some(p) => {
                    let host = req.uri().host().unwrap_or_default().to_string();
                    let stream = tunnel(p, &host).await.map_err(tungstenite::Error::Io)?;
                    tokio_tungstenite::client_async_tls(req, stream).await
                }
            }
        };
        match tokio::time::timeout(Duration::from_secs(20), handshake).await {
            Err(_) => Err(Error::Timeout),
            Ok(Ok((ws, res))) => match res.headers().get("handshake-msg").and_then(|h| h.to_str().ok()) {
                // TikTok reports refusals in a header of an otherwise successful handshake.
                Some(m) if !m.is_empty() && m != "OK" => Err(refusal(m)),
                _ => Ok(ws),
            },
            Ok(Err(tungstenite::Error::Http(res))) => {
                Err(refusal(res.headers().get("handshake-msg").and_then(|h| h.to_str().ok()).unwrap_or("HTTP error")))
            }
            Ok(Err(e)) => Err(other(e)),
        }
    }
}

fn refusal(msg: &str) -> Error {
    match msg {
        "DEVICE_BLOCKED" => Error::DeviceBlocked,
        m => Error::Other(format!("WebSocket refused: {m}")),
    }
}

/// HTTP `CONNECT` tunnel through `proxy` to `host:443`.
async fn tunnel(proxy: &url::Url, host: &str) -> std::io::Result<tokio::net::TcpStream> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let addr = (proxy.host_str().unwrap_or_default(), proxy.port_or_known_default().unwrap_or(80));
    let mut s = tokio::net::TcpStream::connect(addr).await?;
    let mut head = format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n");
    if !proxy.username().is_empty() {
        let dec = |s: &str| percent_decode_str(s).decode_utf8_lossy().into_owned();
        let creds = format!("{}:{}", dec(proxy.username()), dec(proxy.password().unwrap_or_default()));
        head += &format!("Proxy-Authorization: Basic {}\r\n", base64(creds.as_bytes()));
    }
    s.write_all(format!("{head}\r\n").as_bytes()).await?;
    // Byte by byte so nothing after the response head (the TLS handshake) is consumed.
    let mut res = Vec::new();
    while !res.ends_with(b"\r\n\r\n") {
        if res.len() > 8192 || s.read_u8().await.map(|b| res.push(b)).is_err() {
            return Err(std::io::Error::other("proxy closed the CONNECT tunnel"));
        }
    }
    let line = String::from_utf8_lossy(&res[..res.iter().position(|&b| b == b'\r').unwrap_or(0)]).into_owned();
    match line.split(' ').nth(1) {
        Some("200") => Ok(s),
        _ => Err(std::io::Error::other(format!("proxy CONNECT failed: {line}"))),
    }
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            s.push(if i <= c.len() { char::from(A[(n >> (18 - 6 * i)) as usize & 63]) } else { '=' });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_padding() {
        assert_eq!(
            [base64(b"user:pass"), base64(b"a"), base64(b"ab"), base64(b"")],
            ["dXNlcjpwYXNz", "YQ==", "YWI=", ""]
        );
    }

    #[tokio::test]
    async fn tunnel_through_proxy() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let proxy = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut b = [0; 512];
            let n = s.read(&mut b).await.unwrap();
            s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\nTLS").await.unwrap();
            String::from_utf8_lossy(&b[..n]).into_owned()
        });
        let p = url::Url::parse(&format!("http://u%40x:p@127.0.0.1:{port}")).unwrap();
        let mut s = tunnel(&p, "webcast-ws.tiktok.com").await.unwrap();
        let mut rest = [0; 3];
        s.read_exact(&mut rest).await.unwrap();
        assert_eq!(&rest, b"TLS");
        let head = proxy.await.unwrap();
        assert!(head.starts_with("CONNECT webcast-ws.tiktok.com:443 HTTP/1.1\r\n"));
        assert!(head.contains(&format!("Proxy-Authorization: Basic {}\r\n", base64(b"u@x:p"))));

        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = url::Url::parse(&format!("http://127.0.0.1:{}", l.local_addr().unwrap().port())).unwrap();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let _ = s.read(&mut [0; 512]).await.unwrap();
            s.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n").await.unwrap();
        });
        assert!(tunnel(&p, "x").await.unwrap_err().to_string().contains("407"));
    }
}
