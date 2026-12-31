//! Сердце крикинга: `CreakingHeartBlockEntity.serverTick` — ночью сердце
//! становится `active` и поднимает защитника (в 16 блоках по XZ и 8 по Y),
//! днём `dormant`, без брёвен `#minecraft:pale_oak_logs` — `uprooted`.
//!
//! `creaking_heart_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 2600;
const Z: i32 = 8;
const Y: i32 = 100;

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
        self.pump(180).await;
    }

    /// `execute if … run say <marker>`; повторяет команду, пока маркер не
    /// придёт или не истечёт 3 секунды (состояние мира может измениться
    /// уже после первого запроса).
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
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat,
        chat: String::new(),
    };
    p.c.capture_also = vec![cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode creative".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        format!(
            "execute in minecraft:overworld run tp @s {X}.5 {Y} {}.5 180 20",
            Z + 8
        ),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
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
        "time set night".to_string(),
        // `hasRequiredLogs`: по оси `z` с обеих сторон брёвна с той же осью.
        format!("setblock {X} {Y} {} minecraft:pale_oak_log[axis=z]", Z - 1),
        format!("setblock {X} {Y} {} minecraft:pale_oak_log[axis=z]", Z + 1),
        format!(
            "setblock {X} {Y} {Z} minecraft:creaking_heart[axis=z,creaking_heart_state=dormant]"
        ),
    ] {
        p.cmd(&line).await;
    }

    assert!(
        p.check(
            &format!("if block {X} {Y} {Z} minecraft:creaking_heart"),
            "HEART_PLACED",
        )
        .await,
        "сердце не поставлено: {:?}",
        p.chat
    );
    assert!(
        p.check(
            &format!(
                "if block {X} {Y} {Z} minecraft:creaking_heart[axis=z,creaking_heart_state=awake]"
            ),
            "HEART_ACTIVE",
        )
        .await,
        "ночью сердце не стало awake: {:?}",
        p.chat
    );
    println!("creaking heart active at night");

    let mut spawned = false;
    for _ in 0..40 {
        if p.check(
            "if entity @e[type=minecraft:creaking,distance=..32]",
            "CREAKING_OK",
        )
        .await
        {
            spawned = true;
            break;
        }
        p.pump(300).await;
    }
    assert!(spawned, "защитник не появился из сердца за 12 с");
    println!("creaking spawned from heart");

    p.cmd("time set day").await;
    for _ in 0..10 {
        if p.check(
            &format!(
                "if block {X} {Y} {Z} minecraft:creaking_heart[axis=z,creaking_heart_state=dormant]"
            ),
            "HEART_DORMANT",
        )
        .await
        {
            break;
        }
        p.pump(300).await;
    }
    let dormant = p
        .check(
            &format!(
                "if block {X} {Y} {Z} minecraft:creaking_heart[axis=z,creaking_heart_state=dormant]"
            ),
            "HEART_DORMANT",
        )
        .await;
    assert!(dormant, "днём сердце не стало dormant: {:?}", p.chat);

    let mut gone = false;
    for _ in 0..40 {
        if p.check(
            "unless entity @e[type=minecraft:creaking,distance=..32]",
            "CREAKING_GONE",
        )
        .await
        {
            gone = true;
            break;
        }
        p.pump(300).await;
    }
    assert!(gone, "днём защитник не рассыпался: {:?}", p.chat);
    println!("creaking torn down at day");
    println!("creaking_heart_probe: ok");
}
