//! Заселение новых чанков животными (`spawnMobsForChunkGeneration`): бот
//! облетает мир и считает, сколько мирных мобов встретил и где они стоят.
//!
//! `chunk_animals_probe <addr> <packets.json>`; мир — обычный, не плоский.
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::BTreeMap;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let registries: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&a[3]).unwrap()).unwrap();
    let names: BTreeMap<i64, String> = registries["minecraft:entity_type"]["entries"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (v["protocol_id"].as_i64().unwrap(), k.clone()))
        .collect();
    let mut c = Client::connect(
        &a[1],
        "probe",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let id = |side, name| table.id(State::Play, side, name).unwrap();
    let add = id(Direction::Clientbound, "add_entity");
    let command = id(Direction::Serverbound, "chat_command");
    c.capture_also = vec![add];
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut known = std::collections::HashSet::new();
    let mut lines = vec![
        "gamemode spectator".to_owned(),
        "gamerule spawn_mobs false".to_owned(),
    ];
    for i in 0..24 {
        lines.push(format!("tp @s {} 120 {}", (i % 6) * 220, (i / 6) * 220));
    }
    for (i, line) in lines.iter().enumerate() {
        let mut w = Writer::new();
        w.var_int(command);
        w.string(line);
        c.send_raw(&w.buf).await.unwrap();
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(if i < 2 { 300 } else { 1800 });
        while let Ok(event) = tokio::time::timeout_at(deadline, c.next_event()).await {
            event.unwrap();
        }
        for (_, body) in std::mem::take(&mut c.captured_by) {
            let mut r = Reader::new(&body);
            r.var_int().unwrap();
            if known.insert(r.uuid().unwrap()) {
                let kind = i64::from(r.var_int().unwrap());
                *seen.entry(names[&kind].clone()).or_default() += 1;
            }
        }
    }
    for (name, n) in &seen {
        println!("{name}: {n}");
    }
}
