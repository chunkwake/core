//! Horse taming probe: mount an untamed horse until it is tamed, checking the
//! buck teleport and the taming-success entity event.
//!
//! `horse_taming_probe <addr> <packets.json>`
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

/// `entity_event`: entity id (`i32` big-endian) and event byte.
fn entity_event(body: &[u8]) -> Option<(i32, u8)> {
    let id = i32::from_be_bytes(body.get(..4)?.try_into().ok()?);
    Some((id, *body.get(4)?))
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
    c.capture = Some(cb("entity_event"));
    let (horse, _) = wait(&mut c, 60, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } if *kind == horse_ty
            && ((pos[0] - spawn[0]).powi(2)
                + (pos[1] - spawn[1]).powi(2)
                + (pos[2] - spawn[2]).powi(2))
            .sqrt()
                < 4.0 =>
        {
            Some((*entity_id, *kind))
        }
        _ => None,
    })
    .await
    .expect("horse not spawned near the player");
    println!("horse {horse}");

    let interact = |horse: i32| {
        let mut w = Writer::new();
        w.var_int(sb("interact"))
            .var_int(horse)
            .var_int(0)
            .u8(0)
            .bool(false);
        w.buf
    };
    c.send_raw(&interact(horse)).await.unwrap();
    let mut captured = 0usize;
    let mut bucks = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    loop {
        let ev = match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(ev)) => ev,
            Ok(Err(e)) => panic!("event error: {e}"),
            Err(_) => panic!("horse not tamed in time (bucks: {bucks})"),
        };
        match ev {
            Event::EntityPassengers {
                vehicle,
                passengers,
            } if vehicle == horse => {
                println!("passengers {passengers:?}");
            }
            Event::Position(p) => {
                bucks += 1;
                println!("buck #{bucks} to {p:?}");
                c.send_raw(&interact(horse)).await.unwrap();
            }
            _ => {}
        }
        let tamed = c.captured[captured..]
            .iter()
            .any(|body| entity_event(body) == Some((horse, 7)));
        captured = c.captured.len();
        if tamed {
            println!("tamed after {bucks} bucks");
            println!("PASS");
            return;
        }
    }
}
