//! Прирученный попугай садится на плечо хозяина (`LandOnOwnersShoulderGoal`)
//! и слетает от урона: метаданные 19 игрока и появление сущности.
//!
//! `parrot_shoulder_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

struct Probe {
    c: Client,
    command: i32,
    parrot_kind: i32,
    parrots: Vec<i32>,
}

impl Probe {
    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(ev)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
                && kind == self.parrot_kind
            {
                self.parrots.push(entity_id);
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.command).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(200).await;
    }

    /// Последнее левое плечо из метаданных игрока: `Some(0)` — пусто.
    fn left(&mut self) -> Option<u8> {
        let mut own = Writer::new();
        own.var_int(self.c.entity_id);
        let own = own.buf;
        let mut last = None;
        for (_, body) in std::mem::take(&mut self.c.captured_by) {
            if let Some([19, 19, v, ..]) = body.strip_prefix(own.as_slice()) {
                last = Some(*v);
            }
        }
        last
    }

    async fn wait_left(&mut self, want: u8, seconds: u32) -> bool {
        for _ in 0..seconds * 5 {
            self.pump(200).await;
            if self.left() == Some(want) {
                return true;
            }
        }
        false
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let registries = std::path::Path::new(&a[2]).with_file_name("registries.json");
    let reg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(registries).unwrap()).unwrap();
    let kinds = &reg["minecraft:entity_type"]["entries"];
    let parrot_kind = kinds["minecraft:parrot"]["protocol_id"].as_i64().unwrap() as i32;
    let id = |d, n| table.id(State::Play, d, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "probe",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![id(Direction::Clientbound, "set_entity_data")];
    let mut p = Probe {
        c,
        command: id(Direction::Serverbound, "chat_command"),
        parrot_kind,
        parrots: Vec::new(),
    };
    p.pump(1500).await;
    for line in [
        "gamemode survival",
        "kill @e[type=!minecraft:player]",
        "summon minecraft:parrot ~1 ~ ~ {Variant:3,PersistenceRequired:1b}",
        "data modify entity @e[type=minecraft:parrot,limit=1] Owner set from entity @s UUID",
    ] {
        p.cmd(line).await;
    }
    assert_eq!(p.parrots.len(), 1, "попугай не появился");
    // `OPTIONAL_UNSIGNED_INT`: значение плюс один.
    assert!(p.wait_left(4, 25).await, "попугай не сел на плечо");
    println!("parrot landed on the shoulder ok");
    p.pump(1500).await;
    p.cmd("damage @s 1 minecraft:generic").await;
    assert!(p.wait_left(0, 5).await, "плечо не освободилось");
    p.pump(1000).await;
    assert_eq!(p.parrots.len(), 2, "попугай не вернулся в мир");
    println!("parrot_shoulder_probe: ok");
}
