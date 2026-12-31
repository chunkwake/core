//! Странствующий торговец: NBT, сделки, окно торговли и исчезновение.
//!
//! `wandering_trader_probe <addr> <packets.json>`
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
    sb_interact: i32,
    cb_meta: i32,
    cb_chat: i32,
    cb_open: i32,
    cb_offers: i32,
    trader_type: i32,
    trader: Option<i32>,
    chat: String,
    unhappy: bool,
    opened: bool,
    offers_screen: bool,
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

fn last_number(text: &str) -> Option<f64> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|s| !s.is_empty() && *s != "-")
        .filter_map(|s| s.parse().ok())
        .next_back()
}

/// `AbstractVillager.DATA_UNHAPPY_COUNTER` (17, INT).
fn unhappy(body: &[u8]) -> bool {
    let mut found = false;
    for i in 0..body.len().saturating_sub(2) {
        if body[i] == 17 && body[i + 1] == 1 && body[i + 2] == 0 {
            found = true;
        }
    }
    found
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
                if unhappy(&body) {
                    self.unhappy = true;
                }
            } else if id == self.cb_open {
                self.opened = true;
            } else if id == self.cb_offers {
                self.offers_screen = true;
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
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
                && kind == self.trader_type
            {
                self.trader = Some(entity_id);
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

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    async fn data(&mut self, query: &str) -> String {
        self.pump(100).await;
        self.chat.clear();
        let mut w = self.packet(self.sb_command);
        w.string(&format!("data get entity {query}"));
        self.c.send_raw(&w.buf).await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while self.chat.trim().is_empty() && tokio::time::Instant::now() < deadline {
            self.pump(100).await;
        }
        std::mem::take(&mut self.chat)
    }

    async fn value(&mut self, path: &str) -> f64 {
        let text = self
            .data(&format!(
                "@e[type=minecraft:wandering_trader,limit=1] {path}"
            ))
            .await;
        last_number(&text).unwrap_or_else(|| panic!("нет {path}: {text}"))
    }

    async fn exists(&mut self) -> bool {
        self.chat.clear();
        self.cmd(
            "execute if entity @e[type=minecraft:wandering_trader,limit=1] run tellraw @s \"TRADER_YES\"",
        )
        .await;
        self.chat.contains("TRADER_YES")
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
    let trader_type =
        reg["minecraft:entity_type"]["entries"]["minecraft:wandering_trader"]["protocol_id"]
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
    let cb_open = cb("open_screen");
    let cb_offers = cb("merchant_offers");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_interact: sb("interact"),
        cb_meta,
        cb_chat,
        cb_open,
        cb_offers,
        trader_type,
        trader: None,
        chat: String::new(),
        unhappy: false,
        opened: false,
        offers_screen: false,
    };
    p.c.capture_also = vec![cb_meta, cb_chat, cb_open, cb_offers];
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
            X + 28,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 28,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:wandering_trader {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,DespawnDelay:200,WanderTarget:[{}, {}, {}]}}",
            X + 3,
            X + 6,
            Y,
            Z + 2
        ),
    ] {
        p.cmd(&line).await;
    }
    for _ in 0..20 {
        if p.trader.is_some() {
            break;
        }
        p.pump(150).await;
    }
    let trader = p.trader.expect("торговец не заспавнился");

    assert!(p.unhappy, "DATA_UNHAPPY_COUNTER не синхронизирован");
    println!("wandering trader metadata ok");

    let delay = p.value("DespawnDelay").await;
    assert!(
        (150.0..=200.0).contains(&delay),
        "DespawnDelay не сохраняется: {delay}"
    );
    let wander = p
        .data("@e[type=minecraft:wandering_trader,limit=1] WanderTarget")
        .await;
    assert!(
        wander.contains("[I;3206,100,10]"),
        "WanderTarget не сохраняется: {wander}"
    );
    let offers = p
        .data("@e[type=minecraft:wandering_trader,limit=1] Offers")
        .await;
    assert!(
        offers.contains("Recipes") && offers.contains("minecraft:"),
        "Offers не сгенерированы: {offers}"
    );
    println!("wandering trader nbt offers ok");

    p.cmd(&format!("tp @s {}.5 {Y} {Z}.5 90 0", X + 2)).await;
    p.opened = false;
    p.offers_screen = false;
    p.interact(trader).await;
    assert!(p.opened && p.offers_screen, "окно торговли не открылось");
    println!("wandering trader merchant screen ok");

    // Исчезновение: второй торговец без persistence.
    p.cmd("kill @e[type=minecraft:wandering_trader]").await;
    p.cmd(&format!(
        "summon minecraft:wandering_trader {}.5 {Y} {Z}.5 {{DespawnDelay:20}}",
        X + 3
    ))
    .await;
    p.pump(2500).await;
    assert!(!p.exists().await, "торговец не исчез по DespawnDelay");
    println!("wandering trader despawn ok");
    println!("wandering_trader_probe: ok");
}
