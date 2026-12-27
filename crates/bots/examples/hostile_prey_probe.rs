//! Hostile targets: пиллагер стреляет из арбалета в жителя, паук и слизень
//! выбирают целью железного голема (NoAI) и наносят ему урон.
//!
//! `hostile_prey_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use serde_json::Value;
use std::time::{Duration, Instant};

const X: i32 = 4300;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    golem_kind: i32,
    arrow_kind: i32,
    golem_id: Option<i32>,
    golem_min_health: f32,
    arrows: u32,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn apply_meta(&mut self, body: &[u8]) {
        let Some(golem) = self.golem_id else {
            return;
        };
        let mut r = Reader::new(body);
        let Ok(entity) = r.var_int() else {
            return;
        };
        while let Ok(index) = r.u8() {
            if index == 0xff {
                break;
            }
            let Ok(kind) = r.var_int() else { break };
            match kind {
                0 | 8 => {
                    if r.u8().is_err() {
                        return;
                    }
                }
                1 | 19 | 21 | 22 | 23 | 24 | 25 | 26 | 28 | 29 | 30 | 31 | 33 => {
                    if r.var_int().is_err() {
                        return;
                    }
                }
                2 => {
                    if r.bytes(8).is_err() {
                        return;
                    }
                }
                3 => {
                    let Ok(v) = r.f32() else { return };
                    if entity == golem && index == 9 {
                        self.golem_min_health = self.golem_min_health.min(v);
                    }
                }
                4 => {
                    if r.string(32767).is_err() {
                        return;
                    }
                }
                6 => {
                    if r.bool().is_err() || r.string(32767).is_err() {
                        return;
                    }
                }
                7 => {
                    if r.var_int().is_err() || r.bytes(1).is_err() {
                        return;
                    }
                }
                11 | 16 | 20 | 35 | 36 | 37 | 38 => {
                    if r.var_int().is_err() {
                        return;
                    }
                }
                _ => return,
            }
        }
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_meta {
                self.apply_meta(&body);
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
            {
                if kind == self.golem_kind {
                    self.golem_id = Some(entity_id);
                    self.golem_min_health = 100.0;
                } else if kind == self.arrow_kind {
                    self.arrows += 1;
                }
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

    async fn clear(&mut self) {
        self.cmd("kill @e[type=!minecraft:player]").await;
        self.pump(150).await;
        self.golem_id = None;
        self.golem_min_health = 100.0;
        self.arrows = 0;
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
    let pid = |reg_name: &str, name: &str| {
        reg[reg_name]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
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
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        golem_kind: pid("minecraft:entity_type", "minecraft:iron_golem"),
        arrow_kind: pid("minecraft:entity_type", "minecraft:arrow"),
        golem_id: None,
        golem_min_health: 100.0,
        arrows: 0,
    };
    p.c.capture_also = vec![cb_meta];
    p.pump(1200).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode creative".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "gamerule doMobSpawning false".to_string(),
        "gamerule doDaylightCycle false".to_string(),
        "time set midnight".to_string(),
        format!("tp @s {}.5 {Y} {}.5 180 0", X + 8, Z),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 2,
            Y - 1,
            Z - 4,
            X + 12,
            Y - 1,
            Z + 4
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 2,
            Z - 4,
            X + 12,
            Y + 4,
            Z + 4
        ),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();
    p.clear().await;

    // 1. Пиллагер стреляет в жителя (игрок в творческом не цель).
    p.cmd(&format!(
        "summon minecraft:villager {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
        X + 2,
        Z
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:pillager {}.5 {Y} {}.5",
        X + 6,
        Z
    ))
    .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while p.arrows == 0 && Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(p.arrows > 0, "пиллагер не выстрелил в жителя");
    println!("pillager targets villager ok");
    p.clear().await;

    // 2. Паук выбирает железного голема и бьёт его.
    p.cmd(&format!(
        "summon minecraft:iron_golem {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
        X + 2,
        Z
    ))
    .await;
    for _ in 0..20 {
        if p.golem_id.is_some() {
            break;
        }
        p.pump(100).await;
    }
    assert!(p.golem_id.is_some(), "голем не появился");
    p.cmd(&format!("summon minecraft:spider {}.5 {Y} {}.5", X + 4, Z))
        .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while p.golem_min_health >= 99.5 && Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(
        p.golem_min_health < 99.5,
        "паук не атаковал голема: hp {}",
        p.golem_min_health
    );
    println!("spider targets iron_golem ok (hp {})", p.golem_min_health);
    p.clear().await;

    // 3. Слизень выбирает железного голема и бьёт касанием.
    p.cmd(&format!(
        "summon minecraft:iron_golem {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
        X + 2,
        Z
    ))
    .await;
    for _ in 0..20 {
        if p.golem_id.is_some() {
            break;
        }
        p.pump(100).await;
    }
    assert!(p.golem_id.is_some(), "голем не появился");
    p.cmd(&format!(
        "summon minecraft:slime {}.5 {Y} {}.5 {{Size:2,PersistenceRequired:1b}}",
        X + 3,
        Z
    ))
    .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while p.golem_min_health >= 99.5 && Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(
        p.golem_min_health < 99.5,
        "слизень не атаковал голема: hp {}",
        p.golem_min_health
    );
    println!("slime targets iron_golem ok (hp {})", p.golem_min_health);

    p.clear().await;
    println!("hostile_prey_probe: ok");
}
