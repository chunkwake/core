//! Черепаха: `HAS_EGG` (18), `LAYING_EGG` (19), NBT `has_egg`/`home_pos`
//! и кладка блока `turtle_egg`.
//!
//! `turtle_probe <addr> <packets.json>`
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
    has_egg: bool,
    laying: bool,
    no_egg: bool,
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
                if body.windows(3).any(|w| w == [18, 8, 1]) {
                    self.has_egg = true;
                }
                if body.windows(3).any(|w| w == [19, 8, 1]) {
                    self.laying = true;
                }
                if self.has_egg && body.windows(3).any(|w| w == [18, 8, 0]) {
                    self.no_egg = true;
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
        has_egg: false,
        laying: false,
        no_egg: false,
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
            "summon minecraft:turtle {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,has_egg:1b}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(3000).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !(p.has_egg && p.laying) && tokio::time::Instant::now() < deadline {
        p.pump(500).await;
    }
    assert!(p.has_egg, "HAS_EGG=true не синхронизирован");
    assert!(p.laying, "LAYING_EGG=true не синхронизирован");
    println!("turtle egg metadata ok");

    let mut waited = 0;
    let laid = loop {
        if p.check(
            &format!("if block {} {Y} {Z} minecraft:turtle_egg", X + 3),
            "EGG_LAID",
        )
        .await
        {
            break true;
        }
        waited += 750;
        if waited >= 15_000 {
            break false;
        }
        p.pump(500).await;
    };
    assert!(laid, "черепаха не отложила turtle_egg за 15 с");
    assert!(p.no_egg, "HAS_EGG=false после кладки не синхронизирован");
    println!("turtle lays egg ok");

    // Взросление: детёныш с `Age:-1` за тик становится взрослым и роняет scute.
    p.cmd("kill @e[type=minecraft:turtle]").await;
    p.cmd("kill @e[type=minecraft:item]").await;
    p.cmd(&format!(
        "summon minecraft:turtle {}.5 {Y} {Z}.5 {{Age:-1,has_egg:0b,PersistenceRequired:1b}}",
        X - 3
    ))
    .await;
    let mut waited = 0;
    let scute = loop {
        if p.check(
            "if entity @e[type=minecraft:item,distance=..8]",
            "SCUTE_DROPPED",
        )
        .await
        {
            break true;
        }
        waited += 500;
        if waited >= 15_000 {
            break false;
        }
        p.pump(400).await;
    };
    assert!(scute, "взрослевшая черепаха не оставила turtle_scute");
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:item,limit=1]")
        .await;
    p.pump(300).await;
    assert!(
        p.chat.contains("turtle_scute"),
        "дроп не turtle_scute: {}",
        p.chat.trim()
    );
    println!("turtle grow drops scute ok");

    // Инкубация: песок под яйцами, ускоренные случайные тики и hatch=2.
    p.cmd("kill @e[type=minecraft:turtle]").await;
    p.cmd("gamerule random_tick_speed 4096").await;
    p.cmd(&format!(
        "fill {} 99 {} {} 99 {} minecraft:sand",
        X + 2,
        Z - 1,
        X + 7,
        Z + 1
    ))
    .await;
    for dx in 0..4 {
        p.cmd(&format!(
            "setblock {} {Y} {Z} minecraft:turtle_egg[eggs=1,hatch=2]",
            X + 3 + dx
        ))
        .await;
    }
    let mut waited = 0;
    let hatched = loop {
        if p.check("if entity @e[type=minecraft:turtle]", "HATCHED")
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
    // Правило хранится в мире: вернуть ванильное значение.
    p.cmd("gamerule random_tick_speed 3").await;
    assert!(hatched, "яйца не вылупились за 30 с");
    println!("turtle egg hatches ok");
    println!("turtle_probe: ok");
}
