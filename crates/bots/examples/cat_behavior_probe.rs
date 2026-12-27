//! Live check for cat 26.3 relaxation:
//! tamed cat near its sleeping owner moves to the bed, syncs
//! `IS_LYING` (21) / `RELAX_STATE_ONE` (22) metadata, purrs, and clears the
//! lying flag after the owner wakes up.
//!
//! `cat_behavior_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 3300;
const Y: i32 = 100;
const Z: i32 = 8;
/// UUID игрока `boater`: a0ad1a0e-6879-328a-b398-747f79be8dc7.
const OWNER: [i32; 4] = [-1599268338, 1752773258, -1281854337, 2042531271];

fn pack_pos([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3ffffff) << 38) | ((z as i64 & 0x3ffffff) << 12) | (y as i64 & 0xfff)
}

struct Probe {
    c: Client,
    other: Client,
    sb_command: i32,
    sb_use_on: i32,
    cb_meta: i32,
    cb_sound: i32,
    cb_sound_entity: i32,
    cat_kind: i32,
    cat_id: Option<i32>,
    cat_purr: i32,
    lie_state: Option<bool>,
    saw_relaxed: bool,
    saw_lying: bool,
    saw_lying_clear: bool,
    saw_purr: bool,
    seq: i32,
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
                    if entity_id == cat_id && kind == 8 && (index == 21 || index == 22) {
                        let value = b != 0;
                        if index == 21 {
                            if value {
                                self.saw_lying = true;
                            } else if self.lie_state == Some(true) {
                                self.saw_lying_clear = true;
                            }
                            self.lie_state = Some(value);
                        } else if index == 22 && value {
                            self.saw_relaxed = true;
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
            } else if id == self.cb_sound || id == self.cb_sound_entity {
                let mut r = Reader::new(&body);
                if let Ok(sound) = r.var_int()
                    && sound > 0
                    && sound - 1 == self.cat_purr
                {
                    self.saw_purr = true;
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                break;
            }
            let c = &mut self.c;
            let other = &mut self.other;
            let (ra, rb) = tokio::join!(
                tokio::time::timeout(left, c.next_event()),
                tokio::time::timeout(left, other.next_event()),
            );
            match ra {
                Ok(Ok(Event::EntitySpawned {
                    entity_id, kind, ..
                })) => {
                    if kind == self.cat_kind {
                        self.cat_id = Some(entity_id);
                    }
                }
                Ok(Ok(_)) => {}
                Ok(Err(_)) => break,
                Err(_) => {}
            }
            let _ = rb;
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }

    async fn use_on(&mut self, pos: [i32; 3], face: i32) {
        self.seq += 1;
        let mut w = self.packet(self.sb_use_on);
        w.var_int(0)
            .i64(pack_pos(pos))
            .var_int(face)
            .f32(0.5)
            .f32(0.5)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(800).await;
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
    let cat_purr =
        registries["minecraft:sound_event"]["entries"]["minecraft:entity.cat.purr"]["protocol_id"]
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
    // Второй онлайн-игрок нужен, чтобы один спящий не пропускал ночь сразу
    // (`players_sleeping_percentage = 100`): владелец остаётся в кровати.
    let other = Client::connect(
        &a[1],
        "sleeper2",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_meta = cb("set_entity_data");
    let cb_sound = cb("sound");
    let cb_sound_entity = cb("sound_entity");
    let mut p = Probe {
        c,
        other,
        sb_command: sb("chat_command"),
        sb_use_on: sb("use_item_on"),
        cb_meta,
        cb_sound,
        cb_sound_entity,
        cat_kind,
        cat_id: None,
        cat_purr,
        lie_state: None,
        saw_relaxed: false,
        saw_lying: false,
        saw_lying_clear: false,
        saw_purr: false,
        seq: 0,
    };
    p.c.capture_also = vec![cb_meta, cb_sound, cb_sound_entity];
    p.pump(600).await;

    let head = [X, Y, Z - 1];
    let foot = [X, Y, Z];
    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "time set midnight".to_string(),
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
        format!(
            "setblock {} {} {} minecraft:red_bed[part=foot,facing=north]",
            foot[0], foot[1], foot[2]
        ),
        format!(
            "setblock {} {} {} minecraft:red_bed[part=head,facing=north]",
            head[0], head[1], head[2]
        ),
        format!(
            "summon minecraft:cat {}.5 {Y} {}.5 {{PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}],sound_variant:\"minecraft:classic\"}}",
            X + 1,
            Z - 1,
            OWNER[0],
            OWNER[1],
            OWNER[2],
            OWNER[3]
        ),
        format!("tp @s {}.5 {Y} {}.5", X, Z - 2),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();
    for _ in 0..20 {
        if p.cat_id.is_some() {
            break;
        }
        p.pump(100).await;
    }
    assert!(p.cat_id.is_some(), "кошка не появилась");

    p.use_on(head, 1).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while !(p.saw_relaxed && p.saw_lying && p.saw_purr) && tokio::time::Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(p.saw_relaxed, "RELAX_STATE_ONE (22) не стал true");
    assert!(p.saw_lying, "IS_LYING (21) не стал true");
    assert!(p.saw_purr, "не пришёл звук мурчания entity.cat.purr");
    println!("cat relax/lying metadata and purr ok");

    p.cmd("time set day").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while !p.saw_lying_clear && tokio::time::Instant::now() < deadline {
        p.pump(100).await;
    }
    assert!(p.saw_lying_clear, "IS_LYING не сбросился после пробуждения");
    println!("cat lying clears after owner wakes ok");

    p.cmd("kill @e[type=!minecraft:player]").await;
    println!("cat_behavior_probe: ok");
}
