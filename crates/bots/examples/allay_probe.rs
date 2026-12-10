//! Аллей: `DATA_CAN_DUPLICATE` (17), NBT `DuplicationCooldown`, передача
//! и возврат предмета из рук.
//!
//! `allay_probe <addr> <packets.json>`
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
    sb_interact: i32,
    sb_select: i32,
    cb_add_entity: i32,
    cb_meta: i32,
    cb_chat: i32,
    allay_type: i32,
    allay: Option<i32>,
    chat: String,
    cannot_duplicate: bool,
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
            if id == self.cb_add_entity {
                let mut r = Reader::new(&body);
                let Ok(entity) = r.var_int() else { continue };
                if r.bytes(16).is_err() {
                    continue;
                }
                let Ok(ty) = r.var_int() else { continue };
                if ty == self.allay_type {
                    self.allay = Some(entity);
                }
            } else if id == self.cb_meta {
                if body.windows(3).any(|w| w == [17, 8, 0]) {
                    self.cannot_duplicate = true;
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

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(600).await;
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
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let allay_type = reg["minecraft:entity_type"]["entries"]["minecraft:allay"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let c = Client::connect(&a[1], "boater", ids, 777, "26.3")
        .await
        .unwrap();
    let cb_add_entity = cb("add_entity");
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_interact: sb("interact"),
        sb_select: sb("set_carried_item"),
        cb_add_entity,
        cb_meta,
        cb_chat,
        allay_type,
        allay: None,
        chat: String::new(),
        cannot_duplicate: false,
    };
    p.c.capture_also = vec![cb_add_entity, cb_meta, cb_chat];
    p.pump(2000).await;
    p.c.confirm_loaded().await.unwrap();
    p.pump(200).await;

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
            "summon minecraft:allay {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,DuplicationCooldown:6000}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    assert!(
        p.cannot_duplicate,
        "DATA_CAN_DUPLICATE=false (17) не синхронизирован; chat: {}",
        p.chat
    );
    println!("allay duplication cooldown metadata ok");

    let Some(allay) = p.allay else {
        panic!("аллей не появился в add_entity");
    };
    p.cmd("item replace entity @s hotbar.0 with minecraft:stone")
        .await;
    assert!(
        p.check("if items entity @s hotbar.0 minecraft:stone", "STONE_OK")
            .await,
        "камень не попал в руку"
    );
    p.select(0).await;
    p.interact(allay).await;
    assert!(
        !p.check("if items entity @s hotbar.0 minecraft:stone", "STILL_STONE")
            .await,
        "аллей не забрал камень"
    );
    println!("allay takes item ok");

    p.interact(allay).await;
    assert!(
        p.check(
            "if items entity @s hotbar.0 minecraft:stone",
            "STONE_RETURNED"
        )
        .await,
        "аллей не вернул камень"
    );
    println!("allay returns item ok");

    // `Allay.pickUpItem`/`Mob.aiStep`: аллей подбирает стопку того же вида
    // и складывает её в единственный слот (1 + 5 = 6).
    p.cmd("item replace entity @s hotbar.0 with minecraft:stone")
        .await;
    p.select(0).await;
    p.interact(allay).await;
    p.cmd(&format!(
        "summon minecraft:item {}.5 {Y} {Z}.5 {{Item:{{id:\"minecraft:stone\",count:5}}}}",
        X + 3
    ))
    .await;
    assert!(
        p.check(
            "unless entity @e[type=minecraft:item,distance=..8]",
            "ITEM_GONE"
        )
        .await,
        "аллей не подобрал камень с земли"
    );
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:allay,limit=1] equipment.mainhand.count")
        .await;
    assert!(
        p.chat.contains('6'),
        "аллей не сложил камень в стопку: {}",
        p.chat
    );
    println!("allay picks up matching items ok");
    println!("allay_probe: ok");
}
