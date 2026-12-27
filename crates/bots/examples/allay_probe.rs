//! Аллей: подбор предметов и доставка собранного к блоку нот.
//!
//! `allay_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

fn pack_block([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3FF_FFFF) << 38) | ((z as i64 & 0x3FF_FFFF) << 12) | (y as i64 & 0xFFF)
}

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_interact: i32,
    sb_select: i32,
    sb_use_on: i32,
    use_seq: i32,
    allay_type: i32,
    item_type: i32,
    allay: Option<i32>,
    delivered: bool,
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
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            };
            if let Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            } = ev
            {
                let near_start = (pos[0] - f64::from(X + 3)).abs() < 16.0
                    && (pos[1] - f64::from(Y)).abs() < 16.0
                    && (pos[2] - f64::from(Z)).abs() < 16.0;
                let near_note = (pos[0] - f64::from(X + 10)).abs() < 4.0
                    && (pos[1] - f64::from(Y)).abs() < 4.0
                    && (pos[2] - f64::from(Z)).abs() < 4.0;
                if kind == self.allay_type && near_start {
                    self.allay = Some(entity_id);
                }
                if kind == self.item_type && near_note {
                    self.delivered = true;
                }
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(200).await;
    }

    async fn use_on(&mut self, pos: [i32; 3]) {
        self.use_seq += 1;
        let mut w = self.packet(self.sb_use_on);
        w.var_int(0)
            .i64(pack_block(pos))
            .var_int(1)
            .f32(0.5)
            .f32(1.0)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.use_seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
    }

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(800).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let type_id = |name: &str| {
        reg["minecraft:entity_type"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let allay_type = type_id("minecraft:allay");
    let item_type = type_id("minecraft:item");
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let mut p = Probe {
        c: Client::connect(
            &a[1],
            "boater",
            ids,
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap(),
        sb_command: sb("chat_command"),
        sb_interact: sb("interact"),
        sb_select: sb("set_carried_item"),
        sb_use_on: sb("use_item_on"),
        use_seq: 0,
        allay_type,
        item_type,
        allay: None,
        delivered: false,
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Ok(Event::Position(_)) = p.c.next_event().await {
                break;
            }
        }
    })
    .await
    .expect("player position");
    tokio::time::sleep(Duration::from_secs(16)).await;
    p.c.confirm_loaded().await.unwrap();
    p.pump(500).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 12,
            Z - 12,
            X + 12,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 12,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        "kill @e[type=minecraft:allay,distance=..96]".to_string(),
        "kill @e[type=minecraft:item,distance=..96]".to_string(),
        format!(
            "summon minecraft:allay {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,DuplicationCooldown:6000}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while p.allay.is_none() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "аллей не появился в add_entity"
        );
        p.pump(500).await;
    }
    let allay = p.allay.unwrap();
    println!("allay {allay}");

    // Даём аллею камень: он становится `LIKED_PLAYER`.
    p.cmd("item replace entity @s hotbar.0 with minecraft:stone")
        .await;
    p.select(0).await;
    p.interact(allay).await;

    // Уводим игрока дальше 64 блоков: цель доставки — только блок нот.
    p.cmd(&format!("tp @s {}.5 {Y} {Z}.5", X + 70)).await;
    p.cmd(&format!(
        "summon minecraft:item {}.5 {Y} {Z}.5 {{Item:{{id:\"minecraft:stone\",count:5}}}}",
        X + 3
    ))
    .await;
    p.pump(4000).await;

    // Блок нот на полу; игрок щёлкает по нему и сразу уходит далеко,
    // чтобы аллей доставлял именно к блоку, а не к игроку.
    p.cmd(&format!(
        "setblock {} {} {} minecraft:note_block",
        X + 10,
        Y - 1,
        Z
    ))
    .await;
    p.cmd(&format!("tp @s {}.5 {Y} {}.5", X + 10, Z + 3)).await;
    p.use_on([X + 10, Y - 1, Z]).await;
    p.cmd(&format!("tp @s {}.5 {Y} {}.5", X - 10, Z)).await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    while !p.delivered {
        assert!(
            tokio::time::Instant::now() < deadline,
            "аллей не доставил предметы к блоку нот"
        );
        p.pump(500).await;
    }
    println!("allay delivers collected items to the note block ok");
    println!("PASS");
}
