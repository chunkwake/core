//! Live check for passive mob sound behaviours:
//! untamed cats beg for food while `CatTemptGoal` is active, and parrots
//! imitate nearby creepers via `Parrot.imitateNearby`.
//!
//! `mob_sounds_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;

const X: i32 = 3300;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    cb_sound: i32,
    cb_sound_entity: i32,
    seen: HashSet<i32>,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_sound || id == self.cb_sound_entity {
                let mut r = Reader::new(&body);
                if let Ok(sound) = r.var_int()
                    && sound > 0
                {
                    self.seen.insert(sound - 1);
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(_)) => {}
                Ok(Err(_)) => break,
                Err(_) => break,
            }
        }
        self.drain();
    }

    async fn send_cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn cmd(&mut self, line: &str) {
        self.send_cmd(line).await;
        self.pump(150).await;
    }

    async fn select_slot(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(100).await;
    }

    async fn wait_for(&mut self, wanted: &[i32], timeout_ms: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            self.pump(100).await;
            if wanted.iter().all(|id| self.seen.contains(id)) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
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
    let sound_id = |name: &str| {
        registries["minecraft:sound_event"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let cat_classic = sound_id("minecraft:entity.cat.beg_for_food");
    let cat_royal = sound_id("minecraft:entity.cat_royal.beg_for_food");
    let parrot_creeper = sound_id("minecraft:entity.parrot.imitate.creeper");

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
    let cb_sound = cb("sound");
    let cb_sound_entity = cb("sound_entity");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_select: sb("set_carried_item"),
        cb_sound,
        cb_sound_entity,
        seen: HashSet::new(),
    };
    p.c.capture_also = vec![cb_sound, cb_sound_entity];
    p.pump(600).await;

    for line in [
        "difficulty normal".to_string(),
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
        "item replace entity @s hotbar.0 with minecraft:cod".to_string(),
    ] {
        p.cmd(&line).await;
    }
    p.select_slot(0).await;

    // Untamed cats (classic + royal) approach the player holding cod and beg
    // every 100 ticks while CatTemptGoal is running.
    p.seen.clear();
    p.cmd(&format!(
        "summon minecraft:cat {}.5 {Y} {}.5 {{PersistenceRequired:1b,sound_variant:\"minecraft:classic\"}}",
        X + 3,
        Z - 1
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:cat {}.5 {Y} {}.5 {{PersistenceRequired:1b,sound_variant:\"minecraft:royal\"}}",
        X + 4,
        Z + 2
    ))
    .await;
    assert!(
        p.wait_for(&[cat_classic, cat_royal], 10_000).await,
        "missing cat beg_for_food sounds: classic seen={}, royal seen={}, seen={:?}",
        p.seen.contains(&cat_classic),
        p.seen.contains(&cat_royal),
        p.seen
    );
    println!("cat beg_for_food sounds ok");

    // Sitting parrots stay put; many of them make the 1/400 * 1/2 nearby
    // imitation roll deterministic in a live check. A creeper is the target.
    p.seen.clear();
    p.cmd("kill @e[type=!minecraft:player]").await;
    p.cmd(&format!(
        "summon minecraft:creeper {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
        X + 7,
        Z
    ))
    .await;
    for i in 0..40 {
        let x = X + 2 + (i % 8);
        let z = Z - 2 + (i / 8);
        p.send_cmd(&format!(
            "summon minecraft:parrot {}.5 {Y} {}.5 {{PersistenceRequired:1b,Owner:[I;1,2,3,4],Sitting:1b}}",
            x, z
        ))
        .await;
    }
    p.pump(1000).await;
    assert!(
        p.wait_for(&[parrot_creeper], 12_000).await,
        "missing parrot creeper imitation, seen={:?}",
        p.seen
    );
    println!("parrot nearby imitation sound ok");

    p.cmd("kill @e[type=!minecraft:player]").await;
    println!("mob_sounds_probe: ok");
}
