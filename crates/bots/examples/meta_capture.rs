//! `meta_capture <addr> <packets.json>`: поймать все `set_entity_data`
//! и напечатать их тела в hex для сверки с декодером клиента.

use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let meta = table
        .id(State::Play, Direction::Clientbound, "set_entity_data")
        .unwrap();
    let mut c = Client::connect(
        &a[1],
        "MetaBot",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture = Some(meta);
    for _ in 0..600 {
        if let Err(e) = c.next_event().await {
            eprintln!("bot stopped: {e}");
            break;
        }
    }
    println!("captured {}", c.captured.len());
    for body in &c.captured {
        let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
        println!("{hex}");
    }
}
