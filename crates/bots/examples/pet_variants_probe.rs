//! Кошка, волк и попугай: варианты, звуковые варианты, ошейники и
//! синхронизация метаданных (`CAT_VARIANT`/`CAT_SOUND_VARIANT`,
//! `WOLF_VARIANT`/`WOLF_SOUND_VARIANT`, `COLLAR_COLOR`, `Parrot.Variant`).
//!
//! `pet_variants_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

const X: i32 = 3300;
const Y: i32 = 100;
const Z: i32 = 8;
/// UUID игрока `boater`: a0ad1a0e-6879-328a-b398-747f79be8dc7.
const OWNER: [i32; 4] = [-1599268338, 1752773258, -1281854337, 2042531271];

struct Probe {
    c: Client,
    sb_command: i32,
    sb_client_command: i32,
    cb_meta: i32,
    cb_chat: i32,
    chat: String,
    /// Синхронизированные поля: (индекс, сериализатор) → VarInt-значение.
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

/// Разбор `set_entity_data` для полей, которые встречаются у питомцев:
/// BYTE(0), BOOLEAN(8), INT(1), FLOAT(3), STRING(4) и новых вариантов
/// (CAT_VARIANT/21, CAT_SOUND_VARIANT/22, WOLF_VARIANT/25,
/// WOLF_SOUND_VARIANT/26).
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
            1 | 21 | 22 | 25 | 26 => {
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

    async fn clear_pets(&mut self) {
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
    // Возрождение после возможной смерти на входе и creative до уборки
    // старых сущностей из прошлых проб.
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

    // Cat: вариант Jellie (4), звук royal (1), ошейник 5.
    p.meta.clear();
    p.cmd(&format!(
        "summon minecraft:cat {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}],variant:\"minecraft:jellie\",sound_variant:\"minecraft:royal\",CollarColor:5b}}",
        X + 2,
        Z,
        OWNER[0],
        OWNER[1],
        OWNER[2],
        OWNER[3]
    ))
    .await;
    p.pump(700).await;
    assert_eq!(
        p.meta_value(20, 21),
        Some(4),
        "CAT_VARIANT (20/21) не синхронизирован: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(23, 1),
        Some(5),
        "CollarColor (23/1) не синхронизирован: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(24, 22),
        Some(1),
        "CAT_SOUND_VARIANT (24/22) не синхронизирован: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:cat,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:jellie\""),
        "нет variant кошки: {nbt}"
    );
    assert!(
        nbt.contains("sound_variant:\"minecraft:royal\""),
        "нет sound_variant кошки: {nbt}"
    );
    assert!(
        nbt.contains("CollarColor:5b"),
        "нет CollarColor кошки: {nbt}"
    );
    println!("cat variant/sound metadata ok");

    p.meta.clear();
    p.cmd(
        "data merge entity @e[type=minecraft:cat,limit=1] {variant:\"minecraft:all_black\",sound_variant:\"minecraft:classic\",CollarColor:14b}",
    )
    .await;
    p.pump(600).await;
    assert_eq!(
        p.meta_value(20, 21),
        Some(0),
        "merge variant кошки: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(23, 1),
        Some(14),
        "merge collar кошки: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(24, 22),
        Some(0),
        "merge sound_variant кошки: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:cat,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:all_black\"")
            && nbt.contains("sound_variant:\"minecraft:classic\"")
            && nbt.contains("CollarColor:14b"),
        "merge кошки не сохранился: {nbt}"
    );
    println!("cat variant/sound merge ok");

    // Wolf: вариант Striped (7), звук puglin (5), ошейник 3.
    p.clear_pets().await;
    p.cmd(&format!(
        "summon minecraft:wolf {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}],variant:\"minecraft:striped\",sound_variant:\"minecraft:puglin\",CollarColor:3b}}",
        X + 2,
        Z,
        OWNER[0],
        OWNER[1],
        OWNER[2],
        OWNER[3]
    ))
    .await;
    p.pump(700).await;
    assert_eq!(
        p.meta_value(21, 1),
        Some(3),
        "WOLF CollarColor (21/1) не синхронизирован: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(23, 25),
        Some(7),
        "WOLF_VARIANT (23/25) не синхронизирован: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(24, 26),
        Some(5),
        "WOLF_SOUND_VARIANT (24/26) не синхронизирован: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:wolf,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:striped\""),
        "нет variant волка: {nbt}"
    );
    assert!(
        nbt.contains("sound_variant:\"minecraft:puglin\""),
        "нет sound_variant волка: {nbt}"
    );
    assert!(
        nbt.contains("CollarColor:3b"),
        "нет CollarColor волка: {nbt}"
    );
    println!("wolf variant/sound metadata ok");

    p.meta.clear();
    p.cmd(
        "data merge entity @e[type=minecraft:wolf,limit=1] {variant:\"minecraft:black\",sound_variant:\"minecraft:classic\",CollarColor:15b}",
    )
    .await;
    p.pump(600).await;
    assert_eq!(
        p.meta_value(21, 1),
        Some(15),
        "merge collar волка: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(23, 25),
        Some(1),
        "merge variant волка: {:?}",
        p.meta
    );
    assert_eq!(
        p.meta_value(24, 26),
        Some(2),
        "merge sound_variant волка: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:wolf,limit=1]").await;
    assert!(
        nbt.contains("variant:\"minecraft:black\"")
            && nbt.contains("sound_variant:\"minecraft:classic\"")
            && nbt.contains("CollarColor:15b"),
        "merge волка не сохранился: {nbt}"
    );
    println!("wolf variant/sound merge ok");

    // Parrot: Variant (20/1, INT), NBT Variant.
    p.clear_pets().await;
    p.cmd(&format!(
        "summon minecraft:parrot {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}],Variant:3}}",
        X + 2,
        Z,
        OWNER[0],
        OWNER[1],
        OWNER[2],
        OWNER[3]
    ))
    .await;
    p.pump(700).await;
    assert_eq!(
        p.meta_value(20, 1),
        Some(3),
        "Parrot.Variant (20/1) не синхронизирован: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:parrot,limit=1]").await;
    assert!(nbt.contains("Variant:3"), "нет Variant попугая: {nbt}");
    println!("parrot variant metadata ok");

    p.meta.clear();
    p.cmd("data merge entity @e[type=minecraft:parrot,limit=1] {Variant:1}")
        .await;
    p.pump(600).await;
    assert_eq!(
        p.meta_value(20, 1),
        Some(1),
        "merge Variant попугая: {:?}",
        p.meta
    );
    let nbt = p.query("@e[type=minecraft:parrot,limit=1]").await;
    assert!(nbt.contains("Variant:1"), "merge Variant попугая: {nbt}");
    println!("parrot variant merge ok");

    p.clear_pets().await;
    println!("pet_variants_probe: ok");
}
