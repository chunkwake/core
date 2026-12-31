//! `SnowGolem.aiStep`: снежный след (4 позиции вокруг ног) в холодном
//! биоме и таяние в горячем (базовая температура > 1.0).
//!
//! `snow_golem_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

const X: i32 = 2700;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    chat: String,
}

fn flatten(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(serde_json::Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(serde_json::Value::as_array) {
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
            if id == self.cb_chat {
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
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_chat = cb("system_chat");
    c.capture_also = vec![cb_chat];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat,
        chat: String::new(),
    };
    p.pump(1500).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        format!("tp @s {}.5 {Y} {}.5 180 0", X + 4, Z + 4),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 8,
            Y - 1,
            Z - 8,
            X + 8,
            Y - 1,
            Z + 8
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 8,
            Z - 8,
            X + 8,
            Y + 4,
            Z + 8
        ),
        format!(
            "fillbiome {} 90 {} {} 110 {} minecraft:snowy_plains",
            X - 8,
            Z - 8,
            X + 8,
            Z + 8
        ),
        "weather clear".to_string(),
        "time set noon".to_string(),
        "gamerule mobGriefing true".to_string(),
    ] {
        p.cmd(&line).await;
    }

    // 1. В холодном биоме голем жив и оставляет снег под ногами.
    p.cmd(&format!(
        "summon minecraft:snow_golem {X}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b}}"
    ))
    .await;
    p.pump(700).await;
    p.chat.clear();
    p.cmd(&format!(
        "execute if block {X} {Y} {Z} minecraft:snow run tellraw @s \"TRAIL_OK\""
    ))
    .await;
    assert!(
        p.chat.contains("TRAIL_OK"),
        "снежный след не поставлен: {:?}",
        p.chat
    );
    println!("snow trail ok");

    p.chat.clear();
    p.cmd(
        "execute if entity @e[type=minecraft:snow_golem,distance=..8] run tellraw @s \"COLD_OK\"",
    )
    .await;
    assert!(
        p.chat.contains("COLD_OK"),
        "снежный голем замёрз/исчез в снежном биоме: {:?}",
        p.chat
    );
    println!("cold biome survives ok");
    p.cmd("kill @e[type=minecraft:snow_golem,distance=..16]")
        .await;

    // 2. В жарком биоме (desert, температура 2.0) тает за несколько тиков.
    p.cmd(&format!(
        "fillbiome {} 90 {} {} 110 {} minecraft:desert",
        X - 8,
        Z - 8,
        X + 8,
        Z + 8
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:snow_golem {X}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b}}"
    ))
    .await;
    p.pump(2500).await;
    p.chat.clear();
    p.cmd("execute unless entity @e[type=minecraft:snow_golem,distance=..8] run tellraw @s \"MELT_OK\"")
        .await;
    assert!(
        p.chat.contains("MELT_OK"),
        "снежный голем не растаял в пустыне: {:?}",
        p.chat
    );
    println!("desert melting ok");
    println!("snow_golem_probe: ok");
}
