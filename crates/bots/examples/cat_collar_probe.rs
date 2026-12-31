//! Кошка: краситель ошейника (`DATA_COLLAR_COLOR` 23, NBT `CollarColor`).
//!
//! `cat_collar_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;
/// UUID игрока `boater`: a0ad1a0e-6879-328a-b398-747f79be8dc7.
const OWNER: [i32; 4] = [-1599268338, 1752773258, -1281854337, 2042531271];

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_interact: i32,
    cb_meta: i32,
    cb_chat: i32,
    cat_type: i32,
    cat: Option<i32>,
    chat: String,
    collar: Option<i32>,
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

fn collar(body: &[u8]) -> Option<i32> {
    let mut out = None;
    for i in 0..body.len().saturating_sub(1) {
        if body[i] == 23 && body[i + 1] == 1 {
            let mut r = Reader::new(&body[i + 2..]);
            if let Ok(v) = r.var_int()
                && (0..=15).contains(&v)
            {
                out = Some(v);
            }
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
                if let Some(v) = collar(&body) {
                    self.collar = Some(v);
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
                && kind == self.cat_type
            {
                self.cat = Some(entity_id);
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

    async fn has_dye(&mut self) -> bool {
        self.chat.clear();
        self.cmd(
            "execute if items entity @s hotbar.0 minecraft:lime_dye run tellraw @s \"DYE_YES\"",
        )
        .await;
        self.chat.contains("DYE_YES")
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
    let cat_type = reg["minecraft:entity_type"]["entries"]["minecraft:cat"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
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
        cat_type,
        cat: None,
        chat: String::new(),
        collar: None,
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
            X + 12,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 12,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:cat {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}],CollarColor:14}}",
            X + 3,
            OWNER[0],
            OWNER[1],
            OWNER[2],
            OWNER[3]
        ),
    ] {
        p.cmd(&line).await;
    }
    for _ in 0..20 {
        if p.cat.is_some() {
            break;
        }
        p.pump(150).await;
    }
    let cat = p.cat.expect("кошка не заспавнилась");

    assert_eq!(p.value_collar().await, 14.0, "стартовый CollarColor");
    p.cmd("item replace entity @s hotbar.0 with minecraft:lime_dye")
        .await;
    p.select(0).await;
    p.interact(cat).await;
    p.pump(300).await;
    assert_eq!(p.collar, Some(5), "DATA_COLLAR_COLOR не синхронизирован");
    assert_eq!(p.value_collar().await, 5.0, "CollarColor не сохраняется");
    assert!(!p.has_dye().await, "краситель не потратился");
    println!("cat collar dye ok");
    println!("cat_collar_probe: ok");
}

impl Probe {
    async fn value_collar(&mut self) -> f64 {
        let text = self
            .data("@e[type=minecraft:cat,limit=1] CollarColor")
            .await;
        last_number(&text).unwrap_or_else(|| panic!("нет CollarColor: {text}"))
    }
}
