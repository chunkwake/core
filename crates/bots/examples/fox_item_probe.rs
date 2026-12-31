//! Лиса: `FoxSearchForItemsGoal` и `Fox.pickUpItem` — берёт предмет в пасть
//! и меняет несъедобный предмет на еду.
//!
//! `fox_item_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, inventory, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    cb_equipment: i32,
    chat: String,
    mainhand: Option<i32>,
    fox_type: i32,
    fox: Option<i32>,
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
            } else if id == self.cb_equipment {
                let mut r = Reader::new(&body);
                let ent = r.var_int().unwrap_or(-1);
                while let Ok(b) = r.u8() {
                    let slot = b & 0x7f;
                    let stack = inventory::read_stack(&mut r).ok().flatten();
                    if slot == 0 && self.fox == Some(ent) {
                        self.mainhand = stack.map(|s| s.item);
                    }
                    if b & 0x80 == 0 {
                        break;
                    }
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

    async fn wait_mainhand(&mut self, item: i32, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if self.mainhand == Some(item) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(300).await;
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
    let item_id = |name: &str| {
        reg["minecraft:item"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let stick = item_id("minecraft:stick");
    let berries = item_id("minecraft:sweet_berries");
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
        cb_equipment: cb("set_equipment"),
        chat: String::new(),
        mainhand: None,
        fox_type,
        fox: None,
    };
    p.c.capture_also = vec![p.cb_chat, p.cb_equipment];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 2 true".to_string(),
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
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 40, Z),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "kill @e[type=minecraft:fox]".to_string(),
        "kill @e[type=minecraft:item]".to_string(),
    ] {
        p.cmd(&line).await;
    }
    assert!(p.wait_absent("fox", "no_fox", 3).await);
    assert!(p.wait_absent("item", "no_item", 3).await);
    p.fox = None;
    p.mainhand = None;
    p.cmd(&format!(
        "summon minecraft:fox {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
        X, Z
    ))
    .await;
    for _ in 0..20 {
        if p.fox.is_some() {
            break;
        }
        p.pump(150).await;
    }
    p.fox.expect("лиса не заспавнилась");

    p.cmd(&format!(
        "summon minecraft:item {}.5 {Y} {}.5 {{Item:{{id:\"minecraft:stick\",count:1}}}}",
        X + 1,
        Z
    ))
    .await;
    assert!(
        p.wait_mainhand(stick, 10).await,
        "лиса не взяла палку в пасть"
    );
    println!("fox picked up stick ok");

    p.cmd(&format!(
        "summon minecraft:item {}.5 {Y} {}.5 {{Item:{{id:\"minecraft:sweet_berries\",count:1}}}}",
        X + 1,
        Z
    ))
    .await;
    assert!(
        p.wait_mainhand(berries, 10).await,
        "лиса не поменяла палку на ягоды"
    );
    println!("fox swapped stick for berries ok");

    assert!(
        p.say(
            &format!(
                "execute if entity @e[type=minecraft:item,x={},y={},z={},dx=6,dy=4,dz=6]",
                X - 2,
                Y,
                Z - 2
            ),
            "stick_item"
        )
        .await,
        "палка не выпала из пасти"
    );
    println!("fox spat stick ok");

    p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
    println!("fox_item_probe: ok");
}
