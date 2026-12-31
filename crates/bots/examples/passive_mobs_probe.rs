//! Мирные/нейтральные виды: грибная корова (миска → суп, ножницы → корова)
//! и белый медведь (`DATA_STANDING_ID` 18 при защите детёныша).
//!
//! `passive_mobs_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 2800;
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
    mob: Option<i32>,
    expect_type: i32,
    chat: String,
    bear_standing: bool,
    bear_stand_false_phase: bool,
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
            if id == self.cb_add_entity {
                if self.mob.is_none() {
                    let mut r = Reader::new(&body);
                    let Ok(entity) = r.var_int() else { continue };
                    if r.bytes(16).is_err() {
                        continue;
                    }
                    if r.var_int().ok() == Some(self.expect_type) {
                        self.mob = Some(entity);
                    }
                }
            } else if id == self.cb_meta {
                // Одна поза/флаг: entity id, индекс, сериализатор, значение.
                if body.windows(3).any(|w| w == [18, 8, 1]) {
                    self.bear_standing = true;
                }
                if self.bear_stand_false_phase && body.windows(3).any(|w| w == [18, 8, 0]) {
                    self.bear_stand_false_phase = false;
                    self.bear_standing = false;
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
        self.pump(500).await;
    }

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
    let registries: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let mooshroom_type =
        registries["minecraft:entity_type"]["entries"]["minecraft:mooshroom"]["protocol_id"]
            .as_i64()
            .unwrap() as i32;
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
        mob: None,
        expect_type: mooshroom_type,
        chat: String::new(),
        bear_standing: false,
        bear_stand_false_phase: false,
    };
    p.c.capture_also = vec![cb_add_entity, cb_meta, cb_chat];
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
            X - 20,
            Z - 20,
            X + 20,
            Z + 20
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 20,
            Z - 20,
            X + 20,
            Y + 6,
            Z + 20
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
    ] {
        p.cmd(&line).await;
    }
    p.pump(1000).await;

    // --- Грибная корова: миска → суп.
    p.mob = None;
    p.cmd(&format!(
        "summon minecraft:mooshroom {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b}}",
        X + 2
    ))
    .await;
    p.pump(1200).await;
    let cow = p.mob.expect("add_entity грибной коровы");
    p.cmd("give @s minecraft:bowl 1").await;
    p.select(0).await;
    assert!(
        p.check("if items entity @s hotbar.0 minecraft:bowl", "BOWL_OK")
            .await,
        "миска не в руке: {:?}",
        p.chat
    );
    p.interact(cow).await;
    assert!(
        p.check(
            "if items entity @s hotbar.0 minecraft:mushroom_stew",
            "STEW_OK"
        )
        .await,
        "миска не превратилась в суп: {:?}",
        p.chat
    );
    println!("mooshroom bowl -> mushroom_stew ok");

    // --- Ножницы: 5 грибов и превращение в корову.
    p.cmd("clear @s").await;
    p.cmd("give @s minecraft:shears 1").await;
    p.select(0).await;
    p.interact(cow).await;
    assert!(
        p.check(
            "unless entity @e[type=minecraft:mooshroom,distance=..8]",
            "NO_MOOSHROOM"
        )
        .await,
        "грибная корова не исчезла: {:?}",
        p.chat
    );
    assert!(
        p.check("if entity @e[type=minecraft:cow,distance=..8]", "COW_OK")
            .await,
        "не появилась корова: {:?}",
        p.chat
    );
    assert!(
        p.check("if entity @e[type=minecraft:item,distance=..8]", "DROPS_OK")
            .await,
        "не выпали грибы: {:?}",
        p.chat
    );
    println!("mooshroom shear -> cow + mushrooms ok");

    // --- Белый медведь: встаёт, пока рядом детёныш.
    p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
    p.bear_standing = false;
    p.bear_stand_false_phase = false;
    p.cmd(&format!(
        "summon minecraft:polar_bear {}.5 {Y} {Z}.5 {{IsBaby:1b,PersistenceRequired:1b}}",
        X + 2
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:polar_bear {}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}",
        X + 4
    ))
    .await;
    let mut waited = 0;
    while waited < 10_000 && !p.bear_standing {
        p.pump(200).await;
        waited += 200;
    }
    assert!(p.bear_standing, "медведь не встал на защиту детёныша");

    p.bear_stand_false_phase = true;
    p.cmd("kill @e[type=minecraft:polar_bear,limit=1,sort=nearest]")
        .await;
    let mut waited = 0;
    while waited < 10_000 && p.bear_stand_false_phase {
        p.pump(200).await;
        waited += 200;
    }
    assert!(
        !p.bear_stand_false_phase,
        "медведь не опустился после потери детёныша"
    );
    println!("polar bear guards cub and stands down ok");

    println!("passive_mobs_probe: ok");
}
