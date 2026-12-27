//! Camel two-passenger probe: two bots mount the same saddled camel, the first
//! one dismounts, and the rear passenger must become the controller.
//!
//! `camel_seat_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::collections::VecDeque;
use std::time::Duration;

struct Bot {
    c: Client,
    queued: VecDeque<Event>,
}

impl Bot {
    fn new(c: Client) -> Self {
        Self {
            c,
            queued: VecDeque::new(),
        }
    }

    async fn send(&mut self, data: &[u8]) {
        self.c.send_raw(data).await.unwrap();
    }
}

async fn pump_both(a: &mut Bot, b: &mut Bot, ms: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return;
        }
        let (ra, rb) = tokio::join!(
            tokio::time::timeout(left, a.c.next_event()),
            tokio::time::timeout(left, b.c.next_event()),
        );
        if let Ok(Ok(ev)) = ra {
            a.queued.push_back(ev);
        }
        if let Ok(Ok(ev)) = rb {
            b.queued.push_back(ev);
        }
    }
}

/// Ждёт событие на `a`, но продолжает читать `b`, чтобы второй бот не отвалился
/// по keepalive и не потерял свои пакеты.
async fn wait_on<T>(
    a: &mut Bot,
    b: &mut Bot,
    secs: u64,
    mut f: impl FnMut(&Event) -> Option<T>,
) -> Option<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        while let Some(ev) = a.queued.pop_front() {
            if let Some(v) = f(&ev) {
                return Some(v);
            }
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return None;
        }
        let (ra, rb) = tokio::join!(
            tokio::time::timeout(left, a.c.next_event()),
            tokio::time::timeout(left, b.c.next_event()),
        );
        if let Ok(Ok(ev)) = ra {
            a.queued.push_back(ev);
        }
        if let Ok(Ok(ev)) = rb {
            b.queued.push_back(ev);
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let sb = |n: &str| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let camel_ty = reg["minecraft:entity_type"]["entries"]["minecraft:camel"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;

    let mut rider = Bot::new(
        Client::connect(
            &a[1],
            "rider",
            Ids::load(&table).unwrap(),
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap(),
    );
    let mut rear = Bot::new(
        Client::connect(
            &a[1],
            "rider2",
            Ids::load(&table).unwrap(),
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap(),
    );
    let spawn = wait_on(&mut rider, &mut rear, 30, |e| match e {
        Event::Position(p) => Some(*p),
        _ => None,
    })
    .await
    .unwrap();
    wait_on(&mut rear, &mut rider, 30, |e| match e {
        Event::Position(_) => Some(()),
        _ => None,
    })
    .await
    .unwrap();
    // Даём боту загрузить чанки вокруг точки появления; харнесс тем временем
    // телепортирует второго игрока и призывает верблюда рядом с первым.
    pump_both(&mut rider, &mut rear, 16_000).await;
    // Спавн старого верблюда из загруженного чанка не должен принять за нового.
    rider.queued.clear();
    rear.queued.clear();

    let (camel, camel_pos) = wait_on(&mut rider, &mut rear, 60, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } if *kind == camel_ty
            && ((pos[0] - spawn[0]).powi(2)
                + (pos[1] - spawn[1]).powi(2)
                + (pos[2] - spawn[2]).powi(2))
            .sqrt()
                < 8.0 =>
        {
            Some((*entity_id, *pos))
        }
        _ => None,
    })
    .await
    .expect("camel not spawned near the player");
    println!("camel {camel} at {camel_pos:?}, spawn {spawn:?}");

    // `hasClientLoaded`: без подтверждения загрузки сервер отбрасывает interact.
    let loaded = |id: i32| {
        let mut w = Writer::new();
        w.var_int(id);
        w.buf
    };
    rider.send(&loaded(sb("player_loaded"))).await;
    rear.send(&loaded(sb("player_loaded"))).await;
    pump_both(&mut rider, &mut rear, 300).await;

    let interact = |id: i32| {
        let mut w = Writer::new();
        w.var_int(sb("interact"))
            .var_int(id)
            .var_int(0)
            .u8(0)
            .bool(false);
        w.buf
    };
    rider.send(&interact(camel)).await;
    let first = wait_on(&mut rider, &mut rear, 15, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == camel && passengers.len() == 1 => Some(passengers.clone()),
        _ => None,
    })
    .await
    .expect("first rider did not mount");
    println!("first passengers {first:?}");

    rear.send(&interact(camel)).await;
    let both = wait_on(&mut rear, &mut rider, 15, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == camel && passengers.len() == 2 => Some(passengers.clone()),
        _ => None,
    })
    .await
    .expect("second rider did not mount");
    assert!(
        both[0] != both[1],
        "the same player occupied both camel seats: {both:?}"
    );
    assert_eq!(both[0], first[0], "front seat changed on second mount");
    println!("both passengers {both:?}");

    let input = |flags: u8| {
        let mut w = Writer::new();
        w.var_int(sb("player_input")).u8(flags);
        w.buf
    };
    rider.send(&input(0x20)).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    rider.send(&input(0)).await;
    let left = wait_on(&mut rider, &mut rear, 10, |e| match e {
        Event::EntityPassengers {
            vehicle,
            passengers,
        } if *vehicle == camel && passengers.len() == 1 => Some(passengers.clone()),
        _ => None,
    })
    .await
    .expect("front rider did not dismount");
    println!("after front dismount {left:?}");

    // Задний пассажир должен стать управляющим: move_vehicle сдвигает верблюда.
    let mut w = Writer::new();
    w.var_int(sb("move_vehicle"))
        .f64(camel_pos[0] + 2.0)
        .f64(camel_pos[1])
        .f64(camel_pos[2])
        .f32(0.0)
        .f32(0.0)
        .bool(true);
    rear.send(&w.buf).await;
    let moved = wait_on(&mut rider, &mut rear, 10, |e| match e {
        Event::EntitySpawned { entity_id, pos, .. }
            if *entity_id == camel && pos[0] > camel_pos[0] + 1.0 =>
        {
            Some(*pos)
        }
        _ => None,
    })
    .await
    .expect("rear passenger did not control the camel");
    println!("rear steered camel to {moved:?}");

    rear.send(&input(0x20)).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    rear.send(&input(0)).await;
    wait_on(&mut rear, &mut rider, 15, |e| {
        if let Event::EntityPassengers {
            vehicle,
            passengers,
        } = e
            && *vehicle == camel
        {
            println!("final passengers {passengers:?}");
        }
        match e {
            Event::EntityPassengers {
                vehicle,
                passengers,
            } if *vehicle == camel && passengers.is_empty() => Some(()),
            _ => None,
        }
    })
    .await
    .expect("rear rider did not dismount");
    println!("PASS");
}
