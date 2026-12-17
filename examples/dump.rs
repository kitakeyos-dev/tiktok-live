//! Save raw room messages, for extending the schema in `proto/`: `cargo run --example dump -- <channel> <dir> [seconds]`.
//! Writes `<dir>/<method>/<n>.bin` (at most 40 per type); not needed for using the crate.

use std::time::Duration;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let user = args.next().expect("usage: <channel> <dir> [seconds]");
    let dir = args.next().expect("usage: <channel> <dir> [seconds]");
    let secs = args.next().and_then(|s| s.parse().ok()).unwrap_or(600);
    let mut live = tiktok_live::Client::new(user).dump_dir(dir).start();
    let _ = tokio::time::timeout(Duration::from_secs(secs), async {
        while let Some(ev) = live.next().await {
            if !matches!(
                ev,
                tiktok_live::Event::Chat(_)
                    | tiktok_live::Event::Like(_)
                    | tiktok_live::Event::Member(_)
                    | tiktok_live::Event::RoomUserSeq(_)
                    | tiktok_live::Event::Unknown { .. }
            ) {
                println!("{}", ev.kind());
            }
        }
    })
    .await;
}
