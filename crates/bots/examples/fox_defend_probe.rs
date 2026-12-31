//! Лиса: `Fox.DefendTrustedTargetGoal` — защищает доверенного игрока,
//! атакуя моба, который его ударил.
//!
//! `fox_defend_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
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
    cb_meta: i32,
    chat: String,
    fox_type: i32,
    fox: Option<i32>,
    flags: u8,
}

fn fox_flags(body: &[u8]) -> Option<u8> {
    let mut out = None;
    for i in 0..body.len().saturating_sub(1) {
        if body[i] == 19 && body[i + 1] == 0 && i + 2 < body.len() {
            out = Some(body[i + 2]);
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
            if id == self.cb_meta
                && let Some(f) = fox_flags(&body)
            {
                self.flags = f;
            } else if id == self.cb_chat {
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
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
                && kind == self.fox_type
            {
                self.fox = Some(entity_id);
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }

    async fn wait_flag(&mut self, bit: u8, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if self.flags & bit != 0 {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(250).await;
        }
    }

    async fn say(&mut self, line: &str, marker: &str) -> bool {
        self.chat.clear();
        self.cmd(&format!("{line} run tellraw @s \"{marker}\""))
            .await;
        self.chat.contains(marker)
    }

    async fn wait_absent(&mut self, kind: &str, marker: &str, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if self
                .say(
                    &format!("execute unless entity @e[type=minecraft:{kind}]"),
                    marker,
                )
                .await
            {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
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
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let fox_type = reg["minecraft:entity_type"]["entries"]["minecraft:fox"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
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
        cb_meta: cb("set_entity_data"),
        chat: String::new(),
        fox_type,
        fox: None,
        flags: 0,
    };
    p.c.capture_also = vec![p.cb_meta, p.cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty hard".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 3 true".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 16,
            Z - 16,
            X + 40,
            Z + 16
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 16,
            Z - 16,
            X + 40,
            Y + 5,
            Z + 16
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 2, Z),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "kill @e[type=minecraft:fox]".to_string(),
        "kill @e[type=minecraft:item]".to_string(),
    ] {
        p.cmd(&line).await;
    }
    assert!(p.wait_absent("fox", "no_fox", 3).await);
    p.fox = None;
    // boater: a0ad1a0e-6879-328a-b398-747f79be8dc7.
    p.cmd(&format!(
        "summon minecraft:fox {}.5 {Y} {}.5 {{PersistenceRequired:1b,Trusted:[[I;-1599268338,1752773258,-1281854337,2042531271]]}}",
        X - 1,
        Z
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:zombie {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
        X + 4,
        Z
    ))
    .await;
    for _ in 0..20 {
        if p.fox.is_some() {
            break;
        }
        p.pump(150).await;
    }
    p.fox.expect("лиса не заспавнилась");

    // `FOX_DEFENDING` — бит 128 в `DATA_FLAGS_ID` (19).
    assert!(
        p.wait_flag(128, 20).await,
        "лиса не встала на защиту доверенного игрока (flags={})",
        p.flags
    );
    println!("fox defending trusted player ok");
    p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
    println!("fox_defend_probe: ok");
}
