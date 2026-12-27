//! Live check for `CatLieOnBlockGoal` and `CatSitOnBlockGoal`:
//! a tamed cat lies on a bed (`IS_LYING`, 21) and sits on a chest
//! (`TamableAnimal.DATA_FLAGS_ID`, 18, bit 0).
//!
//! `cat_blocks_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 3300;
const Y: i32 = 100;
const Z: i32 = 8;
const OWNER: [i32; 4] = [-1599268338, 1752773258, -1281854337, 2042531271];

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    cat_kind: i32,
    cat_id: Option<i32>,
    saw_lying: bool,
    saw_sitting: bool,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn apply_meta(&mut self, body: &[u8]) {
        let Some(cat_id) = self.cat_id else {
            return;
        };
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
                    if entity_id == cat_id {
                        if kind == 8 && index == 21 && b != 0 {
                            self.saw_lying = true;
                        }
                        if kind == 0 && index == 18 && b & 1 != 0 {
                            self.saw_sitting = true;
                        }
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
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(Event::EntitySpawned {
                    entity_id, kind, ..
                })) => {
                    if kind == self.cat_kind {
                        self.cat_id = Some(entity_id);
                    }
                }
                Ok(Ok(_)) => {}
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

    async fn wait_cat(&mut self) {
        for _ in 0..30 {
            if self.cat_id.is_some() {
                return;
            }
            self.pump(100).await;
        }
        panic!("кошка не появилась");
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
    let cat_kind = registries["minecraft:entity_type"]["entries"]["minecraft:cat"]["protocol_id"]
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
        cat_kind,
        cat_id: None,
        saw_lying: false,
        saw_sitting: false,
    };
    p.c.capture_also = vec![cb_meta];
    p.pump(600).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "kill @e[type=!minecraft:player]".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 4,
            X + 8,
            Y - 1,
            Z + 8
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 4,
            X + 8,
            Y + 4,
            Z + 8
        ),
        format!("setblock {X} {Y} {Z} minecraft:red_bed[part=foot,facing=south]"),
        format!(
            "setblock {X} {Y} {} minecraft:red_bed[part=head,facing=south]",
            Z + 1
        ),
        format!("tp @s {}.5 {Y} {}.5", X - 2, Z - 2),
        format!(
            "summon minecraft:cat {}.5 {Y} {}.5 {{PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}]}}",
            X + 2,
            Z + 1,
            OWNER[0],
            OWNER[1],
            OWNER[2],
            OWNER[3]
        ),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();
    p.wait_cat().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !p.saw_lying && tokio::time::Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(p.saw_lying, "IS_LYING (21) на кровати не стал true");
    println!("cat lie on bed ok");

    // Убираем кровать и ставим сундук: CatLieOnBlock не найдёт цель,
    // CatSitOnBlock сядет на сундук.
    p.cmd("kill @e[type=!minecraft:player]").await;
    p.cmd(&format!("setblock {X} {Y} {Z} minecraft:air")).await;
    p.cmd(&format!("setblock {X} {Y} {} minecraft:air", Z + 1))
        .await;
    p.cat_id = None;
    p.saw_sitting = false;
    p.cmd(&format!("setblock {X} {Y} {Z} minecraft:chest"))
        .await;
    p.cmd(&format!(
        "summon minecraft:cat {}.5 {Y} {}.5 {{PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}]}}",
        X + 2,
        Z,
        OWNER[0],
        OWNER[1],
        OWNER[2],
        OWNER[3]
    ))
    .await;
    p.wait_cat().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !p.saw_sitting && tokio::time::Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(
        p.saw_sitting,
        "сидение на сундуке (индекс 18, бит 0) не стало true"
    );
    println!("cat sit on chest ok");

    p.cmd("kill @e[type=!minecraft:player]").await;
    println!("cat_blocks_probe: ok");
}
