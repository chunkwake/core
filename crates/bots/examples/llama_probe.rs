//! Лама: сила/вариант (20/21), сундук, NBT и исчезновение торговой ламы.
//!
//! `llama_probe <addr> <packets.json>`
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
    llama_type: i32,
    llama: Option<i32>,
    chat: String,
    flags: Option<u8>,
    chest: Option<bool>,
    strength: Option<i32>,
    variant: Option<i32>,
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

/// `DATA_ID_FLAGS` (18), `DATA_ID_CHEST` (19), `STRENGTH` (20), `VARIANT` (21).
fn llama_fields(body: &[u8]) -> (Option<u8>, Option<bool>, Option<i32>, Option<i32>) {
    let mut flags = None;
    let mut chest = None;
    let mut strength = None;
    let mut variant = None;
    for i in 0..body.len().saturating_sub(1) {
        if body[i] == 18 && body[i + 1] == 0 && i + 2 < body.len() {
            flags = Some(body[i + 2]);
        }
        if body[i] == 19 && body[i + 1] == 8 && i + 2 < body.len() {
            chest = Some(body[i + 2] != 0);
        }
        if body[i] == 20 && body[i + 1] == 1 {
            let mut r = Reader::new(&body[i + 2..]);
            if let Ok(v) = r.var_int()
                && (1..=5).contains(&v)
            {
                strength = Some(v);
            }
        }
        if body[i] == 21 && body[i + 1] == 1 {
            let mut r = Reader::new(&body[i + 2..]);
            if let Ok(v) = r.var_int()
                && (0..=3).contains(&v)
            {
                variant = Some(v);
            }
        }
    }
    (flags, chest, strength, variant)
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
                let (f, chest, strength, variant) = llama_fields(&body);
                if f.is_some() {
                    self.flags = f;
                }
                if chest.is_some() {
                    self.chest = chest;
                }
                if strength.is_some() {
                    self.strength = strength;
                }
                if variant.is_some() {
                    self.variant = variant;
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
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
                && kind == self.llama_type
            {
                self.llama = Some(entity_id);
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

    async fn value(&mut self, kind: &str, path: &str) -> f64 {
        let text = self
            .data(&format!("@e[type=minecraft:{kind},limit=1] {path}"))
            .await;
        last_number(&text).unwrap_or_else(|| panic!("нет {path}: {text}"))
    }

    async fn exists(&mut self, kind: &str) -> bool {
        self.chat.clear();
        self.cmd(&format!(
            "execute if entity @e[type=minecraft:{kind},limit=1] run tellraw @s \"ENTITY_YES\""
        ))
        .await;
        self.chat.contains("ENTITY_YES")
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
        llama_type: ty("minecraft:llama"),
        llama: None,
        chat: String::new(),
        flags: None,
        chest: None,
        strength: None,
        variant: None,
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
            "summon minecraft:llama {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,ChestedHorse:1b,Strength:4,Variant:2,Items:[{{Slot:0b,id:\"minecraft:stone\",count:3}}],attributes:[{{id:\"minecraft:max_health\",base:22.5d}},{{id:\"minecraft:movement_speed\",base:0.175d}},{{id:\"minecraft:jump_strength\",base:0.5d}}]}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    for _ in 0..20 {
        if p.llama.is_some() {
            break;
        }
        p.pump(150).await;
    }
    p.llama.expect("лама не заспавнилась");

    assert_eq!(p.flags, Some(2), "флаг TAME не синхронизирован");
    assert_eq!(p.chest, Some(true), "DATA_ID_CHEST не синхронизирован");
    assert_eq!(p.strength, Some(4), "Strength не синхронизирован");
    assert_eq!(p.variant, Some(2), "Variant не синхронизирован");
    println!("llama flags chest strength variant metadata ok");

    assert_eq!(p.value("llama", "Tame").await, 1.0);
    assert_eq!(p.value("llama", "Strength").await, 4.0);
    assert_eq!(p.value("llama", "Variant").await, 2.0);
    assert_eq!(p.value("llama", "ChestedHorse").await, 1.0);
    assert_eq!(p.value("llama", "Health").await, 22.5);
    let items = p.data("@e[type=minecraft:llama,limit=1] Items").await;
    assert!(
        items.contains("minecraft:stone") && items.contains('3'),
        "Items не сохраняются: {items}"
    );
    println!("llama nbt strength variant chest ok");

    // Вторая лама без сундука: надевание сундука кликом.
    p.cmd("kill @e[type=minecraft:llama]").await;
    p.pump(300).await;
    p.llama = None;
    p.flags = None;
    p.chest = None;
    p.strength = None;
    p.variant = None;
    p.cmd(&format!(
        "summon minecraft:llama {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,Strength:3}}",
        X + 3
    ))
    .await;
    for _ in 0..20 {
        if p.llama.is_some() {
            break;
        }
        p.pump(150).await;
    }
    let llama = p.llama.expect("вторая лама не заспавнилась");
    p.cmd("item replace entity @s hotbar.0 with minecraft:chest")
        .await;
    p.select(0).await;
    p.interact(llama).await;
    p.pump(300).await;
    assert_eq!(p.chest, Some(true), "сундук не надет");
    assert_eq!(p.value("llama", "ChestedHorse").await, 1.0);
    println!("llama chest equip ok");

    // Торговая лама: NBT и исчезновение по DespawnDelay.
    p.cmd("kill @e[type=minecraft:llama]").await;
    p.cmd(&format!(
        "summon minecraft:trader_llama {}.5 {Y} {Z}.5 {{NoAI:1b,Strength:3,Variant:1,DespawnDelay:200}}",
        X + 3
    ))
    .await;
    p.pump(400).await;
    assert_eq!(p.value("trader_llama", "Strength").await, 3.0);
    assert_eq!(p.value("trader_llama", "Variant").await, 1.0);
    println!("trader llama nbt strength variant ok");
    p.cmd("kill @e[type=minecraft:trader_llama]").await;
    p.cmd(&format!(
        "summon minecraft:trader_llama {}.5 {Y} {Z}.5 {{NoAI:1b,DespawnDelay:20}}",
        X + 3
    ))
    .await;
    p.pump(2500).await;
    assert!(
        !p.exists("trader_llama").await,
        "торговая лама не исчезла по DespawnDelay"
    );
    println!("trader llama despawn ok");
    println!("llama_probe: ok");
}
