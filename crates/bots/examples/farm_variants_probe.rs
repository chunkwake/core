//! Live check for farm animal variants and sound variants:
//! Cow/Pig/Chicken metadata (`COW_VARIANT`/`COW_SOUND_VARIANT`,
//! `PIG_VARIANT`/`PIG_SOUND_VARIANT`, `CHICKEN_VARIANT`/`CHICKEN_SOUND_VARIANT`)
//! and `/data get`/`/data merge` NBT (`variant`, `sound_variant`).
//!
//! `farm_variants_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

const X: i32 = 3300;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_client_command: i32,
    cb_meta: i32,
    cb_chat: i32,
    chat: String,
    meta: HashMap<(i32, i32), i32>,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(n) = v.as_i64() {
        return n.to_string();
    }
    if let Some(n) = v.as_f64() {
        return n.to_string();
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

/// Decode the entity data entries we assert on. Registry-backed variant
/// serializers are VarInt IDs: 21..=26 (cat/cow/wolf) and 28..=31
/// (pig/chicken).
fn parse_meta(body: &[u8]) -> Option<Vec<(i32, i32, i32)>> {
    let mut r = Reader::new(body);
    let _entity_id = r.var_int().ok()?;
    let mut out = Vec::new();
    loop {
        let index = r.u8().ok()?;
        if index == 0xff {
            break;
        }
        let index = i32::from(index);
        let kind = r.var_int().ok()?;
        match kind {
            0 | 8 => {
                r.bytes(1).ok()?;
            }
            1 | 21 | 22 | 23 | 24 | 25 | 26 | 28 | 29 | 30 | 31 => {
                let value = r.var_int().ok()?;
                out.push((index, kind, value));
            }
            3 => {
                r.bytes(4).ok()?;
            }
            4 => {
                r.string(32767).ok()?;
            }
            _ => return None,
        }
    }
    Some(out)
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
                if let Some(fields) = parse_meta(&body) {
                    for (index, kind, value) in fields {
                        self.meta.insert((index, kind), value);
                    }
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
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(Event::Other | Event::Position(_) | Event::EntitySpawned { .. })) => {}
                Ok(Ok(_)) => {}
                Ok(Err(_)) => break,
                Err(_) => break,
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

    async fn query(&mut self, target: &str) -> String {
        self.pump(100).await;
        self.chat.clear();
        let mut w = self.packet(self.sb_command);
        w.string(&format!("data get entity {target}"));
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
        self.chat.clone()
    }

    fn meta_value(&self, index: i32, kind: i32) -> Option<i32> {
        self.meta.get(&(index, kind)).copied()
    }

    async fn clear_mobs(&mut self) {
        self.cmd("kill @e[type=!minecraft:player]").await;
        self.meta.clear();
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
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
        sb_client_command: sb("client_command"),
        cb_meta,
        cb_chat,
        chat: String::new(),
        meta: HashMap::new(),
    };
    p.c.capture_also = vec![cb_meta, cb_chat];
    let mut respawn = p.packet(p.sb_client_command);
    respawn.var_int(0);
    p.c.send_raw(&respawn.buf).await.unwrap();
    p.pump(400).await;

    for line in [
        "difficulty easy".to_string(),
        "gamemode creative".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "kill @e[type=!minecraft:player]".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 4,
            X + 16,
            Y - 1,
            Z + 4
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 4,
            X + 16,
            Y + 4,
            Z + 4
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
    ] {
        p.cmd(&line).await;
    }

    // Cow: variant cold (0), sound_variant moody (1).
    p.meta.clear();
    p.cmd(&format!(
        "summon minecraft:cow {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b,variant:\"minecraft:cold\",sound_variant:\"minecraft:moody\"}}",
        X + 2,
        Z
    ))
    .await;
    p.pump(700).await;
    assert_eq!(
        p.meta_value(18, 23),
        Some(0),
        "COW_VARIANT (18/23) metadata: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(19, 24),
        Some(1),
        "COW_SOUND_VARIANT (19/24) metadata: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:cow,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:cold\""),
        "cow variant NBT: {nbt}"
    );
    assert!(
        nbt.contains("sound_variant:\"minecraft:moody\""),
        "cow sound_variant NBT: {nbt}"
    );
    println!("cow variant/sound metadata ok");

    p.meta.clear();
    p.cmd(
        "data merge entity @e[type=minecraft:cow,limit=1] {variant:\"minecraft:warm\",sound_variant:\"minecraft:classic\"}",
    )
    .await;
    p.pump(600).await;
    assert_eq!(
        p.meta_value(18, 23),
        Some(2),
        "cow merge variant: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(19, 24),
        Some(0),
        "cow merge sound_variant: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:cow,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:warm\"")
            && nbt.contains("sound_variant:\"minecraft:classic\""),
        "cow merge NBT: {nbt}"
    );
    println!("cow variant/sound merge ok");

    // Pig: variant warm (2), sound_variant mini (2); metadata 19/20.
    p.clear_mobs().await;
    p.cmd(&format!(
        "summon minecraft:pig {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b,variant:\"minecraft:warm\",sound_variant:\"minecraft:mini\"}}",
        X + 2,
        Z
    ))
    .await;
    p.pump(700).await;
    assert_eq!(
        p.meta_value(19, 28),
        Some(2),
        "PIG_VARIANT (19/28) metadata: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(20, 29),
        Some(2),
        "PIG_SOUND_VARIANT (20/29) metadata: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:pig,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:warm\""),
        "pig variant NBT: {nbt}"
    );
    assert!(
        nbt.contains("sound_variant:\"minecraft:mini\""),
        "pig sound_variant NBT: {nbt}"
    );
    println!("pig variant/sound metadata ok");

    p.meta.clear();
    p.cmd(
        "data merge entity @e[type=minecraft:pig,limit=1] {variant:\"minecraft:cold\",sound_variant:\"minecraft:big\"}",
    )
    .await;
    p.pump(600).await;
    assert_eq!(
        p.meta_value(19, 28),
        Some(0),
        "pig merge variant: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(20, 29),
        Some(0),
        "pig merge sound_variant: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:pig,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:cold\"")
            && nbt.contains("sound_variant:\"minecraft:big\""),
        "pig merge NBT: {nbt}"
    );
    println!("pig variant/sound merge ok");

    // Chicken: variant cold (0), sound_variant picky (1); metadata 18/19.
    p.clear_mobs().await;
    p.cmd(&format!(
        "summon minecraft:chicken {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b,variant:\"minecraft:cold\",sound_variant:\"minecraft:picky\"}}",
        X + 2,
        Z
    ))
    .await;
    p.pump(700).await;
    assert_eq!(
        p.meta_value(18, 30),
        Some(0),
        "CHICKEN_VARIANT (18/30) metadata: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(19, 31),
        Some(1),
        "CHICKEN_SOUND_VARIANT (19/31) metadata: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:chicken,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:cold\""),
        "chicken variant NBT: {nbt}"
    );
    assert!(
        nbt.contains("sound_variant:\"minecraft:picky\""),
        "chicken sound_variant NBT: {nbt}"
    );
    println!("chicken variant/sound metadata ok");

    p.meta.clear();
    p.cmd(
        "data merge entity @e[type=minecraft:chicken,limit=1] {variant:\"minecraft:warm\",sound_variant:\"minecraft:classic\"}",
    )
    .await;
    p.pump(600).await;
    assert_eq!(
        p.meta_value(18, 30),
        Some(2),
        "chicken merge variant: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(19, 31),
        Some(0),
        "chicken merge sound_variant: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:chicken,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:warm\"")
            && nbt.contains("sound_variant:\"minecraft:classic\""),
        "chicken merge NBT: {nbt}"
    );
    println!("chicken variant/sound merge ok");

    p.clear_mobs().await;
    println!("farm_variants_probe: ok");
}
