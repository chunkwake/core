//! Лиса: `Fox.DATA_TYPE_ID` (18), `DATA_FLAGS_ID` (19), NBT `Type`/`Sitting`/
//! `Crouching`/`Sleeping` и охота на кур.
//!
//! `fox_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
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
    cb_meta: i32,
    cb_chat: i32,
    chat: String,
    snow: bool,
    red: bool,
    sleeping_crouching: bool,
    sleeping_only: bool,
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

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_meta {
                // `DATA_TYPE_ID`: 18, INT (1), значение 1 = snow.
                if body.windows(3).any(|w| w == [18, 1, 1]) {
                    self.snow = true;
                }
                if self.snow && body.windows(3).any(|w| w == [18, 1, 0]) {
                    self.red = true;
                }
                // `DATA_FLAGS_ID`: 19, BYTE (0): 1|4|32 = 37, затем 1|32 = 33.
                if body.windows(3).any(|w| w == [19, 0, 37]) {
                    self.sleeping_crouching = true;
                }
                if body.windows(3).any(|w| w == [19, 0, 33]) {
                    self.sleeping_only = true;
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
            let _ = ev;
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }

    async fn check(&mut self, condition: &str, marker: &str) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            self.chat.clear();
            self.cmd(&format!("execute {condition} run tellraw @s \"{marker}\""))
                .await;
            if self.chat.contains(marker) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(150).await;
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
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
        cb_meta,
        cb_chat,
        chat: String::new(),
        snow: false,
        red: false,
        sleeping_crouching: false,
        sleeping_only: false,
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
            X + 52,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 52,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:fox {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b,Type:\"snow\",Sitting:1b,Crouching:1b,Sleeping:1b}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    assert!(p.snow, "DATA_TYPE_ID=snow (18) не синхронизирован");
    assert!(
        p.sleeping_crouching,
        "DATA_FLAGS_ID sitting|sleeping не синхронизирован"
    );
    println!("fox type + flags metadata ok");

    // `data merge` возвращает красный вариант и снимает crouching.
    p.red = false;
    p.sleeping_only = false;
    p.cmd("data merge entity @e[type=minecraft:fox,limit=1] {Type:\"red\",Crouching:0b}")
        .await;
    p.pump(800).await;
    assert!(p.red, "DATA_TYPE_ID=red не синхронизирован");
    assert!(
        p.sleeping_only,
        "DATA_FLAGS_ID без crouching не синхронизирован"
    );
    println!("fox type + flags merge ok");

    // Игрока уводим за 16 блоков, чтобы лиса не убегала, и проверяем охоту.
    p.cmd(&format!("tp @s {}.5 {Y} {Z}.5 90 0", X + 40)).await;
    p.cmd(&format!(
        "summon minecraft:chicken {}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}",
        X + 7
    ))
    .await;
    p.pump(800).await;

    let mut waited = 0;
    let gone = loop {
        if p.check(
            &format!("unless entity @e[type=minecraft:chicken,x={X},y={Y},z={Z},distance=..12]"),
            "CHICKEN_GONE",
        )
        .await
        {
            break true;
        }
        waited += 750;
        if waited >= 20_000 {
            break false;
        }
        p.pump(500).await;
    };
    assert!(gone, "лиса не убила курицу за 20 с");
    println!("fox hunts chicken ok");
    println!("fox_probe: ok");
}
