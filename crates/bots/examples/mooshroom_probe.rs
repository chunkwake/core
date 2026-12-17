//! Грибная корова: `MushroomCow.thunderHit` — молния переключает
//! красную и бурую корову (`DATA_TYPE` 17), бурая запоминает цветок и даёт
//! `suspicious_stew` с эффектом, который применяется при еде.
//!
//! `mooshroom_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

fn var_int(body: &[u8], i: &mut usize) -> Option<i32> {
    let mut value = 0u32;
    let mut shift = 0;
    loop {
        let byte = *body.get(*i)?;
        *i += 1;
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value as i32);
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
}

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_interact: i32,
    sb_use: i32,
    sb_action: i32,
    cb_chat: i32,
    cb_meta: i32,
    cb_slot: i32,
    cb_effect: i32,
    chat: String,
    cow_type: i32,
    cow: Option<i32>,
    variant: Option<i32>,
    seq: i32,
    /// id предметов из `container_set_slot`.
    slot_items: Vec<i32>,
    /// id эффектов из `update_mob_effect`.
    effects: Vec<i32>,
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
                let mut r = Reader::new(&body);
                let Ok(ent) = r.var_int() else { continue };
                if self.cow != Some(ent) {
                    continue;
                }
                let Ok(count) = r.var_int() else { continue };
                if count == 0 {
                    continue;
                }
                // Список полей начинается со счётчика (count), затем
                // индекс и сериализатор; `refresh_mob_meta` шлёт один
                // `DATA_TYPE` (индекс 17, `INT` = 1).
                let Ok(index) = r.var_int() else { continue };
                let Ok(serializer) = r.var_int() else {
                    continue;
                };
                if index == 17 && serializer == 1 {
                    self.variant = r.var_int().ok();
                }
            } else if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&component.to_string());
                    self.chat.push('\n');
                }
            } else if id == self.cb_slot {
                // `container_set_slot`: окно, state, слот (u16), затем стопка.
                let mut i = 0;
                if var_int(&body, &mut i).is_none() || var_int(&body, &mut i).is_none() {
                    continue;
                }
                i += 2;
                if var_int(&body, &mut i).unwrap_or(0) > 0
                    && let Some(item) = var_int(&body, &mut i)
                {
                    self.slot_items.push(item);
                }
            } else if id == self.cb_effect {
                // `update_mob_effect`: сущность, эффект, амплификатор, длительность.
                let mut i = 0;
                if var_int(&body, &mut i).is_some()
                    && let Some(effect) = var_int(&body, &mut i)
                {
                    self.effects.push(effect);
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
                && kind == self.cow_type
            {
                self.cow = Some(entity_id);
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

    async fn interact(&mut self, entity: i32) {
        // `interact`: сущность, рука, `LpVec3` (0 — ноль), шифт.
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    async fn start_use(&mut self) {
        self.seq += 1;
        let mut w = self.packet(self.sb_use);
        w.var_int(0).var_int(self.seq).f32(0.0).f32(0.0);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn release(&mut self) {
        self.seq += 1;
        let mut w = self.packet(self.sb_action);
        w.var_int(6).i64(0).u8(0).var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    async fn wait_variant(&mut self, want: i32, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if self.variant == Some(want) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(250).await;
        }
    }

    async fn wait_cow(&mut self) {
        for _ in 0..20 {
            if self.cow.is_some() {
                return;
            }
            self.pump(150).await;
        }
        panic!("корова не заспавнилась");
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
    let id_of = |kind: &str, name: &str| {
        reg[kind]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap_or_else(|| panic!("нет {name} в {kind}")) as i32
    };
    let cow_type = id_of("minecraft:entity_type", "minecraft:mooshroom");
    let stew_item = id_of("minecraft:item", "minecraft:suspicious_stew");
    let night_vision = id_of("minecraft:mob_effect", "minecraft:night_vision");
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let c = Client::connect(&a[1], "boater", ids, 777, "26.3")
        .await
        .unwrap();
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_interact: sb("interact"),
        sb_use: sb("use_item"),
        sb_action: sb("player_action"),
        cb_chat: cb("system_chat"),
        cb_meta: cb("set_entity_data"),
        cb_slot: cb("container_set_slot"),
        cb_effect: cb("update_mob_effect"),
        chat: String::new(),
        cow_type,
        cow: None,
        variant: None,
        seq: 0,
        slot_items: Vec::new(),
        effects: Vec::new(),
    };
    p.c.capture_also = vec![p.cb_meta, p.cb_chat, p.cb_slot, p.cb_effect];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "time set noon".to_string(),
        "weather clear".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 8,
            Z - 8,
            X + 8,
            Z + 8
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 8,
            Z - 8,
            X + 8,
            Y + 5,
            Z + 8
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 20, Z),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        format!(
            "summon minecraft:mooshroom {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
            X, Z
        ),
    ] {
        p.cmd(&line).await;
    }
    p.wait_cow().await;
    // Красный вариант — значение по умолчанию, ваниль не шлёт DATA_TYPE.
    assert_eq!(p.variant, None, "красная корова не должна слать DATA_TYPE");
    println!("mooshroom spawned red (default DATA_TYPE)");

    p.cmd(&format!("summon minecraft:lightning_bolt {X} {Y} {Z}"))
        .await;
    assert!(
        p.wait_variant(1, 10).await,
        "молния не сделала корову бурой"
    );
    println!("mooshroom turned brown ok");

    // Вернуть здоровье после первого удара молнии (5 урона).
    p.cmd("data merge entity @e[type=minecraft:mooshroom,limit=1] {Health:10.0f}")
        .await;
    p.cmd(&format!("summon minecraft:lightning_bolt {X} {Y} {Z}"))
        .await;
    assert!(
        p.wait_variant(0, 10).await,
        "вторая молния не вернула красный вариант"
    );
    println!("mooshroom turned red ok");

    // Бурая корова из NBT: заодно проверяем `Type`/`stew_effects`.
    p.cmd("kill @e[type=!minecraft:player,distance=..64]").await;
    p.cow = None;
    p.variant = None;
    p.cmd(&format!(
        "summon minecraft:mooshroom {}.5 {Y} {}.5 {{Type:\"brown\",PersistenceRequired:1b}}",
        X, Z
    ))
    .await;
    p.wait_cow().await;
    assert!(
        p.wait_variant(1, 5).await,
        "NBT Type:brown не дал DATA_TYPE=1"
    );
    println!("brown mooshroom from NBT ok");

    // Цветок: бурая корова запоминает эффект (`SuspiciousEffectHolder`).
    p.cmd(&format!("tp @s {}.5 {Y} {}.5 90 0", X + 2, Z)).await;
    p.cmd("item replace entity @s weapon.mainhand with minecraft:poppy")
        .await;
    let cow = p.cow.unwrap();
    p.interact(cow).await;
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:mooshroom,limit=1] stew_effects")
        .await;
    p.pump(300).await;
    assert!(
        p.chat.contains("night_vision"),
        "цветок не запомнился: {}",
        p.chat
    );
    println!("brown mooshroom remembers poppy ok");

    // Миска: эффект уходит в `suspicious_stew` и сбрасывается у коровы.
    p.cmd("item replace entity @s weapon.mainhand with minecraft:bowl")
        .await;
    p.slot_items.clear();
    p.interact(cow).await;
    assert!(
        p.slot_items.contains(&stew_item),
        "миска не дала suspicious_stew: {:?}",
        p.slot_items
    );
    p.chat.clear();
    p.cmd("data get entity @s Inventory").await;
    p.pump(300).await;
    assert!(
        p.chat.contains("suspicious_stew"),
        "в руке не suspicious_stew: {}",
        p.chat
    );
    println!("brown mooshroom milked suspicious stew ok");

    // Еда: эффект супа применяется (`SuspiciousStewItem.finishUsingItem`).
    p.effects.clear();
    p.start_use().await;
    p.pump(2000).await;
    p.release().await;
    assert!(
        p.effects.contains(&night_vision),
        "эффект супа не применился: {:?}",
        p.effects
    );
    println!("suspicious stew effect applied ok");

    p.cmd("kill @e[type=!minecraft:player,distance=..64]").await;
    println!("mooshroom_probe: ok");
}
