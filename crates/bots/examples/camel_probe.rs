//! Верблюд: `LAST_POSE_CHANGE_TICK` (20, VarLong), NBT `LastPoseTick`.
//!
//! `camel_probe <addr> <packets.json>`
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
    poses: Vec<i64>,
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

/// Достаёт значения `LAST_POSE_CHANGE_TICK` (индекс 20, сериализатор LONG).
fn pose_ticks(body: &[u8]) -> Vec<i64> {
    let mut out = Vec::new();
    for i in 0..body.len().saturating_sub(1) {
        if body[i] == 20 && body[i + 1] == 2 {
            let mut r = Reader::new(&body[i + 2..]);
            if let Ok(v) = r.var_long() {
                out.push(v);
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
                self.poses.extend(pose_ticks(&body));
            } else if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&flatten(&component));
                    self.chat.push('\n');
                }
            }
        }
    }

    fn pose(&mut self, want: i64) -> bool {
        self.drain();
        self.poses.contains(&want)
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
        poses: Vec::new(),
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
            "summon minecraft:camel {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,LastPoseTick:-100000L}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    assert!(
        p.pose(-100000),
        "LAST_POSE_CHANGE_TICK=-100000 не синхронизирован: {:?}",
        p.poses
    );
    println!("camel sitting pose metadata ok");

    p.poses.clear();
    p.cmd("data merge entity @e[type=minecraft:camel,limit=1] {LastPoseTick:0L}")
        .await;
    p.pump(800).await;
    assert!(
        p.pose(0),
        "LAST_POSE_CHANGE_TICK=0 не синхронизирован: {:?}",
        p.poses
    );
    println!("camel standing pose metadata ok");
    println!("camel_probe: ok");
}
