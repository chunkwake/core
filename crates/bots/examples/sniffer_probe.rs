//! Сниффер: `DATA_STATE` (18, SNIFFER_STATE/35) и `DATA_DROP_SEED_AT_TICK`
//! (19), выкапывание древнего семени.
//!
//! `sniffer_probe <addr> <packets.json>`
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
    digging: bool,
    seed_tick: bool,
    happy: bool,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return s.to_owned();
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
                if body.windows(3).any(|w| w == [18, 35, 5]) {
                    self.digging = true;
                }
                if body.windows(3).any(|w| w == [18, 35, 1]) {
                    self.happy = true;
                }
                if body
                    .windows(3)
                    .any(|w| w[0] == 19 && w[1] == 1 && w[2] != 0)
                {
                    self.seed_tick = true;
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
            self.cmd(&format!("execute {condition} run say {marker}"))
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
    let c = Client::connect(&a[1], "boater", ids, 777, "26.3")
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
        digging: false,
        seed_tick: false,
        happy: false,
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
            "fill {} 99 {} {} 99 {} minecraft:dirt",
            X - 16,
            Z - 16,
            X + 16,
            Z + 16
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 16,
            Z - 16,
            X + 16,
            Y + 6,
            Z + 16
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:sniffer {}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    let mut waited = 0;
    let dropped = loop {
        if p.check(
            "if entity @e[type=minecraft:item,x=3200,y=100,z=8,distance=..12]",
            "SEED_DROPPED",
        )
        .await
        {
            break true;
        }
        waited += 750;
        if waited >= 30_000 {
            break false;
        }
        p.pump(500).await;
    };
    assert!(dropped, "сниффер не выкопал семя за 30 с");
    assert!(p.digging, "DATA_STATE=DIGGING (18/35) не синхронизирован");
    assert!(p.seed_tick, "DATA_DROP_SEED_AT_TICK не синхронизирован");
    println!("sniffer digging + seed drop ok");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while !p.happy && tokio::time::Instant::now() < deadline {
        p.pump(250).await;
    }
    assert!(
        p.happy,
        "DATA_STATE=FEELING_HAPPY (18/35/1) не появился после раскопки"
    );
    println!("sniffer feeling happy ok");
    println!("sniffer_probe: ok");
}
