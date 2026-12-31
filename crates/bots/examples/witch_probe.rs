//! `Witch`: бросок splash-зелья Slowness на цель в 9 блоках и метаданные
//! `DATA_USING_ITEM` (индекс 17, BOOLEAN) при питье лечебного зелья.
//!
//! `witch_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use serde_json::Value;
use std::time::{Duration, Instant};

const X: i32 = 2800;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    cb_effect: i32,
    witch_type: i32,
    slowness_id: i32,
    witch: Option<i32>,
    effects: Vec<i32>,
    drinking: bool,
}

fn skip_meta_value(body: &[u8], i: &mut usize, serializer: i32) -> bool {
    match serializer {
        0 | 8 => {
            *i += 1;
            *i <= body.len()
        }
        1 | 2 | 12 | 19 | 20 | 36 | 37 | 38 => {
            let mut tmp = *i;
            let Some(_) = var_int(body, &mut tmp) else {
                return false;
            };
            *i = tmp;
            true
        }
        3 => {
            *i += 4;
            *i <= body.len()
        }
        6 => {
            *i += 8;
            *i <= body.len()
        }
        _ => false,
    }
}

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

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_meta {
                let mut i = 0;
                let Some(ent) = var_int(&body, &mut i) else {
                    continue;
                };
                let mut ok = true;
                loop {
                    let Some(&index) = body.get(i) else {
                        ok = false;
                        break;
                    };
                    i += 1;
                    if index == 0xff {
                        break;
                    }
                    let index = i32::from(index);
                    let Some(serializer) = var_int(&body, &mut i) else {
                        ok = false;
                        break;
                    };
                    if serializer == 8 {
                        let Some(&b) = body.get(i) else {
                            ok = false;
                            break;
                        };
                        i += 1;
                        if self.witch == Some(ent) && index == 17 && b != 0 {
                            self.drinking = true;
                        }
                    } else if !skip_meta_value(&body, &mut i, serializer) {
                        ok = false;
                        break;
                    }
                }
                let _ = ok;
            } else if id == self.cb_effect {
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
                && kind == self.witch_type
            {
                self.witch = Some(entity_id);
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let witch_type = reg["minecraft:entity_type"]["entries"]["minecraft:witch"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let slowness_id = reg["minecraft:mob_effect"]["entries"]["minecraft:slowness"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_meta = cb("set_entity_data");
    let cb_effect = cb("update_mob_effect");
    c.capture_also = vec![cb_meta, cb_effect];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        cb_effect,
        witch_type,
        slowness_id,
        witch: None,
        effects: Vec::new(),
        drinking: false,
    };
    p.pump(1500).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 6,
            X + 16,
            Y - 1,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 6,
            X + 16,
            Y + 5,
            Z + 6
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 11, Z),
        "time set noon".to_string(),
        "weather clear".to_string(),
        format!("summon minecraft:witch {X}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}"),
    ] {
        p.cmd(&line).await;
    }

    let start = Instant::now();
    while p.witch.is_none() && start.elapsed() < Duration::from_secs(5) {
        p.pump(150).await;
    }
    assert!(p.witch.is_some(), "ведьма не заспавнилась");

    // Ведьма останавливается в 10 блоках и нет Slowness: первое зелье — Slowness.
    let start = Instant::now();
    while !p.effects.contains(&p.slowness_id) && start.elapsed() < Duration::from_secs(15) {
        p.pump(250).await;
    }
    assert!(
        p.effects.contains(&p.slowness_id),
        "Witch не бросила Slowness: {:?}",
        p.effects
    );
    println!("witch slowness throw ok");

    // Раним ведьму: с шансом 5% за тик она пьёт Healing, показывая
    // `DATA_USING_ITEM` (17, BOOLEAN = 1).
    p.cmd("damage @e[type=minecraft:witch,limit=1] 10 minecraft:generic")
        .await;
    let start = Instant::now();
    while !p.drinking && start.elapsed() < Duration::from_secs(15) {
        p.pump(200).await;
    }
    assert!(p.drinking, "Witch не показала DATA_USING_ITEM (17)");
    println!("witch drinking metadata ok");
    println!("witch_probe: ok");
}
