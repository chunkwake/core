//! Двое в лодке: чанки идут и за пассажиром, который сам ничего не шлёт.
//!
//! `boat_chunks_probe <addr> <packets.json>`; плоский мир, оба — операторы.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::HashSet;
use std::time::Duration;

/// Сколько блоков проплывает лодка: дальше обзора в 4 чанка.
const WAY: i32 = 240;
const VIEW: i32 = 4;

struct Rider {
    c: Client,
    center: (i32, i32),
    chunks: HashSet<(i32, i32)>,
    mounted: bool,
    ids: [i32; 3],
}

impl Rider {
    async fn join(addr: &str, table: &PacketTable, name: &str) -> Self {
        let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
        let ids = [
            cb("set_chunk_cache_center"),
            cb("level_chunk_with_light"),
            cb("forget_level_chunk"),
        ];
        let mut c = Client::connect(
            addr,
            name,
            Ids::load(table).unwrap(),
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap();
        c.capture_also = ids.to_vec();
        let mut rider = Self {
            c,
            center: (0, 0),
            chunks: HashSet::new(),
            mounted: false,
            ids,
        };
        rider.pump(1500).await;
        rider
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(event) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            if let Event::EntityPassengers { passengers, .. } = event.expect("связь с сервером")
            {
                self.mounted |= !passengers.is_empty();
            }
        }
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.ids[0] {
                self.center = (r.var_int().unwrap(), r.var_int().unwrap());
            } else if id == self.ids[1] {
                self.chunks.insert((r.i32().unwrap(), r.i32().unwrap()));
            } else {
                // `ChunkPos` одним числом: x в младшей половине.
                let packed = r.i64().unwrap();
                self.chunks.remove(&(packed as i32, (packed >> 32) as i32));
            }
        }
    }
}

async fn both(a: &mut Rider, b: &mut Rider, ms: u64) {
    tokio::join!(a.pump(ms), b.pump(ms));
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let mut driver = Rider::join(&a[1], &table, "boater").await;
    let mut mate = Rider::join(&a[1], &table, "mate").await;

    let y = -60.0;
    for line in [
        "tp boater 8.5 -60 8.5",
        "tp mate 8.5 -60 9.5",
        "summon minecraft:oak_boat 8.5 -60 8.5",
        "ride boater mount @e[type=minecraft:oak_boat,limit=1]",
        "ride mate mount @e[type=minecraft:oak_boat,limit=1]",
    ] {
        let mut w = Writer::new();
        w.var_int(sb("chat_command"));
        w.string(line);
        driver.c.send_raw(&w.buf).await.unwrap();
        both(&mut driver, &mut mate, 300).await;
    }
    assert!(mate.mounted, "никто не сел в лодку");
    assert_eq!(mate.center, (0, 0));

    for step in 1..=WAY {
        let mut w = Writer::new();
        w.var_int(sb("move_vehicle"));
        w.f64(8.5 + f64::from(step)).f64(y).f64(8.5);
        w.f32(-90.0).f32(0.0).bool(true);
        driver.c.send_raw(&w.buf).await.unwrap();
        both(&mut driver, &mut mate, 25).await;
    }
    both(&mut driver, &mut mate, 2000).await;

    let end = ((8 + WAY) >> 4, 0);
    for (name, rider) in [("водитель", &driver), ("пассажир", &mate)] {
        assert_eq!(rider.center, end, "{name}: середина области чанков");
        for dx in -VIEW..=VIEW {
            for dz in -VIEW..=VIEW {
                // Углы квадрата в круглую область не входят.
                if dx.abs() + dz.abs() <= VIEW {
                    let at = (end.0 + dx, end.1 + dz);
                    assert!(rider.chunks.contains(&at), "{name}: нет чанка {at:?}");
                }
            }
        }
        assert!(!rider.chunks.contains(&(0, 0)), "{name}: старый чанк");
        println!("{name}: {} чанков вокруг {end:?}", rider.chunks.len());
    }
    println!("boat_chunks: ok");
}
