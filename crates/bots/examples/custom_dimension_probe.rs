//! Измерения из датапака: `data/probe/dimension/test.json` (шум) и
//! `flat.json` (слои). Команда `execute in` должна найти оба ключа, поставить
//! блок в своём `DimState` и прочитать его обратно.
//!
//! `custom_dimension_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    chat: String,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(n) = v.as_i64() {
        return n.to_string();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            let s = flatten(arg);
            if !out.is_empty() && !s.is_empty() {
                out.push(' ');
            }
            out.push_str(&s);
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
        self.pump(250).await;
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
    p.pump(2000).await;

    for line in [
        "difficulty peaceful",
        "gamemode creative",
        "effect clear @s",
        "execute in minecraft:overworld run tp @s 2404.5 100 12.5 180 20",
    ] {
        p.cmd(line).await;
    }
    p.pump(1000).await;

    p.chat.clear();
    p.cmd("execute in probe:test run setblock 0 64 0 minecraft:gold_block")
        .await;
    let noise_feedback = p.chat.clone();
    p.chat.clear();
    p.cmd("execute in probe:test if block 0 64 0 minecraft:gold_block run tellraw @s \"DIM_OK\"")
        .await;
    assert!(
        p.chat.contains("DIM_OK"),
        "шумовое измерение probe:test не приняло setblock: setblock={noise_feedback:?}, chat={:?}",
        p.chat
    );

    p.chat.clear();
    p.cmd("execute in probe:flat run setblock 0 60 0 minecraft:diamond_block")
        .await;
    let flat_feedback = p.chat.clone();
    p.chat.clear();
    p.cmd(
        "execute in probe:flat if block 0 60 0 minecraft:diamond_block run tellraw @s \"FLAT_OK\"",
    )
    .await;
    assert!(
        p.chat.contains("FLAT_OK"),
        "плоское измерение probe:flat не приняло setblock: setblock={flat_feedback:?}, chat={:?}",
        p.chat
    );

    p.cmd("execute in probe:test run setblock 0 64 0 minecraft:air")
        .await;
    p.cmd("execute in probe:flat run setblock 0 60 0 minecraft:air")
        .await;
    println!("custom dimension probe: ok");
}
