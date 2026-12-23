# tiktok-live

Listen to a TikTok LIVE channel's events — chat, emotes, gifts, likes, joins, follows, shares, fan club, Q&A, viewer counts — from Rust,
without logging in and without any signing service or API key.

```rust,no_run
use tiktok_live::{Client, Event};

#[tokio::main]
async fn main() {
    let mut live = Client::new("channel").start();
    while let Some(ev) = live.next().await {
        match ev {
            Event::Chat(c) => println!("{}: {}", c.user.name(), c.content),
            Event::Gift(g) if g.repeat_end == 1 => println!("{} sent {} x{}", g.user.name(), g.gift.name, g.repeat_count),
            _ => {}
        }
    }
}
```

- **Direct.** One request finds the room, then the same WebSocket the browser's live page uses. Nothing in between.
- **TikTok's own schema.** Each room message arrives as its TikTok type (`ChatMessage`, `GiftMessage`, `LinkMicBattle`...), every field named. Methods without a schema arrive as `Event::Unknown` with their fields by number; nothing is dropped.
- **Reconnects for you.** `Reconnect::Backoff` (default, 5 → 60 s), `Reconnect::Every`, or `Reconnect::Never`;
  change it at runtime through `Session::control()`.
- **Proxy support.** `Client::proxy("http://user:pass@host:port")` covers HTTP and the WebSocket (via `CONNECT`).
- **Bounded buffer.** Up to 1024 unread events; a slow reader applies backpressure instead of growing memory.
- **JSON-ready.** Every `Event` serializes to `{ "type": "chat", "data": { ... } }` with TikTok's field names; 64-bit ids as strings.
- **No OpenSSL.** TLS via rustls.

Examples:

- [`listen`](examples/listen.rs): a commented tour: connection events, reconnecting, proxy, chat with levels,
  gift streaks, follows, joins, viewer counts, Super Fans, PK scores. `cargo run --example listen -- <channel>`
- [`json`](examples/json.rs): every event as one line of JSON, to pipe into another program.
- [`dump`](examples/dump.rs): save raw messages, for extending `proto/`.

## How it works

TikTok does not document this protocol. The connection was worked out from captured traffic, starting from an empty
request and adding only what the server asked for. Message types come from the protobuf descriptors in TikTok's own
web client, checked against every captured message. Details in [PROTOCOL.md](PROTOCOL.md). `Client::dump_dir` and `examples/dump.rs` save raw
messages for anyone who wants to extend it.

## Stability

Room messages use TikTok's own message types: the `.proto` files in [`proto/`](proto) hold the schema from TikTok's
web client (about 660 messages), and module `proto` is generated from them. Every captured message decodes against
it; fields that never showed up in a capture are marked "unverified". Message types, `Event`, `Error`, `Reconnect`
and `StopReason` are `#[non_exhaustive]`. The protocol itself can change at TikTok's will.

## Disclaimer

This project is not affiliated with, endorsed by, or connected to TikTok or ByteDance. It uses an undocumented
protocol that can change or break at any time. Use it in line with TikTok's terms of service.

## License

MIT
