//! Лиса: дневной сон под укрытием (`FOX_SLEEPING`, флаг 32) и пробуждение.
//!
//! `fox_sleep_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    cb_chat: i32,
    fox_type: i32,
    fox: Option<i32>,
    flags: u8,
    chat: String,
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
        self.pump(300).await;
    }

    async fn state(&mut self) -> String {
        self.chat.clear();
        self.cmd("data get entity @e[type=minecraft:fox,limit=1] Sleeping")
            .await;
        std::mem::take(&mut self.chat)
    }

    async fn wait_sleep(&mut self, want: bool) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
        loop {
            if ((self.flags & 32) != 0) == want {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(250).await;
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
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
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        cb_chat,
        fox_type,
        fox: None,
        flags: 0,
        chat: String::new(),
    };
    p.c.capture_also = vec![cb_meta, cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 2 true".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 12,
            Z - 12,
            X + 28,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 28,
            Y + 5,
            Z + 12
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone hollow",
            X - 2,
            Y - 1,
            Z - 2,
            X + 8,
            Y + 2,
            Z + 2
        ),
        // `Fox.hasShelter`: темнота годится только над травой.
        format!(
            "fill {} {} {} {} {} {} minecraft:grass_block",
            X - 1,
            Y - 1,
            Z - 1,
            X + 7,
            Y - 1,
            Z + 1
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:fox {}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    for _ in 0..20 {
        if p.fox.is_some() {
            break;
        }
        p.pump(150).await;
    }
    p.fox.expect("лиса не заспавнилась");
    // Игрок должен быть дальше 12 блоков: иначе лиса «настороже».
    p.cmd(&format!("tp @s {}.5 {Y} {Z}.5 90 0", X + 20)).await;
    assert!(p.wait_sleep(true).await, "лиса не уснула днём под укрытием");
    println!("fox sleep ok");
    p.cmd("time set midnight").await;
    if !p.wait_sleep(false).await {
        let state = p.state().await;
        panic!(
            "лиса не проснулась ночью; flags={}, Sleeping={state}",
            p.flags
        );
    }
    println!("fox wake ok");
    println!("fox_sleep_probe: ok");
}
