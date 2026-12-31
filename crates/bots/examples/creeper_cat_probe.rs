//! Крипер: `Creeper.registerGoals` — `AvoidEntityGoal<Cat>` и
//! `AvoidEntityGoal<Ocelot>` в 6 блоках (спринт 1.0, шаг 1.2).
//!
//! `creeper_cat_probe <addr> <packets.json>`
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
        }
    }
    out
}

fn parse_pos(text: &str) -> Option<[f64; 3]> {
    let start = text.find('[')?;
    let end = text[start..].find(']')?;
    let parts: Vec<f64> = text[start + 1..start + end]
        .split(',')
        .filter_map(|s| s.trim().trim_end_matches('d').parse().ok())
        .collect();
    (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]])
}

fn dist_xz(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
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
                    self.chat.push_str(&component.to_string());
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
                Ok(Err(_)) => break,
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

    async fn pos(&mut self, selector: &str) -> Option<[f64; 3]> {
        self.chat.clear();
        self.cmd(&format!("data get entity {selector} Pos")).await;
        for line in self.chat.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if let Some(pos) = parse_pos(&flatten(&v)) {
                return Some(pos);
            }
        }
        None
    }

    async fn wait_absent(&mut self, selector: &str, marker: &str, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            self.chat.clear();
            self.cmd(&format!(
                "execute unless entity {selector} run tellraw @s \"{marker}\""
            ))
            .await;
            if self.chat.contains(marker) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(300).await;
        }
    }

    async fn wait_pos(&mut self, pred: impl Fn([f64; 3]) -> bool, secs: u64) -> Option<[f64; 3]> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(pos) = self
                .pos("@e[type=minecraft:creeper,limit=1,sort=nearest,distance=..64]")
                .await
                && pred(pos)
            {
                return Some(pos);
            }
            if tokio::time::Instant::now() >= deadline {
                return None;
            }
            self.pump(300).await;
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
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat: cb("system_chat"),
        chat: String::new(),
    };
    p.c.capture_also = vec![p.cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        // Творческий игрок не попадает в цели крипера.
        "gamemode creative".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 24,
            Z - 24,
            X + 48,
            Z + 24
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 24,
            Z - 24,
            X + 48,
            Y + 5,
            Z + 24
        ),
        // Игрок дальше 35 блоков: крипер не берёт его целью.
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 40, Z),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
    ] {
        p.cmd(&line).await;
    }

    for (kind, label) in [("cat", "cat"), ("ocelot", "ocelot")] {
        p.cmd(&format!(
            "summon minecraft:{kind} {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
            X + 2,
            Z
        ))
        .await;
        p.cmd(&format!(
            "summon minecraft:creeper {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
            X, Z
        ))
        .await;
        let threat = [f64::from(X + 2) + 0.5, f64::from(Y), f64::from(Z) + 0.5];
        let pos = p
            .wait_pos(|q| dist_xz(q, threat) >= 6.0, 20)
            .await
            .unwrap_or_else(|| panic!("крипер не убежал от {label}"));
        // Держится на расстоянии, а не просто пробежал мимо.
        p.pump(1200).await;
        let held = p
            .pos("@e[type=minecraft:creeper,limit=1,sort=nearest,distance=..64]")
            .await
            .expect("крипер исчез");
        assert!(
            dist_xz(held, threat) >= 5.0,
            "крипер вернулся к {label}: {held:?}"
        );
        println!("creeper avoids {label}: {pos:?} -> {held:?}");
        p.cmd(&format!("kill @e[type=minecraft:{kind},distance=..64]"))
            .await;
        p.cmd("kill @e[type=minecraft:creeper,distance=..64]").await;
        p.pump(400).await;
        // Чистим и спавним заново в исходной точке.
        assert!(
            p.wait_absent(
                "@e[type=minecraft:creeper,distance=..64]",
                "no_creeper_tag",
                3
            )
            .await,
            "крипер не исчез перед {label}"
        );
        assert!(
            p.wait_absent(
                &format!("@e[type=minecraft:{kind},distance=..64]"),
                "no_threat_tag",
                3
            )
            .await,
            "{label} не исчез"
        );
    }

    p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
    println!("creeper_cat_probe: ok");
}
