//! `PiglinAi.pickUpItem`: пиглин подбирает выброшенный золотой слиток с земли,
//! начинает любование (`ADMIRING_ITEM`, 119 тиков), получает достижение
//! `nether/distract_piglin` (`thrown_item_picked_up_by_entity`) и бартерит.
//!
//! `piglin_pickup_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const X: i32 = 3700;
const Y: i32 = 100;
const Z: i32 = 8;
const ADV: &str = "minecraft:nether/distract_piglin";

fn pack_pos([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3ffffff) << 38) | ((z as i64 & 0x3ffffff) << 12) | (y as i64 & 0xfff)
}

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_action: i32,
    sb_use_on: i32,
    item_type: i32,
    seq: i32,
    item_spawns: u32,
    health: f32,
    adv: HashMap<String, Vec<String>>,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let ev = match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(ev)) => ev,
                Ok(Err(_)) => break,
                Err(_) => break,
            };
            for (_, body) in std::mem::take(&mut self.c.captured_by) {
                // `set_health`: первым идёт здоровье.
                self.health = f32::from_be_bytes(body[..4].try_into().unwrap());
            }
            match ev {
                Event::EntitySpawned { kind, .. } if kind == self.item_type => {
                    self.item_spawns += 1;
                }
                Event::Advancements {
                    reset, progress, ..
                } => {
                    if reset {
                        self.adv.clear();
                    }
                    for (id, criteria) in progress {
                        if criteria.is_empty() {
                            self.adv.remove(&id);
                        } else {
                            self.adv.entry(id).or_default().extend(criteria);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    /// `player_action` 4 (`DROP_ITEM`): выбросить один предмет из руки.
    async fn drop_one(&mut self) {
        self.seq += 1;
        let mut w = self.packet(self.sb_action);
        w.var_int(4).i64(0).u8(0).var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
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
    let item_type = reg["minecraft:entity_type"]["entries"]["minecraft:item"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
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
        sb_select: sb("set_carried_item"),
        sb_action: sb("player_action"),
        sb_use_on: sb("use_item_on"),
        item_type,
        seq: 0,
        item_spawns: 0,
        health: 20.0,
        adv: HashMap::new(),
    };
    p.c.capture_also = vec![
        table
            .id(State::Play, Direction::Clientbound, "set_health")
            .unwrap(),
    ];
    p.pump(2000).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..48]".to_string(),
        "time set noon".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 6,
            X + 4,
            Y - 1,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 6,
            X + 4,
            Y + 4,
            Z + 6
        ),
        format!("tp @s {}.5 {Y} {}.5 90 80", X + 1, Z),
        "kill @e[type=minecraft:piglin]".to_string(),
        "kill @e[type=minecraft:item]".to_string(),
        format!("advancement revoke @s only {ADV}"),
        "advancement grant @s only minecraft:nether/root".to_string(),
        "item replace entity @s weapon.mainhand with minecraft:gold_ingot 1".to_string(),
        format!("summon minecraft:piglin {X}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}"),
    ] {
        p.cmd(&line).await;
    }
    p.select(0).await;
    p.pump(400).await;

    // Бросаем слиток: пиглин подберёт его после задержки 40 тиков.
    p.drop_one().await;
    // Иначе игрок поднимет слиток сам: он ходит после мобов в том же тике.
    p.cmd(&format!("tp @s {}.5 {Y} {}.5", X + 4, Z)).await;
    let start = Instant::now();
    while !p
        .adv
        .get(ADV)
        .is_some_and(|v| v.iter().any(|c| c == "distract_piglin"))
        && start.elapsed() < Duration::from_secs(8)
    {
        p.pump(250).await;
    }
    if !p.adv.contains_key(ADV) {
        // Что видно в журнале сервера: где пиглин, где слиток.
        for line in [
            "data get entity @e[type=minecraft:piglin,limit=1]",
            "data get entity @e[type=minecraft:item,limit=1]",
            "data get entity @s Pos",
        ] {
            p.cmd(line).await;
        }
        p.pump(500).await;
    }
    assert!(
        p.adv
            .get(ADV)
            .is_some_and(|v| v.iter().any(|c| c == "distract_piglin")),
        "thrown_item_picked_up_by_entity не сработал: {:?}",
        p.adv
    );
    println!("piglin pickup advancement ok");

    // Через 119 тиков любования должен появиться предмет бартера.
    let start = Instant::now();
    while p.item_spawns < 2 && start.elapsed() < Duration::from_secs(10) {
        p.pump(300).await;
    }
    assert!(
        p.item_spawns >= 2,
        "пиглин не выбросил предмет бартера после подбора (spawns={})",
        p.item_spawns
    );
    println!("piglin pickup barter ok");

    // Золотой шлем держит пиглинов в мире, пока игрок не откроет сундук.
    for line in [
        "kill @e[type=!minecraft:player]".to_string(),
        "difficulty normal".to_string(),
        "effect clear @s".to_string(),
        "gamerule natural_health_regeneration false".to_string(),
        "item replace entity @s armor.head with minecraft:golden_helmet".to_string(),
        "item replace entity @s weapon.mainhand with minecraft:air".to_string(),
        format!("tp @s {}.5 {Y} {Z}.5 -90 40", X + 1),
        format!("setblock {} {Y} {Z} minecraft:chest", X + 3),
        format!(
            "summon minecraft:piglin {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,\
             IsImmuneToZombification:1b,CannotHunt:1b,Rotation:[-90f,0f],\
             equipment:{{mainhand:{{id:\"minecraft:golden_sword\",count:1}}}}}}",
            X - 2
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(4000).await;
    let calm = p.health;
    for _ in 0..3 {
        p.seq += 1;
        let mut w = p.packet(p.sb_use_on);
        w.var_int(0).i64(pack_pos([X + 3, Y, Z])).var_int(4);
        w.f32(0.5).f32(0.5).f32(0.5).bool(false).bool(false);
        w.var_int(p.seq);
        p.c.send_raw(&w.buf).await.unwrap();
        p.pump(2500).await;
    }
    assert_eq!(calm, 20.0, "пиглин напал на игрока в золотом шлеме");
    assert!(p.health < calm, "пиглин не разозлился на открывшего сундук");
    println!("piglin guards the chest ok ({calm} -> {})", p.health);
    println!("piglin_pickup_probe: ok");
}
