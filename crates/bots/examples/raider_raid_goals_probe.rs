//! Live check for raider raid goals:
//! * `PathfindToRaidGoal`: a joined pillager outside the village walks to the raid;
//! * `RaiderMoveThroughVillageGoal`: a joined pillager inside the village walks to a home POI;
//! * `RaiderCelebration` + `Raider.IS_CELEBRATING` (metadata 16): removing the
//!   village beds after a wave turns the raid to LOSS and raiders celebrate.
//!
//! `raider_raid_goals_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

const X: i32 = 2304;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    pillager_kind: i32,
    /// id → (entity_type, pos)
    mobs: HashMap<i32, (i32, [f64; 3])>,
    pillager_spawns: u32,
    last_pillager_id: Option<i32>,
    saw_celebration: bool,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn apply_meta(&mut self, body: &[u8]) {
        let mut r = Reader::new(body);
        let Ok(entity_id) = r.var_int() else {
            return;
        };
        while let Ok(index) = r.u8() {
            if index == 0xff {
                break;
            }
            let Ok(kind) = r.var_int() else { break };
            match kind {
                0 | 8 => {
                    let Ok(b) = r.u8() else { return };
                    if kind == 8
                        && index == 16
                        && b != 0
                        && self
                            .mobs
                            .get(&entity_id)
                            .is_some_and(|(k, _)| *k == self.pillager_kind)
                    {
                        self.saw_celebration = true;
                    }
                }
                1 | 19 | 21 | 22 | 23 | 24 | 25 | 26 | 28 | 29 | 30 | 31 | 33 => {
                    if r.var_int().is_err() {
                        return;
                    }
                }
                3 => {
                    if r.bytes(4).is_err() {
                        return;
                    }
                }
                4 => {
                    if r.string(32767).is_err() {
                        return;
                    }
                }
                2 => {
                    if r.bytes(8).is_err() {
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

    fn apply(&mut self, ev: Event) {
        match ev {
            Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            } => {
                if let Some(entry) = self.mobs.get_mut(&entity_id) {
                    entry.1 = pos;
                } else if kind >= 0 {
                    self.mobs.insert(entity_id, (kind, pos));
                }
                if kind == self.pillager_kind {
                    self.pillager_spawns += 1;
                    self.last_pillager_id = Some(entity_id);
                }
            }
            Event::EntityMoved {
                entity_id, delta, ..
            } => {
                if let Some((_, pos)) = self.mobs.get_mut(&entity_id) {
                    pos[0] += delta[0];
                    pos[1] += delta[1];
                    pos[2] += delta[2];
                }
            }
            Event::EntityRemoved(ids) => {
                for id in ids {
                    self.mobs.remove(&id);
                }
            }
            _ => {}
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                break;
            }
            match tokio::time::timeout(left, self.c.next_event()).await {
                Ok(Ok(ev)) => self.apply(ev),
                Ok(Err(_)) => break,
                Err(_) => {}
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

    async fn summon_pillager(&mut self, line: &str) -> i32 {
        let before = self.pillager_spawns;
        self.cmd(line).await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if self.pillager_spawns > before
                && let Some(id) = self.last_pillager_id
            {
                return id;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "новый пиллагер не появился: spawns={} (было {before})",
                self.pillager_spawns
            );
            self.pump(100).await;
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
    let pillager_kind =
        registries["minecraft:entity_type"]["entries"]["minecraft:pillager"]["protocol_id"]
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
    let cb_meta = cb("set_entity_data");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        pillager_kind,
        mobs: HashMap::new(),
        pillager_spawns: 0,
        last_pillager_id: None,
        saw_celebration: false,
    };
    p.c.capture_also = vec![cb_meta];
    p.pump(600).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode creative".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "kill @e[type=!minecraft:player]".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 16,
            Z - 16,
            X + 16,
            Z + 56
        ),
        format!(
            "fill {} {Y} {} {} 104 {} minecraft:air",
            X - 16,
            Z - 16,
            X + 16,
            Z + 56
        ),
        format!("setblock {X} {Y} {Z} minecraft:red_bed[part=foot,facing=south]"),
        format!(
            "setblock {X} {Y} {} minecraft:red_bed[part=head,facing=south]",
            Z + 1
        ),
        format!("tp @s {X}.5 {Y} {X_Z}.5 180 20", X_Z = Z + 11),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();

    // Start a raid via Bad Omen near the beds (300-tick pre-raid cooldown).
    p.pillager_spawns = 0;
    for (line, wait) in chunkwake_bots::raid_start([X, Y, Z]) {
        p.cmd(&line).await;
        p.pump(wait).await;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    while p.pillager_spawns == 0 && tokio::time::Instant::now() < deadline {
        p.cmd(&chunkwake_bots::raid_gather([X + 6, Y, Z + 6])).await;
        p.pump(250).await;
    }
    assert!(p.pillager_spawns > 0, "волна рейда не появилась");
    // Move the creative player out of the way but keep the raid loaded.
    p.cmd(&format!("tp @s {}.5 {Y} {}.5", X, Z + 50)).await;
    p.pump(400).await;

    // 1) PathfindToRaidGoal: outside the village (bed > 32 blocks away), a
    // joined raider walks toward the raid center.
    let runner = p
        .summon_pillager(&format!(
            "summon minecraft:pillager {}.5 {Y} {}.5 {{PersistenceRequired:1b,CanJoinRaid:1b}}",
            X,
            Z + 48
        ))
        .await;
    let start = p.mobs[&runner].1;
    p.pump(6500).await;
    let end = p.mobs[&runner].1;
    assert!(
        end[2] < start[2] - 2.5,
        "PathfindToRaidGoal не повёл к рейду: start={start:?} end={end:?}"
    );
    println!("raider pathfind to raid ok (dz={:.2})", end[2] - start[2]);

    // 2) RaiderMoveThroughVillageGoal: inside the village, a joined raider
    // walks to a home POI (bed).
    let walker = p
        .summon_pillager(&format!(
            "summon minecraft:pillager {}.5 {Y} {}.5 {{PersistenceRequired:1b,CanJoinRaid:1b}}",
            X + 3,
            Z + 22
        ))
        .await;
    let start = p.mobs[&walker].1;
    p.pump(6000).await;
    let end = p.mobs[&walker].1;
    assert!(
        end[2] < start[2] - 2.0,
        "RaiderMoveThroughVillageGoal не повёл к дому: start={start:?} end={end:?}"
    );
    println!(
        "raider move through village ok (dz={:.2})",
        end[2] - start[2]
    );

    // 3) Remove the beds: the raid center is no longer a village, the raid
    // becomes LOSS and raiders set IS_CELEBRATING (metadata 16).
    p.cmd(&format!("setblock {X} {Y} {Z} minecraft:air")).await;
    p.cmd(&format!("setblock {X} {Y} {} minecraft:air", Z + 1))
        .await;
    // Праздник не начнётся, пока есть цель, а житель-приманка бессмертен.
    p.cmd("kill @e[type=minecraft:villager,distance=..96]")
        .await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !p.saw_celebration && tokio::time::Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(
        p.saw_celebration,
        "IS_CELEBRATING (16) не стал true после поражения рейда"
    );
    println!("raider celebration after raid loss ok");

    p.cmd("kill @e[type=!minecraft:player]").await;
    println!("raider_raid_goals_probe: ok");
}
