//! Strider riding probe: mount a saddled strider, check the passenger list,
//! then dismount with sneak.
//!
//! `strider_ride_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

/// `set_entity_data`: DATA_BOOST_TIME (18, VarInt).
fn take_boost(c: &mut Client, cb_meta: i32, strider: i32) -> Option<i32> {
    for (id, body) in std::mem::take(&mut c.captured_by) {
        if id != cb_meta {
            continue;
        }
        let mut r = Reader::new(&body);
        let Ok(entity) = r.var_int() else {
            continue;
        };
        if entity != strider {
            continue;
        }
        let Ok(index) = r.u8() else {
            continue;
        };
        if index == 0xff {
            continue;
        }
        let Ok(kind) = r.var_int() else {
            continue;
        };
        if index == 18
            && kind == 1
            && let Ok(v) = r.var_int()
        {
            return Some(v);
        }
    }
    None
}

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
    let strider_ty = reg["minecraft:entity_type"]["entries"]["minecraft:strider"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;

    let cb_meta = table
        .id(State::Play, Direction::Clientbound, "set_entity_data")
        .unwrap();
    let mut c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![cb_meta];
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
        "execute at rider run fill ~-5 ~ ~-5 ~5 ~4 ~5 minecraft:air",
        "gamemode survival rider",
        "clear rider",
        "execute at rider run kill @e[type=minecraft:strider,distance=..64]",
        "execute at rider run summon minecraft:strider ~2 ~ ~ \
         {PersistenceRequired:1b,equipment:{saddle:{id:\"minecraft:saddle\",count:1}}}",
    ] {
        c.send_raw(&command(sb("chat_command"), line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(350)).await;
    }

    let strider = wait(&mut c, 30, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } if *kind == strider_ty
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
    .expect("strider not spawned");
    println!("strider {strider}");

    let interact = |id: i32| {
        let mut w = Writer::new();
        w.var_int(sb("interact"))
            .var_int(id)
            .var_int(0)
            .u8(0)
            .bool(false);
        w.buf
    };
    c.send_raw(&interact(strider)).await.unwrap();
    let riders = wait(&mut c, 10, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == strider && !passengers.is_empty() => Some(passengers.clone()),
        _ => None,
    })
    .await
    .expect("strider did not accept the rider");
    println!("passengers {riders:?}");

    // `FoodOnAStickItem.use`: гриб на палке взбадривает страйдера и
    // синхронизирует DATA_BOOST_TIME (140..980).
    c.send_raw(&command(
        sb("chat_command"),
        "item replace entity @s hotbar.0 with minecraft:warped_fungus_on_a_stick",
    ))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let mut carried = Writer::new();
    carried.var_int(sb("set_carried_item")).u16(0);
    c.send_raw(&carried.buf).await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut use_item = Writer::new();
    use_item
        .var_int(sb("use_item"))
        .var_int(0)
        .var_int(1)
        .f32(0.0)
        .f32(0.0);
    c.send_raw(&use_item.buf).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let boost = loop {
        if let Some(v) = take_boost(&mut c, cb_meta, strider) {
            break Some(v);
        }
        match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => {
                eprintln!("event error while waiting for boost: {e}");
                break None;
            }
            Err(_) => break None,
        }
    }
    .expect("DATA_BOOST_TIME not synced");
    assert!(
        (140..=980).contains(&boost),
        "boost time {boost} out of range"
    );
    println!("boost {boost}");

    let input = |flags: u8| {
        let mut w = Writer::new();
        w.var_int(sb("player_input")).u8(flags);
        w.buf
    };
    c.send_raw(&input(0x20)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    c.send_raw(&input(0)).await.unwrap();
    wait(&mut c, 10, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == strider && passengers.is_empty() => Some(()),
        _ => None,
    })
    .await
    .expect("strider did not dismount");
    println!("PASS");
}
