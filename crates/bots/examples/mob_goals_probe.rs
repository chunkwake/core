//! Повадки мобов: волк бросается на того, кого ударил хозяин, панда садится
//! с найденным бамбуком, белый медведь встаёт на дыбы перед ударом.
//!
//! `mob_goals_probe <addr> <packets.json>` — боту `probe` нужны права оператора.

use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::{Duration, Instant};

const X: i32 = 4_200;
const Y: i32 = 100;
const Z: i32 = 90;

fn flatten(v: &serde_json::Value, out: &mut String) {
    if let Some(s) = v.as_str() {
        out.push_str(s);
        return;
    }
    if let Some(s) = v.get("text").and_then(serde_json::Value::as_str) {
        out.push_str(s);
    }
    for key in ["with", "extra"] {
        if let Some(args) = v.get(key).and_then(serde_json::Value::as_array) {
            for arg in args {
                flatten(arg, out);
                out.push(' ');
            }
        }
    }
}

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    cb_add: i32,
    cb_meta: i32,
    sb_attack: i32,
    /// Появившиеся сущности: номер и тип.
    seen: Vec<(i32, i32)>,
    /// Пакеты метаданных: номер и тело.
    metas: Vec<(i32, Vec<u8>)>,
}

impl Probe {
    async fn pump(&mut self, ms: u64) -> String {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        let mut chat = String::new();
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat
                && let Ok(component) = text::read_component(&mut Reader::new(&body))
            {
                flatten(&component, &mut chat);
                chat.push(' ');
            } else if id == self.cb_add {
                let mut r = Reader::new(&body);
                let entity = r.var_int().unwrap();
                r.uuid().unwrap();
                self.seen.push((entity, r.var_int().unwrap()));
            } else if id == self.cb_meta {
                let entity = Reader::new(&body).var_int().unwrap();
                self.metas.push((entity, body));
            }
        }
        chat
    }

    async fn cmd(&mut self, line: &str, ms: u64) -> String {
        let mut w = Writer::new();
        w.var_int(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(ms).await
    }

    /// Все числа ответа `/data get entity … path`.
    async fn numbers(&mut self, kind: &str, path: &str) -> Vec<f64> {
        let line = format!("data get entity @e[type=minecraft:{kind},limit=1] {path}");
        let reply = self.cmd(&line, 60).await;
        let data = reply.rsplit("data:").next().unwrap_or("").to_owned();
        data.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-')))
            .filter_map(|v| v.parse().ok())
            .collect()
    }

    async fn arena(&mut self, mobs: &[String]) {
        self.cmd("kill @e[type=!minecraft:player]", 200).await;
        for m in mobs {
            self.cmd(&format!("summon {m}"), 60).await;
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let cb = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let cb_chat = cb("system_chat");
    let c = Client::connect(
        &a[1],
        "probe",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        sb_command: table
            .id(State::Play, Direction::Serverbound, "chat_command")
            .unwrap(),
        cb_chat,
        cb_add: cb("add_entity"),
        cb_meta: cb("set_entity_data"),
        sb_attack: table
            .id(State::Play, Direction::Serverbound, "attack")
            .unwrap(),
        seen: Vec::new(),
        metas: Vec::new(),
    };
    p.c.capture_also = vec![cb_chat, p.cb_add, p.cb_meta];
    p.pump(1200).await;
    for line in [
        "difficulty hard".to_string(),
        "gamemode creative".to_string(),
        "gamerule doMobSpawning false".to_string(),
        "time set midnight".to_string(),
        format!("tp @s {X}.5 {Y} {}.5 0 20", Z - 2),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 16,
            Y - 1,
            Z - 10,
            X + 16,
            Y - 1,
            Z + 10
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 16,
            Z - 10,
            X + 16,
            Y + 8,
            Z + 10
        ),
    ] {
        p.cmd(&line, 200).await;
    }
    p.c.confirm_loaded().await.unwrap();

    let tough = "attributes:[{id:\"minecraft:max_health\",base:900.0}],Health:900f";
    // Волк: корова ничем его не злит, пока её не ударит хозяин.
    p.seen.clear();
    p.arena(&[
        format!("minecraft:cow {X}.5 {Y} {Z}.5 {{NoAI:1b,{tough}}}"),
        format!("minecraft:wolf {}.5 {Y} {Z}.5", X + 4),
    ])
    .await;
    let cow = p.seen.first().expect("корова не появилась").0;
    p.cmd(
        "data modify entity @e[type=minecraft:wolf,limit=1] Owner set from entity @s UUID",
        1500,
    )
    .await;
    let calm = p.numbers("cow", "Health").await[0];
    assert_eq!(calm, 900.0, "волк напал сам");
    let mut w = Writer::new();
    w.var_int(p.sb_attack).var_int(cow);
    p.c.send_raw(&w.buf).await.unwrap();
    p.pump(150).await;
    let hit = p.numbers("cow", "Health").await[0];
    assert!(hit < calm, "удар хозяина не прошёл");
    let start = Instant::now();
    let mut health = hit;
    while health > hit - 3.0 && start.elapsed() < Duration::from_secs(12) {
        health = p.numbers("cow", "Health").await[0];
    }
    assert!(health <= hit - 3.0, "волк не вступился: {hit} → {health}");
    println!("wolf joins its owner's fight ok ({hit} -> {health})");

    // Панда: берёт бамбук с земли и садится (флаг 8 в поле 23).
    p.metas.clear();
    p.arena(&[
        format!("minecraft:panda {X}.5 {Y} {}.5", Z + 4),
        format!(
            "minecraft:item {}.5 {Y} {}.5 {{Item:{{id:\"minecraft:bamboo\",count:3}}}}",
            X + 4,
            Z + 4
        ),
    ])
    .await;
    let start = Instant::now();
    let mut sat = false;
    while !sat && start.elapsed() < Duration::from_secs(15) {
        p.pump(200).await;
        sat = p
            .metas
            .iter()
            .any(|(_, b)| b.windows(3).any(|w| w[..2] == [23, 0] && w[2] & 8 != 0));
    }
    let held = p
        .cmd(
            "data get entity @e[type=minecraft:panda,limit=1] equipment",
            150,
        )
        .await;
    assert!(sat && held.contains("bamboo"), "панда: {sat} {held}");
    println!("panda sits down with found bamboo ok");

    // Медведь: стойка — `DATA_STANDING_ID` 18.
    p.metas.clear();
    p.arena(&[format!("minecraft:polar_bear {X}.5 {Y} {}.5", Z + 5)])
        .await;
    for line in [
        "effect give @s minecraft:resistance 60 4 true",
        "gamemode survival",
        "damage @e[type=minecraft:polar_bear,limit=1] 1 minecraft:player_attack by @s",
    ] {
        p.cmd(line, 100).await;
    }
    let start = Instant::now();
    let (mut up, mut down) = (false, false);
    while !(up && down) && start.elapsed() < Duration::from_secs(12) {
        p.pump(200).await;
        for (_, b) in p.metas.drain(..) {
            up |= b.windows(3).any(|w| w == [18, 8, 1]);
            down |= up && b.windows(3).any(|w| w == [18, 8, 0]);
        }
    }
    p.cmd("gamemode creative", 100).await;
    assert!(up && down, "медведь: встал {up}, опустился {down}");
    println!("polar bear rears before the blow ok");
    p.arena(&[]).await;
    println!("mob_goals_probe: ok");
}
