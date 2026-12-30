//! Бот, который честно падает: каждые 50 мс шаг вниз с ускорением клиента.
//! Пара к `LimboCheck` из event-probe.
//!
//! `limbo_probe <addr> <packets.json> <секунд>`; печатает каждый перенос.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::PacketTable;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let mut c = Client::connect(
        &a[1],
        "probe",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let started = Instant::now();
    let end = started + Duration::from_secs(a[3].parse().unwrap());
    let (mut at, mut fall) = (None::<[f64; 3]>, 0.0f64);
    let mut next = started;
    while Instant::now() < end {
        next += Duration::from_millis(50);
        while let Ok(event) = timeout_at(next, c.next_event()).await {
            if let Event::Position(p) = event.unwrap() {
                if at.is_none_or(|was| (0..3).any(|i| (was[i] - p[i]).abs() > 1.0)) {
                    println!("{:>5} ms -> {p:?}", started.elapsed().as_millis());
                }
                (at, fall) = (Some(p), 0.0);
            }
        }
        if let Some(p) = at.as_mut() {
            fall = (fall + 0.08) * 0.98;
            p[1] -= fall;
            c.move_to(*p).await.unwrap();
        }
    }
}
