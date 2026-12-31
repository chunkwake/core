//! Скелет-лошадь: флаги, атрибуты, седло, ловушка `SkeletonTrap`.
//!
//! `skeleton_horse_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_interact: i32,
    cb_meta: i32,
    cb_chat: i32,
    horse_type: i32,
    skeleton_type: i32,
    horse: Option<i32>,
    skeleton_spawned: bool,
    chat: String,
    flags: Option<u8>,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            out.push_str(&flatten(arg));
            out.push(' ');
        }
    }
    out
}

fn last_number(text: &str) -> Option<f64> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|s| !s.is_empty() && *s != "-")
        .filter_map(|s| s.parse().ok())
        .next_back()
}

fn flags(body: &[u8]) -> Option<u8> {
    let mut out = None;
    for i in 0..body.len().saturating_sub(1) {
        if body[i] == 18 && body[i + 1] == 0 && i + 2 < body.len() {
            out = Some(body[i + 2]);
        }
    }
    out
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_meta {
                if let Some(f) = flags(&body) {
                    self.flags = Some(f);
                }
            } else if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&flatten(&component));
                    self.chat.push('\n');
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let ev = match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(ev)) => ev,
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            };
            match ev {
                Event::EntitySpawned {
                    entity_id, kind, ..
                } if kind == self.horse_type => self.horse = Some(entity_id),
                Event::EntitySpawned { kind, .. } if kind == self.skeleton_type => {
                    self.skeleton_spawned = true;
                }
                _ => {}
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
    }

    async fn data(&mut self, query: &str) -> String {
        self.pump(100).await;
        self.chat.clear();
        let mut w = self.packet(self.sb_command);
        w.string(&format!("data get entity {query}"));
        self.c.send_raw(&w.buf).await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while self.chat.trim().is_empty() && tokio::time::Instant::now() < deadline {
            self.pump(100).await;
        }
        std::mem::take(&mut self.chat)
    }

    async fn value(&mut self, path: &str) -> f64 {
        let text = self
            .data(&format!("@e[type=minecraft:skeleton_horse,limit=1] {path}"))
            .await;
        last_number(&text).unwrap_or_else(|| panic!("нет {path}: {text}"))
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let ty = |n: &str| {
        reg["minecraft:entity_type"]["entries"][n]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_select: sb("set_carried_item"),
        sb_interact: sb("interact"),
        cb_meta,
        cb_chat,
        horse_type: ty("minecraft:skeleton_horse"),
        skeleton_type: ty("minecraft:skeleton"),
        horse: None,
        skeleton_spawned: false,
        chat: String::new(),
        flags: None,
    };
    p.c.capture_also = vec![cb_meta, cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 2 true".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 12,
            Z - 12,
            X + 28,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 28,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:skeleton_horse {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,attributes:[{{id:\"minecraft:max_health\",base:15.0d}},{{id:\"minecraft:movement_speed\",base:0.2d}},{{id:\"minecraft:jump_strength\",base:0.8d}}]}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    for _ in 0..20 {
        if p.horse.is_some() {
            break;
        }
        p.pump(150).await;
    }
    let horse = p.horse.expect("скелет-лошадь не заспавнилась");

    assert_eq!(
        p.flags,
        Some(2),
        "флаг TAME не синхронизирован: {:?}",
        p.flags
    );
    println!("skeleton horse flags metadata ok");

    assert_eq!(p.value("Tame").await, 1.0);
    assert_eq!(p.value("Health").await, 15.0);
    assert_eq!(p.value("SkeletonTrap").await, 0.0);
    println!("skeleton horse attributes nbt ok");

    p.cmd("item replace entity @s hotbar.0 with minecraft:saddle")
        .await;
    p.select(0).await;
    p.interact(horse).await;
    let eq = p
        .data("@e[type=minecraft:skeleton_horse,limit=1] equipment")
        .await;
    assert!(eq.contains("minecraft:saddle"), "седло не надето: {eq}");
    println!("skeleton horse saddle equip ok");

    p.cmd("item replace entity @s hotbar.0 with minecraft:diamond_horse_armor")
        .await;
    p.select(0).await;
    p.interact(horse).await;
    let eq = p
        .data("@e[type=minecraft:skeleton_horse,limit=1] equipment")
        .await;
    assert!(
        !eq.contains("diamond_horse_armor"),
        "броня не должна надеваться: {eq}"
    );
    println!("skeleton horse armor rejected ok");

    // Ловушка: далеко от игрока (20 блоков), время заморожено persistence.
    p.cmd("kill @e[type=minecraft:skeleton_horse]").await;
    p.pump(300).await;
    p.horse = None;
    p.flags = None;
    p.cmd(&format!(
        "summon minecraft:skeleton_horse {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b,SkeletonTrap:1b,SkeletonTrapTime:123}}",
        X + 20
    ))
    .await;
    for _ in 0..20 {
        if p.horse.is_some() {
            break;
        }
        p.pump(150).await;
    }
    let horse = p.horse.expect("лошадь-ловушка не заспавнилась");
    assert_eq!(p.value("SkeletonTrap").await, 1.0);
    assert_eq!(p.value("SkeletonTrapTime").await, 123.0);
    assert_eq!(p.value("Tame").await, 0.0);
    println!("skeleton horse trap nbt ok");

    // Игрок в 10 блоках снимает ловушку и спавнит скелета.
    p.cmd(&format!("tp @s {}.5 {Y} {Z}.5 90 0", X + 19)).await;
    p.skeleton_spawned = false;
    p.pump(600).await;
    assert_eq!(p.value("SkeletonTrap").await, 0.0);
    assert_eq!(p.value("Tame").await, 1.0);
    if !p.skeleton_spawned {
        let skel = p
            .data("@e[type=minecraft:skeleton,distance=..8,limit=1] id")
            .await;
        assert!(
            skel.contains("skeleton"),
            "скелет из ловушки не появился: {skel}"
        );
    }
    let _ = horse;
    println!("skeleton horse trap trigger ok");
    println!("skeleton_horse_probe: ok");
}
