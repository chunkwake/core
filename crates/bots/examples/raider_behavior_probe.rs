//! Live check for raider behaviour:
//! * patrolling pillager holds ground at >10 blocks instead of approaching;
//! * a manual `CanJoinRaid` pillager joins an active raid's current wave
//!   (`Wave`/`RaidId` updated in NBT);
//! * `/data get` exposes raider `Wave`, `CanJoinRaid`, `RaidId`.
//!
//! `raider_behavior_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

const X: i32 = 2304;
const Y: i32 = 100;
const Z: i32 = 8;

const RAIDERS: [&str; 5] = [
    "minecraft:pillager",
    "minecraft:vindicator",
    "minecraft:evoker",
    "minecraft:witch",
    "minecraft:ravager",
];

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    kinds: HashMap<i32, &'static str>,
    pillager_kind: i32,
    mobs: HashMap<i32, [f64; 3]>,
    track_patrol: bool,
    patrol_id: Option<i32>,
    patrol_start: Option<[f64; 3]>,
    raider_spawned: bool,
    chat: String,
}

fn flatten(v: &Value, out: &mut String) {
    if let Some(s) = v.as_str() {
        out.push_str(s);
        return;
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        out.push_str(s);
    }
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            flatten(arg, out);
            out.push(' ');
        }
    }
    if let Some(args) = v.get("extra").and_then(Value::as_array) {
        for arg in args {
            flatten(arg, out);
        }
    }
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn apply(&mut self, ev: Event) {
        match ev {
            Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            } => {
                self.mobs.insert(entity_id, pos);
                if self.track_patrol && kind == self.pillager_kind && self.patrol_id.is_none() {
                    self.patrol_id = Some(entity_id);
                    self.patrol_start = Some(pos);
                    self.track_patrol = false;
                }
                if self.kinds.contains_key(&kind) {
                    self.raider_spawned = true;
                }
            }
            Event::EntityMoved {
                entity_id, delta, ..
            } => {
                if let Some(pos) = self.mobs.get_mut(&entity_id) {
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

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    flatten(&component, &mut self.chat);
                    self.chat.push('\n');
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(ev)) => self.apply(ev),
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
        self.pump(180).await;
    }

    async fn query(&mut self, target: &str) -> String {
        self.pump(100).await;
        self.chat.clear();
        let mut w = self.packet(self.sb_command);
        w.string(&format!("data get entity {target}"));
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(500).await;
        std::mem::take(&mut self.chat)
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
    let pid = |name: &str| {
        registries["minecraft:entity_type"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let mut kinds = HashMap::new();
    for name in RAIDERS {
        kinds.insert(pid(name), name);
    }
    let pillager_kind = pid("minecraft:pillager");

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
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat,
        kinds,
        pillager_kind,
        mobs: HashMap::new(),
        track_patrol: false,
        patrol_id: None,
        patrol_start: None,
        raider_spawned: false,
        chat: String::new(),
    };
    p.c.capture_also = vec![cb_chat];
    p.pump(600).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "kill @e[type=!minecraft:player]".to_string(),
        format!(
            "fill {} 99 {} {} 104 {} minecraft:stone",
            X - 16,
            Z - 16,
            X + 16,
            Z + 40
        ),
        format!(
            "fill {} {Y} {} {} 104 {} minecraft:air",
            X - 16,
            Z - 16,
            X + 16,
            Z + 40
        ),
        format!("setblock {X} {Y} {Z} minecraft:red_bed[part=foot,facing=south]"),
        format!(
            "setblock {X} {Y} {} minecraft:red_bed[part=head,facing=south]",
            Z + 1
        ),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 4 true".to_string(),
        format!("tp @s {X}.5 {Y} {}.5 180 20", Z + 11),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();

    // 1) HoldGroundAttackGoal: pillager at 12 blocks has a target but must not
    // approach or shoot while the player stays outside the 10-block radius.
    p.mobs.clear();
    p.patrol_id = None;
    p.patrol_start = None;
    p.track_patrol = true;
    p.cmd(&format!(
        "summon minecraft:pillager {X}.5 {Y} {}.5 {{PersistenceRequired:1b,Patrolling:1b,CanJoinRaid:0b}}",
        Z + 23
    ))
    .await;
    for _ in 0..20 {
        if p.patrol_id.is_some() {
            break;
        }
        p.pump(100).await;
    }
    let patrol_id = p.patrol_id.expect("патрульный пиллагер не появился");
    let start = p.patrol_start.expect("нет позиции спавна");
    for _ in 0..40 {
        p.pump(100).await;
    }
    let pos = *p.mobs.get(&patrol_id).expect("патрульный исчез");
    let moved =
        ((pos[0] - start[0]).powi(2) + (pos[1] - start[1]).powi(2) + (pos[2] - start[2]).powi(2))
            .sqrt();
    assert!(
        moved < 0.25,
        "патрульный сдвинулся при HoldGround: start={start:?} pos={pos:?} moved={moved}"
    );
    println!("raider hold ground ok");

    // 2) Raid start + join existing raid.
    p.track_patrol = false;
    p.cmd("kill @e[type=!minecraft:player]").await;
    p.raider_spawned = false;
    for (line, wait) in chunkwake_bots::raid_start([X, Y, Z]) {
        p.cmd(&line).await;
        p.pump(wait).await;
    }
    for _ in 0..80 {
        if p.raider_spawned {
            break;
        }
        p.cmd(&chunkwake_bots::raid_gather([X + 6, Y, Z + 6])).await;
        p.pump(250).await;
    }
    assert!(p.raider_spawned, "волна рейда не появилась");
    p.cmd(&format!("tp @s {X}.5 {Y} {}.5 180 20", Z + 32)).await;
    p.cmd("gamemode creative").await;
    p.cmd(&format!(
        "summon minecraft:pillager {}.5 {Y} {}.5 {{PersistenceRequired:1b,CanJoinRaid:1b,Patrolling:1b,Wave:0}}",
        X + 2,
        Z + 32
    ))
    .await;
    p.pump(2500).await;
    // Присоединившийся разбойник может уйти к дому (`RaiderMoveThroughVillageGoal`),
    // поэтому берём ближайшего к игроку пиллагера без ограничения 8 блоков.
    let nbt = p
        .query("@e[type=minecraft:pillager,sort=nearest,limit=1]")
        .await;
    assert!(
        nbt.contains("Wave:1"),
        "присоединившийся разбойник не получил Wave:1: {nbt}"
    );
    assert!(
        nbt.contains("RaidId:"),
        "присоединившийся разбойник не получил RaidId: {nbt}"
    );
    assert!(nbt.contains("CanJoinRaid:1b"), "CanJoinRaid потерян: {nbt}");
    println!("raider join existing raid ok");

    p.cmd("kill @e[type=!minecraft:player]").await;
    println!("raider_behavior_probe: ok");
}
