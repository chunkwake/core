//! Camel dash probe: mount a saddled camel, release the jump control to dash,
//! then check the cooldown through `set_entity_data` (index 19, BOOLEAN).
//!
//! `camel_dash_probe <addr> <packets.json>`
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

/// Читает пакеты `ms` миллисекунд, возвращая число новых `DASH=true`.
async fn pump(c: &mut Client, ms: u64, seen: &mut usize) -> usize {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, c.next_event()).await {
        // просто вычитываем, capture копит пакеты
    }
    let mut count = 0;
    for body in &c.captured[*seen..] {
        if body.windows(3).any(|w| w == [19, 10, 1]) {
            count += 1;
        }
    }
    *seen = c.captured.len();
    count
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
    let camel_ty = reg["minecraft:entity_type"]["entries"]["minecraft:camel"]["protocol_id"]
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
    // Раннер убивает старых мобов через 15 с и призывает верблюда позже:
    // не цепляемся к старому верблюду из уже загруженных чанков.
    tokio::time::sleep(Duration::from_secs(16)).await;
    c.capture = Some(cb("set_entity_data"));
    let camel = wait(&mut c, 60, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } if *kind == camel_ty
            && ((pos[0] - spawn[0]).powi(2)
                + (pos[1] - spawn[1]).powi(2)
                + (pos[2] - spawn[2]).powi(2))
            .sqrt()
                < 6.0 =>
        {
            Some(*entity_id)
        }
        _ => None,
    })
    .await
    .expect("camel not spawned near the player");

    let mut w = Writer::new();
    w.var_int(sb("interact"))
        .var_int(camel)
        .var_int(0)
        .u8(0)
        .bool(false);
    c.send_raw(&w.buf).await.unwrap();
    let mut riders = wait(&mut c, 5, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == camel => Some(passengers.clone()),
        _ => None,
    })
    .await;
    if riders.is_none() {
        // Цель могла быть старым мобом, убитым раннером: пробуем ещё раз.
        c.send_raw(&w.buf).await.unwrap();
        riders = wait(&mut c, 5, |e| match e {
            Event::EntityPassengers {
                vehicle,
                passengers,
            } if *vehicle == camel => Some(passengers.clone()),
            _ => None,
        })
        .await;
    }
    let riders = riders.expect("camel not mounted");
    println!("passengers {riders:?}");
    assert!(!riders.is_empty(), "camel has no passenger after interact");

    let mut seen = c.captured.len();
    let dash = |input: u8| {
        let mut w = Writer::new();
        w.var_int(sb("player_input")).u8(input);
        w.buf
    };
    // Нажатие/отпускание прыжка: рывок срабатывает на отпускании.
    c.send_raw(&dash(0x10)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    c.send_raw(&dash(0)).await.unwrap();
    let first = pump(&mut c, 2500, &mut seen).await;
    println!("first dash flags: {first}");
    assert!(
        first > 0,
        "DASH flag did not appear after the first release"
    );

    // Второй рывок внутри 55 тиков должен быть отклонён.
    c.send_raw(&dash(0x10)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    c.send_raw(&dash(0)).await.unwrap();
    let early = pump(&mut c, 2500, &mut seen).await;
    println!("cooldown dash flags: {early}");
    assert_eq!(early, 0, "DASH fired during the 55-tick cooldown");

    // Ждём кулдаун и пробуем снова.
    let _ = pump(&mut c, 16000, &mut seen).await;
    c.send_raw(&dash(0x10)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    c.send_raw(&dash(0)).await.unwrap();
    let second = pump(&mut c, 2500, &mut seen).await;
    println!("second dash flags: {second}");
    assert!(second > 0, "DASH did not fire after the cooldown");
    println!("PASS");
}
