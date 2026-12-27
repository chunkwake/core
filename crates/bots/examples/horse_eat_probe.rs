//! Horse eating probe: put a baby horse on grass and wait for the abstract
//! horse EATING flag (metadata 18, byte bit 0x10) from `EatBlockGoal`.
//!
//! `horse_eat_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

async fn wait<T>(c: &mut Client, secs: u64, mut f: impl FnMut(&Event) -> Option<T>) -> Option<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let ev = match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(ev)) => ev,
            Ok(Err(e)) => {
                eprintln!("event error while waiting: {e}");
                return None;
            }
            Err(_) => return None,
        };
        if let Some(v) = f(&ev) {
            return Some(v);
        }
    }
}

fn command(sb: i32, line: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(sb).string(line);
    w.buf
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n: &str| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n: &str| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let horse_ty = reg["minecraft:entity_type"]["entries"]["minecraft:horse"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;

    let mut c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let spawn = wait(&mut c, 30, |e| match e {
        Event::Position(p) => Some(*p),
        _ => None,
    })
    .await
    .unwrap();
    let meta = cb("set_entity_data");
    c.capture = Some(meta);
    // Чанки и платформа.
    tokio::time::sleep(Duration::from_secs(16)).await;

    let loaded = |id: i32| {
        let mut w = Writer::new();
        w.var_int(id);
        w.buf
    };
    c.send_raw(&loaded(sb("player_loaded"))).await.unwrap();
    for line in [
        "execute at rider run fill ~-4 ~-1 ~-4 ~4 ~-1 ~4 minecraft:grass_block",
        "execute at rider run fill ~-4 ~ ~-4 ~4 ~4 ~4 minecraft:air",
        "gamemode survival rider",
        "clear rider",
        "execute at rider run kill @e[type=minecraft:horse,distance=..64]",
        "execute at rider run summon minecraft:horse ~2 ~ ~ \
         {IsBaby:1b,PersistenceRequired:1b}",
    ] {
        c.send_raw(&command(sb("chat_command"), line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(350)).await;
    }

    let horse = wait(&mut c, 30, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } if *kind == horse_ty
            && ((pos[0] - spawn[0]).powi(2)
                + (pos[1] - spawn[1]).powi(2)
                + (pos[2] - spawn[2]).powi(2))
            .sqrt()
                < 8.0 =>
        {
            Some(*entity_id)
        }
        _ => None,
    })
    .await
    .expect("horse not spawned");
    println!("horse {horse} spawned");

    // `set_entity_data`: индекс 18, тип 0 (byte), значение с битом EATING 0x10.
    let mut seen = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    loop {
        while seen < c.captured.len() {
            let body = &c.captured[seen];
            seen += 1;
            if body
                .windows(3)
                .any(|w| w[0] == 18 && w[1] == 0 && w[2] & 0x10 != 0)
            {
                println!("horse EATING flag (18/0/0x10) seen");
                println!("PASS");
                return;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("horse did not enter the EATING pose");
        }
        let _ = tokio::time::timeout(Duration::from_millis(200), c.next_event()).await;
    }
}
