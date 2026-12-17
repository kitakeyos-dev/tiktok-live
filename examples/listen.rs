//! Print a channel's events: `cargo run --example listen -- <channel> [seconds]`

use std::time::Duration;

use tiktok_live::{Client, Event};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let channel = args.next().expect("usage: <channel> [seconds]");
    let secs = args.next().and_then(|s| s.parse().ok()).unwrap_or(60);
    let mut live = Client::new(channel).start();
    let mut count = std::collections::BTreeMap::<String, u32>::new();
    let _ = tokio::time::timeout(Duration::from_secs(secs), async {
        while let Some(ev) = live.next().await {
            match &ev {
                Event::Chat(c) => println!("chat    {}: {}", c.user.name(), c.content),
                Event::Gift(g) if g.repeat_end == 1 => {
                    println!("gift    {} sent {} x{}", g.user.name(), g.gift.name, g.repeat_count)
                }
                Event::Social(s) if s.is_follow() => println!("follow  {}", s.user.name()),
                Event::Social(s) if s.is_share() => println!("share   {}", s.user.name()),
                Event::Unknown { method, .. } => *count.entry(format!("unknown {method}")).or_default() += 1,
                Event::Gift(_) | Event::Like(_) | Event::Member(_) | Event::RoomUserSeq(_) | Event::Social(_) => {}
                e => println!("{}", serde_json::to_string(e).unwrap_or_default()),
            }
            *count.entry(ev.kind().to_string()).or_default() += 1;
        }
    })
    .await;
    println!("{count:#?}");
}
