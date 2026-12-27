//! Skeleton horse trap probe: summon a trap horse near the player, then wait
//! for the visual lightning and three skeleton horses with skeleton riders.
//!
//! `skeleton_trap_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::collections::HashSet;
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
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let ty = |name: &str| {
        reg["minecraft:entity_type"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let horse_ty = ty("minecraft:skeleton_horse");
    let lightning_ty = ty("minecraft:lightning_bolt");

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
    tokio::time::sleep(Duration::from_secs(16)).await;

    let loaded = |id: i32| {
        let mut w = Writer::new();
        w.var_int(id);
        w.buf
    };
    c.send_raw(&loaded(sb("player_loaded"))).await.unwrap();
    for line in [
        "execute at rider run fill ~-5 ~-1 ~-5 ~5 ~-1 ~5 minecraft:stone",
        "execute at rider run fill ~-5 ~ ~-5 ~5 ~5 ~5 minecraft:air",
        "gamemode survival rider",
        "difficulty normal",
        "clear rider",
        "execute at rider run kill @e[type=!minecraft:player,distance=..32]",
        "execute at rider run summon minecraft:skeleton_horse ~3 ~ ~ \
         {SkeletonTrap:1b}",
        "execute at rider run data get entity @e[type=minecraft:skeleton_horse,limit=1] \
         SkeletonTrap",
        "execute at rider run data get entity @e[type=minecraft:skeleton_horse,limit=1] \
         Tame",
    ] {
        c.send_raw(&command(sb("chat_command"), line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(350)).await;
    }

    let lightning = wait(&mut c, 20, |e| match e {
        Event::EntitySpawned { kind, pos, .. }
            if *kind == lightning_ty
                && ((pos[0] - spawn[0]).powi(2)
                    + (pos[1] - spawn[1]).powi(2)
                    + (pos[2] - spawn[2]).powi(2))
                .sqrt()
                    < 16.0 =>
        {
            Some(*pos)
        }
        _ => None,
    })
    .await
    .expect("trap did not spawn lightning");
    println!("trap lightning at {lightning:?}");

    let mut mounted: HashSet<i32> = HashSet::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while mounted.len() < 3 {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        match tokio::time::timeout(left, c.next_event()).await {
            Ok(Ok(Event::EntityPassengers {
                vehicle,
                passengers,
            })) if !passengers.is_empty() => {
                mounted.insert(vehicle);
            }
            Ok(Ok(Event::EntitySpawned { kind, .. })) if kind == horse_ty => {}
            Ok(Ok(_)) => {}
            Ok(Err(_)) | Err(_) => break,
        }
    }
    assert_eq!(
        mounted.len(),
        3,
        "expected three mounted skeleton horses, got {mounted:?}"
    );
    println!("three skeleton horses mounted: {mounted:?}");
    println!("PASS");
}
