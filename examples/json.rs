//! Print every event as one line of JSON, to pipe into another program:
//! `cargo run --example json -- <channel> | your-program`
//!
//! Each line is `{"type":"chat","data":{...}}`; `data` uses TikTok's field names and leaves out empty fields.
//! 64-bit ids are strings, so JavaScript does not round them.

#[tokio::main]
async fn main() {
    let channel = std::env::args().nth(1).expect("usage: json <channel>");
    let mut live = tiktok_live::Client::new(channel).start();
    while let Some(ev) = live.next().await {
        println!("{}", serde_json::to_string(&ev).expect("events serialize"));
    }
}
