//! Horse random-stand probe: summon several tamed unsaddled horses and wait
//! for the abstract horse STANDING flag (metadata 18, byte bit 0x20).
//!
//! `horse_stand_probe <addr> <packets.json>`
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

    let mut c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let _spawn = wait(&mut c, 30, |e| match e {
        Event::Position(p) => Some(*p),
        _ => None,
    })
    .await
    .unwrap();
    let meta = cb("set_entity_data");
    c.capture = Some(meta);
    tokio::time::sleep(Duration::from_secs(16)).await;

    let loaded = |id: i32| {
        let mut w = Writer::new();
        w.var_int(id);
        w.buf
    };
    c.send_raw(&loaded(sb("player_loaded"))).await.unwrap();
    for line in [
        "execute at rider run fill ~-8 ~-1 ~-8 ~8 ~-1 ~8 minecraft:stone",
        "execute at rider run fill ~-8 ~ ~-8 ~8 ~5 ~8 minecraft:air",
        "gamemode survival rider",
        "clear rider",
        "execute at rider run kill @e[type=minecraft:horse,distance=..64]",
    ] {
        c.send_raw(&command(sb("chat_command"), line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    for i in 0..6 {
        let line = format!(
            "execute at rider run summon minecraft:horse ~{} ~ ~ {{Tame:1b,PersistenceRequired:1b}}",
            i - 2
        );
        c.send_raw(&command(sb("chat_command"), &line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    let mut seen = 0usize;
    loop {
        while seen < c.captured.len() {
            let body = &c.captured[seen];
            seen += 1;
            if body
                .windows(3)
                .any(|w| w[0] == 18 && w[1] == 0 && w[2] & 0x20 != 0)
            {
                println!("horse STANDING flag (18/0/0x20) seen");
                println!("PASS");
                return;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("horses did not enter the STANDING pose");
        }
        let _ = tokio::time::timeout(Duration::from_millis(200), c.next_event()).await;
    }
}
