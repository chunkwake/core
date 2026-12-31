//! Лягушка: `DATA_VARIANT_ID` (18, FROG_VARIANT/27), `DATA_TONGUE_TARGET_ID`
//! (19, OPTIONAL_UNSIGNED_INT/19) и поедание мелкого слизня.
//!
//! `frog_probe <addr> <packets.json>`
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
    warm: bool,
    cold: bool,
    tongue: bool,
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
                if body.windows(3).any(|w| w == [18, 27, 2]) {
                    self.warm = true;
                }
                if self.warm && body.windows(3).any(|w| w == [18, 27, 0]) {
                    self.cold = true;
                }
                // OPTIONAL_UNSIGNED_INT: 19, сериализатор 19, id+1 != 0.
                if body
                    .windows(3)
                    .any(|w| w[0] == 19 && w[1] == 19 && w[2] != 0)
                {
                    self.tongue = true;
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
        warm: false,
        cold: false,
        tongue: false,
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
            "summon minecraft:frog {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,variant:\"warm\"}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    assert!(p.warm, "FROG_VARIANT=warm (18/27) не синхронизирован");
    println!("frog variant metadata ok");

    p.cold = false;
    p.cmd("data merge entity @e[type=minecraft:frog,limit=1] {variant:\"cold\"}")
        .await;
    p.pump(800).await;
    assert!(p.cold, "FROG_VARIANT=cold не синхронизирован");
    println!("frog variant merge ok");

    // Мелкий слизень — добыча языка (`Frog.canEat`).
    p.cmd(&format!(
        "summon minecraft:slime {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,Size:0}}",
        X + 7
    ))
    .await;
    p.pump(1200).await;

    let mut waited = 0;
    let gone = loop {
        if p.check(
            &format!("unless entity @e[type=minecraft:slime,x={X},y={Y},z={Z},distance=..12]"),
            "SLIME_GONE",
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
    assert!(gone, "лягушка не съела мелкого слизня за 20 с");
    assert!(p.tongue, "DATA_TONGUE_TARGET_ID не синхронизирован");
    println!("frog tongue eats small slime ok");
    println!("frog_probe: ok");
}
