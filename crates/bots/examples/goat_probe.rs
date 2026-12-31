//! Коза: `Goat.DATA_IS_SCREAMING_GOAT` (18), `DATA_HAS_LEFT_HORN` (19),
//! `DATA_HAS_RIGHT_HORN` (20), NBT и таран.
//!
//! `goat_probe <addr> <packets.json>`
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
    screaming: bool,
    hornless_left: bool,
    not_screaming: bool,
    horn_left: bool,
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
                // `DATA_IS_SCREAMING_GOAT` (18) и `DATA_HAS_LEFT_HORN` (19):
                // BOOLEAN — сериализатор 8.
                if body.windows(3).any(|w| w == [18, 8, 1]) {
                    self.screaming = true;
                }
                if self.screaming && body.windows(3).any(|w| w == [18, 8, 0]) {
                    self.not_screaming = true;
                }
                if body.windows(3).any(|w| w == [19, 8, 0]) {
                    self.hornless_left = true;
                }
                if body.windows(3).any(|w| w == [19, 8, 1]) {
                    self.horn_left = true;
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
        screaming: false,
        hornless_left: false,
        not_screaming: false,
        horn_left: false,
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
            "summon minecraft:goat {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,IsScreamingGoat:1b,HasLeftHorn:0b}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    assert!(
        p.screaming,
        "DATA_IS_SCREAMING_GOAT=true не синхронизирован"
    );
    assert!(
        p.hornless_left,
        "DATA_HAS_LEFT_HORN=false не синхронизирован"
    );
    println!("goat screaming + horn metadata ok");

    p.not_screaming = false;
    p.horn_left = false;
    p.cmd("data merge entity @e[type=minecraft:goat,limit=1] {IsScreamingGoat:0b,HasLeftHorn:1b}")
        .await;
    p.pump(800).await;
    assert!(
        p.not_screaming,
        "DATA_IS_SCREAMING_GOAT=false не синхронизирован"
    );
    assert!(p.horn_left, "DATA_HAS_LEFT_HORN=true не синхронизирован");
    println!("goat screaming + horn merge ok");

    // Игрока уводим, чтобы коза выбрала курицу, и ждём таран
    // (крикун: 100–300 тиков между таранами).
    p.cmd(&format!("tp @s {}.5 {Y} {Z}.5 90 0", X + 40)).await;
    p.cmd(&format!(
        "summon minecraft:goat {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,IsScreamingGoat:1b}}",
        X + 3
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:chicken {}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}",
        X + 8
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
        if waited >= 45_000 {
            break false;
        }
        p.pump(500).await;
    };
    assert!(gone, "коза не затоптала курицу за 45 с");
    println!("goat ram ok");
    println!("goat_probe: ok");
}
