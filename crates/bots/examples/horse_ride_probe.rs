//! Horse riding probe: mount a tamed saddled horse, drive it with move_vehicle,
//! then dismount with sneak and check the player position changed.
//!
//! `horse_ride_probe <addr> <packets.json>`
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

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n: &str| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let ty = |n: &str| {
        reg["minecraft:entity_type"]["entries"][n]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let horse_ty = ty("minecraft:horse");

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
    println!(
        "spawn {_spawn:?} chunks_in={} loaded={}",
        c.chunks_in,
        c.loaded.len()
    );
    let (horse, hpos) = wait(&mut c, 60, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } => {
            println!("spawn event id={entity_id} kind={kind} pos={pos:?} (horse_ty={horse_ty})");
            (*kind == horse_ty).then_some((*entity_id, *pos, *kind))
        }
        _ => None,
    })
    .await
    .map(|(id, pos, kind)| {
        println!("spawned id={id} kind={kind} pos={pos:?} (horse_ty={horse_ty})");
        (id, pos)
    })
    .unwrap_or_else(|| {
        println!(
            "horse not spawned; chunks_in={} loaded={}",
            c.chunks_in,
            c.loaded.len()
        );
        panic!("horse not spawned");
    });
    println!("horse {horse} at {hpos:?}");

    let mut w = Writer::new();
    w.var_int(sb("interact"))
        .var_int(horse)
        .var_int(0)
        .u8(0)
        .bool(false);
    c.send_raw(&w.buf).await.unwrap();
    let riders = wait(&mut c, 5, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == horse => Some(passengers.clone()),
        _ => None,
    })
    .await
    .expect("set_passengers not received");
    println!("passengers {riders:?}");
    assert!(!riders.is_empty(), "horse has no passengers after interact");

    let start_x = hpos[0];
    let mut p = hpos;
    for _ in 0..30 {
        p[0] += 0.2;
        let mut w = Writer::new();
        w.var_int(sb("move_vehicle"))
            .f64(p[0])
            .f64(p[1])
            .f64(p[2])
            .f32(0.0)
            .f32(0.0)
            .bool(true);
        c.send_raw(&w.buf).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let mut w = Writer::new();
    w.var_int(sb("player_input")).u8(0x20);
    c.send_raw(&w.buf).await.unwrap();
    let off = wait(&mut c, 30, |e| {
        if matches!(e, Event::EntityPassengers { .. } | Event::Position(_)) {
            println!("after sneak: {e:?}");
        }
        match e {
            Event::Position(p) => Some(*p),
            _ => None,
        }
    })
    .await
    .expect("dismount position not received");
    println!("dismounted at {off:?}");
    let dx = off[0] - start_x;
    assert!(dx > 1.0, "player did not ride away: {off:?}");
    let mut w = Writer::new();
    w.var_int(sb("player_input")).u8(0);
    c.send_raw(&w.buf).await.unwrap();
    println!("PASS");
}
