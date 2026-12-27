//! Allay on a lead: attach a lead and verify the allay follows the player in
//! flight instead of staying behind.
//!
//! `allay_leash_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use serde_json::Value;
use std::time::Duration;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_interact: i32,
    allay_type: i32,
    allay: Option<i32>,
    allay_pos: Option<[f64; 3]>,
    player_pos: Option<[f64; 3]>,
    linked: bool,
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
            match ev {
                Event::EntitySpawned {
                    entity_id,
                    kind,
                    pos,
                    ..
                } if kind == self.allay_type
                    && self.player_pos.is_none_or(|p| dist2(pos, p) < 16.0 * 16.0) =>
                {
                    self.allay = Some(entity_id);
                    self.allay_pos = Some(pos);
                }
                Event::EntitySpawned { entity_id, pos, .. } if Some(entity_id) == self.allay => {
                    self.allay_pos = Some(pos)
                }
                Event::EntityMoved {
                    entity_id, delta, ..
                } if Some(entity_id) == self.allay => {
                    if let Some(p) = &mut self.allay_pos {
                        for i in 0..3 {
                            p[i] += delta[i];
                        }
                    }
                }
                Event::EntityLink { source, dest } if Some(source) == self.allay && dest != 0 => {
                    self.linked = true;
                }
                Event::Position(pos) => self.player_pos = Some(pos),
                _ => {}
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn wait_chunks_quiet(&mut self) {
        let mut last = self.c.chunks_in;
        let mut quiet = 0;
        for _ in 0..120 {
            self.pump(500).await;
            if self.c.chunks_in == last {
                quiet += 1;
                if quiet >= 3 {
                    return;
                }
            } else {
                last = self.c.chunks_in;
                quiet = 0;
            }
        }
    }

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    /// Ждёт, пока сервер применит телепорт игрока.
    async fn wait_player_at(&mut self, target: [f64; 3]) -> bool {
        for _ in 0..100 {
            self.pump(200).await;
            if let Some(p) = self.player_pos
                && (0..3).all(|i| (p[i] - target[i]).abs() < 1.0)
            {
                return true;
            }
        }
        false
    }
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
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
    let allay_type = reg["minecraft:entity_type"]["entries"]["minecraft:allay"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let c = Client::connect(
        &a[1],
        "rider",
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
        sb_interact: sb("interact"),
        allay_type,
        allay: None,
        allay_pos: None,
        player_pos: None,
        linked: false,
    };
    p.pump(2000).await;

    for line in [
        "difficulty peaceful",
        "gamemode survival",
        "effect give @s minecraft:resistance 999 4 true",
        "clear @s",
        "time set noon",
        "kill @e[type=!minecraft:player,distance=..64]",
        "execute at @s run fill ~-10 ~-1 ~-10 ~10 ~-1 ~10 minecraft:stone",
        "execute at @s run fill ~-10 ~ ~-10 ~10 ~6 ~10 minecraft:air",
    ] {
        p.cmd(line).await;
    }
    p.pump(8000).await;
    p.c.confirm_loaded().await.unwrap();

    p.cmd("item replace entity @s hotbar.0 with minecraft:lead")
        .await;
    p.select(0).await;
    for _ in 0..3 {
        if p.allay.is_some() {
            break;
        }
        p.cmd("summon minecraft:allay ~3 ~1 ~ {PersistenceRequired:1b}")
            .await;
        for _ in 0..30 {
            p.pump(200).await;
            if p.allay.is_some() {
                break;
            }
        }
    }
    let allay = p.allay.expect("аллей не появился в add_entity");
    println!("allay {allay}");

    p.wait_chunks_quiet().await;
    p.interact(allay).await;
    for _ in 0..100 {
        p.pump(200).await;
        if p.linked {
            break;
        }
    }
    assert!(p.linked, "аллей не привязан поводком");
    let start = p.allay_pos.expect("нет позиции аллея");
    println!("start {start:?}");

    // Игрок уходит на 9 блоков вперёд от аллея; поводок должен подтянуть его.
    let mut last = start;
    for step in 0..3 {
        let target = [last[0] + 9.0, last[1], last[2]];
        p.cmd(&format!("tp @s {} {} {}", target[0], target[1], target[2]))
            .await;
        assert!(p.wait_player_at(target).await, "телепорт не применился");
        let mut moved = false;
        for _ in 0..75 {
            p.pump(200).await;
            if let Some(at) = p.allay_pos
                && let Some(player) = p.player_pos
                && dist(at, player) < 8.0
            {
                println!("step {step}: allay {at:?} player {player:?}");
                assert!(
                    at[0] - last[0] > 2.0,
                    "аллей не полетел за игроком: {last:?} -> {at:?}"
                );
                last = at;
                moved = true;
                break;
            }
        }
        assert!(moved, "аллей остался на месте: {:?}", p.allay_pos);
    }
    println!("allay_leash_probe: ok");
}
