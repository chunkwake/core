//! Diagnostic probe: join a running server, stand still, and report when the
//! chunk under the spawn position arrives.
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::PacketTable;
use std::time::{Duration, Instant};

const PROTOCOL: i32 = chunkwake_protocol::PROTOCOL_VERSION;
const VERSION: &str = chunkwake_protocol::MC_VERSION;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let addr = args.get(1).cloned().unwrap_or("127.0.0.1:25700".into());
    let name = args.get(2).cloned().unwrap_or("qtless".into());
    let table = args
        .get(3)
        .cloned()
        .unwrap_or("target/vanilla-cache/26.4.1/reports/packets.json".into());
    let ids = PacketTable::load(table.as_ref())
        .map_err(|e| e.to_string())
        .and_then(|t| Ids::load(&t))
        .expect("packet table");

    let start = Instant::now();
    let mut client = Client::connect(&addr, &name, ids, PROTOCOL, VERSION)
        .await
        .expect("connect");
    client.auto_player_loaded = true;
    println!("joined in {:?}", client.join_time);

    let mut target: Option<(i32, i32)> = None;
    let mut target_at: Option<Duration> = None;
    let mut last = 0usize;
    let mut next_report = Duration::from_secs(1);
    loop {
        match tokio::time::timeout(Duration::from_millis(250), client.next_event()).await {
            Ok(Ok(event)) => {
                if let chunkwake_bots::Event::Position(pos) = event {
                    let chunk = ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
                    println!(
                        "position {pos:?} -> chunk {chunk:?} at {:?}",
                        start.elapsed()
                    );
                    target = Some(chunk);
                    if client.loaded.contains(&chunk) {
                        target_at = Some(start.elapsed());
                    }
                }
                let now = start.elapsed();
                if now >= next_report {
                    println!(
                        "t={:?} chunks={} loaded={} keep_alives={} bytes_in={} pending_target={:?}",
                        now,
                        client.chunks_in,
                        client.loaded.len(),
                        client.keep_alives,
                        client.bytes_in,
                        target.filter(|t| !client.loaded.contains(t)),
                    );
                    next_report += Duration::from_secs(1);
                }
                if let Some(chunk) = target
                    && target_at.is_none()
                    && client.loaded.contains(&chunk)
                {
                    target_at = Some(start.elapsed());
                    println!("target chunk {chunk:?} arrived at {:?}", start.elapsed());
                }
                if client.loaded.len() > last + 500 {
                    last = client.loaded.len();
                    println!("loaded {} chunks at {:?}", last, start.elapsed());
                }
                if start.elapsed() > Duration::from_secs(45) {
                    break;
                }
            }
            Ok(Err(e)) => {
                println!("event error after {:?}: {e}", start.elapsed());
                break;
            }
            Err(_) => {
                println!(
                    "silent for 250ms at {:?} (chunks={} loaded={} ka={})",
                    start.elapsed(),
                    client.chunks_in,
                    client.loaded.len(),
                    client.keep_alives
                );
                if start.elapsed() > Duration::from_secs(45) {
                    break;
                }
            }
        }
    }
    println!(
        "done: chunks={} loaded={} target={target:?} target_at={target_at:?}",
        client.chunks_in,
        client.loaded.len()
    );
}
