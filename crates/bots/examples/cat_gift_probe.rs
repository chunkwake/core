//! Live check for `CatRelaxOnOwnerGoal.giveMorningGift`:
//! after the owner sleeps at least `FULL_SLEEP_TICKS` next to a relaxing tamed
//! cat, waking the owner gives a morning-gift item entity from
//! `minecraft:gameplay/cat_morning_gift`.
//!
//! `cat_gift_probe <addr> <packets.json>`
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
    cat_kind: i32,
    item_kind: i32,
    cat_id: Option<i32>,
    saw_lying: bool,
    saw_item: bool,
    item_pos: Option<[f64; 3]>,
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
                    if entity_id == cat_id && kind == 8 && index == 21 && b != 0 {
                        self.saw_lying = true;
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

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        // Потоки игроков читаются независимо: ждать событие от обоих сразу
        // нельзя, второй может молчать, и первый отставал бы от сервера.
        let other = &mut self.other;
        let idle = async {
            while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, other.next_event()).await {}
        };
        let c = &mut self.c;
        let mut seen = Vec::new();
        let main = async {
            while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, c.next_event()).await {
                seen.push(event);
            }
        };
        tokio::join!(idle, main);
        for event in seen {
            if let Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            } = event
            {
                if kind == self.cat_kind {
                    self.cat_id = Some(entity_id);
                } else if kind == self.item_kind {
                    self.saw_item = true;
                    self.item_pos = Some(pos);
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
    let kind_of = |name: &str| {
        registries["minecraft:entity_type"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let cat_kind = kind_of("minecraft:cat");
    let item_kind = kind_of("minecraft:item");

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
    // Второй игрок не даёт одному спящему пропустить ночь (`100%`).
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
    let mut p = Probe {
        c,
        other,
        sb_command: sb("chat_command"),
        sb_use_on: sb("use_item_on"),
        cb_meta,
        cat_kind,
        item_kind,
        cat_id: None,
        saw_lying: false,
        saw_item: false,
        item_pos: None,
        seq: 0,
    };
    p.c.capture_also = vec![cb_meta];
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
        // Пол толстый: перед подарком кошка телепортируется до 2 блоков вниз
        // и сквозь тонкую площадку упала бы на землю (так и в ванили).
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 8,
            Y - 4,
            Z - 8,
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
        format!("tp @s {}.5 {Y} {}.5", X, Z - 2),
        format!("tp sleeper2 {}.5 {Y} {}.5", X - 3, Z + 3),
        "kill @e[type=minecraft:cat]".to_string(),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();

    // Шанс подарка 0.7 (day_time 0): при неудаче повторяем ночь со свежей
    // кошкой (иначе после пробуждения она успевает сесть на ногу кровати).
    for attempt in 1..=8 {
        p.cat_id = None;
        p.saw_item = false;
        p.saw_lying = false;
        p.item_pos = None;
        p.cmd(&format!(
            "summon minecraft:cat {}.5 {Y} {}.5 {{PersistenceRequired:1b,Tame:1b,Owner:[I;{},{},{},{}],sound_variant:\"minecraft:classic\"}}",
            X + 1,
            Z - 1,
            OWNER[0],
            OWNER[1],
            OWNER[2],
            OWNER[3]
        ))
        .await;
        for _ in 0..20 {
            if p.cat_id.is_some() {
                break;
            }
            p.pump(100).await;
        }
        assert!(
            p.cat_id.is_some(),
            "кошка не появилась на попытке {attempt}"
        );
        // Проснувшийся игрок остаётся на кровати — уводим его рядом и
        // повторяем ночь (шанс подарка 0.7).
        p.cmd(&format!("tp @s {}.5 {Y} {}.5", X, Z - 2)).await;
        p.cmd("time set midnight").await;
        p.use_on(head, 1).await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        while !p.saw_lying && tokio::time::Instant::now() < deadline {
            p.pump(100).await;
        }
        assert!(
            p.saw_lying,
            "кошка не легла у спящего владельца на попытке {attempt}"
        );
        // `FULL_SLEEP_TICKS = 100` тиков (5 с) + запас на тик цели.
        p.pump(5600).await;
        p.cmd("time set 0").await;
        p.pump(900).await;
        if p.saw_item {
            let pos = p.item_pos.unwrap();
            assert!(
                (pos[0] - f64::from(X)).abs() <= 12.0
                    && (pos[1] - f64::from(Y)).abs() <= 8.0
                    && (pos[2] - f64::from(Z)).abs() <= 12.0,
                "подарок появился далеко от кошки: {pos:?}"
            );
            println!("cat morning gift ok (attempt {attempt}, pos {pos:?})");
            p.cmd("kill @e[type=!minecraft:player]").await;
            println!("cat_gift_probe: ok");
            return;
        }
    }
    panic!("утренний подарок кошки не появился за 8 ночей");
}
