//! Что видит сам игрок: части скина после входа и возрождения и достижение
//! за предмет без команд и плагинов, ускорение ракетой на элитрах,
//! инвентарь лошади и лодки с сундуком по клавише E верхом.
//!
//! `fresh_player_probe <addr> <packets.json> <registries.json>`; творческий
//! режим, бот — оператор, сервер без плагинов.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

/// `Avatar.DATA_PLAYER_MODE_CUSTOMISATION`: номер, сериализатор `BYTE`, все части.
const SKIN: [u8; 3] = [16, 0, 0x7f];

async fn drain(c: &mut Client, ms: u64) -> Vec<(i32, Vec<u8>)> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(event) = tokio::time::timeout_at(deadline, c.next_event()).await {
        event.expect("связь с сервером");
    }
    std::mem::take(&mut c.captured_by)
}

fn has(body: &[u8], what: &[u8]) -> bool {
    body.windows(what.len()).any(|w| w == what)
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let registries: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&a[3]).unwrap()).unwrap();
    let number = |registry: &str, name: &str| {
        registries[registry]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let creative = |slot: u8, name: &str| {
        let mut w = Writer::new();
        w.var_int(
            table
                .id(
                    State::Play,
                    Direction::Serverbound,
                    "set_creative_mode_slot",
                )
                .unwrap(),
        );
        w.u8(0).u8(slot).var_int(1);
        w.var_int(number("minecraft:item", name));
        w.var_int(0).var_int(0);
        w.buf
    };
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let (data, advancements) = (cb("set_entity_data"), cb("update_advancements"));
    let mut c = Client::connect(
        &a[1],
        "probe",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let (added, removed) = (cb("add_entity"), cb("remove_entities"));
    let (mount_screen, screen) = (cb("mount_screen_open"), cb("open_screen"));
    c.capture_also = vec![data, advancements, added, removed, mount_screen, screen];
    let start = loop {
        if let Event::Position(p) = c.next_event().await.unwrap() {
            break p;
        }
    };
    let me = c.entity_id;
    let skin = |got: &[(i32, Vec<u8>)]| {
        got.iter().any(|(id, body)| {
            let mut r = Reader::new(body);
            *id == data && r.var_int().unwrap() == me && has(r.remaining(), &SKIN)
        })
    };
    let mut bad = Vec::new();
    if !skin(&drain(&mut c, 3000).await) {
        bad.push("вход: нет частей скина");
    }

    c.send_raw(&creative(36, "minecraft:obsidian"))
        .await
        .unwrap();
    let got = drain(&mut c, 1000).await;
    if !got
        .iter()
        .any(|(id, body)| *id == advancements && has(body, b"story/form_obsidian"))
    {
        bad.push("обсидиан: достижения нет за секунду");
    }

    // Взлёт, планирование и ракета: клиент разгоняется, пока видит её рядом
    // с собой, поэтому она приходит один раз, с привязкой, и уходит в срок.
    let [x, mut y, z] = start;
    let step = |x: f64, y: f64| {
        let mut w = Writer::new();
        w.var_int(sb("move_player_pos"));
        w.f64(x).f64(y).f64(z).u8(0);
        w.buf
    };
    c.send_raw(&creative(6, "minecraft:elytra")).await.unwrap();
    c.send_raw(&creative(36, "minecraft:firework_rocket"))
        .await
        .unwrap();
    for _ in 0..8 {
        y += 5.0;
        c.send_raw(&step(x, y)).await.unwrap();
        drain(&mut c, 50).await;
    }
    let mut w = Writer::new();
    w.var_int(sb("player_command")).var_int(me);
    w.var_int(chunkwake_protocol::play::START_FALL_FLYING)
        .var_int(0);
    c.send_raw(&w.buf).await.unwrap();
    drain(&mut c, 200).await;
    let mut w = Writer::new();
    w.var_int(sb("use_item")).var_int(0).var_int(1);
    w.f32(0.0).f32(0.0);
    c.send_raw(&w.buf).await.unwrap();
    let mut got = Vec::new();
    for i in 1..=50 {
        c.send_raw(&step(x + f64::from(i) * 1.5, y)).await.unwrap();
        got.extend(drain(&mut c, 50).await);
    }
    let rocket = number("minecraft:entity_type", "minecraft:firework_rocket");
    let shown: Vec<i32> = got
        .iter()
        .filter(|(id, _)| *id == added)
        .filter_map(|(_, body)| {
            let mut r = Reader::new(body);
            let id = r.var_int().unwrap();
            r.uuid().unwrap();
            (r.var_int().unwrap() == rocket).then_some(id)
        })
        .collect();
    let about = |kind: i32, tail: &dyn Fn(&mut Reader<'_>, i32) -> bool| {
        got.iter().any(|(id, body)| {
            let mut r = Reader::new(body);
            *id == kind && shown.first().is_some_and(|&rocket| tail(&mut r, rocket))
        })
    };
    println!("ракета показана: {shown:?}");
    if shown.len() != 1 {
        bad.push("ракета: показана не один раз");
    }
    // `DATA_ATTACHED_TO_TARGET`: номер 9, `OPTIONAL_UNSIGNED_INT` 19, id + 1.
    if !about(data, &|r, rocket| {
        r.var_int().unwrap() == rocket
            && r.u8().unwrap() == 9
            && r.var_int().unwrap() == 19
            && r.var_int().unwrap() == me + 1
    }) {
        bad.push("ракета: не привязана к игроку");
    }
    if !about(removed, &|r, rocket| {
        (0..r.var_int().unwrap()).any(|_| r.var_int().unwrap() == rocket)
    }) {
        bad.push("ракета: не исчезла за 2.5 секунды");
    }

    let command = |line: &str| {
        let mut w = Writer::new();
        w.var_int(sb("chat_command"));
        w.string(line);
        w.buf
    };
    for (kind, nbt, want, name) in [
        (
            "horse",
            "{Tame:1b}",
            mount_screen,
            "лошадь: окно не открылось",
        ),
        (
            "oak_chest_boat",
            "{}",
            screen,
            "лодка с сундуком: окно не открылось",
        ),
    ] {
        for line in [
            format!("summon {kind} ~ ~ ~ {nbt}"),
            format!("ride @s mount @e[type={kind},limit=1,sort=nearest]"),
        ] {
            c.send_raw(&command(&line)).await.unwrap();
            drain(&mut c, 300).await;
        }
        let mut w = Writer::new();
        w.var_int(sb("player_command")).var_int(me);
        w.var_int(chunkwake_protocol::play::OPEN_INVENTORY)
            .var_int(0);
        c.send_raw(&w.buf).await.unwrap();
        let got = drain(&mut c, 500).await;
        if !got.iter().any(|(id, _)| *id == want) {
            bad.push(name);
        }
        c.send_raw(&command("ride @s dismount")).await.unwrap();
        drain(&mut c, 300).await;
    }

    let mut w = Writer::new();
    w.var_int(sb("chat_command"));
    w.string("kill @s");
    c.send_raw(&w.buf).await.unwrap();
    drain(&mut c, 1500).await;
    let mut w = Writer::new();
    w.var_int(sb("client_command")).var_int(0);
    c.send_raw(&w.buf).await.unwrap();
    if !skin(&drain(&mut c, 2000).await) {
        bad.push("возрождение: нет частей скина");
    }
    assert!(bad.is_empty(), "{bad:?}");
    println!("fresh_player: ok");
}
