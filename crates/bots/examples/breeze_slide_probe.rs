//! Breeze: `BreezeAi.SlideToTargetSink`/`LongJump`/`Breeze.tick` — позы
//! `SLIDING` (15) и `LONG_JUMPING` (6), звук `entity.breeze.slide`; частицы и
//! `entity.breeze.whirl` сервер не шлёт.
//!
//! `breeze_slide_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 2800;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    cb_sound: i32,
    cb_sound_entity: i32,
    cb_particles: i32,
    slide_sound: i32,
    whirl_sound: i32,
    block_particle: i32,
    /// Все пришедшие позы по порядку — для разбора неудачи.
    poses: Vec<u8>,
    saw_pose: bool,
    saw_sound: bool,
    saw_whirl: bool,
    saw_jump: bool,
    server_particles: u32,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_meta {
                // `entity_meta` с одной позой: entity id, 6, 20, value, ff.
                if let Some(w) = body.windows(3).find(|w| w[..2] == [6, 20]) {
                    self.poses.push(w[2]);
                }
                if body.windows(3).any(|w| w == [6, 20, 15]) {
                    self.saw_pose = true;
                }
                if body.windows(3).any(|w| w == [6, 20, 6]) {
                    self.saw_jump = true;
                }
            } else if id == self.cb_sound {
                let mut r = Reader::new(&body);
                if let Ok(sound) = r.var_int()
                    && sound - 1 == self.slide_sound
                {
                    self.saw_sound = true;
                }
            } else if id == self.cb_sound_entity {
                let mut r = Reader::new(&body);
                if let Ok(sound) = r.var_int()
                    && sound - 1 == self.whirl_sound
                {
                    self.saw_whirl = true;
                }
            } else if id == self.cb_particles {
                let mut r = Reader::new(&body);
                if r.var_int().ok() == Some(self.block_particle) {
                    self.server_particles += 1;
                }
            }
        }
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
            let _ = ev;
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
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
    let slide_sound = sound_id("minecraft:entity.breeze.slide");
    let whirl_sound = sound_id("minecraft:entity.breeze.whirl");
    let block_particle =
        registries["minecraft:particle_type"]["entries"]["minecraft:block"]["protocol_id"]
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
    let cb_sound = cb("sound");
    let cb_sound_entity = cb("sound_entity");
    let cb_particles = cb("level_particles");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        cb_sound,
        cb_sound_entity,
        cb_particles,
        slide_sound,
        whirl_sound,
        block_particle,
        poses: Vec::new(),
        saw_pose: false,
        saw_sound: false,
        saw_whirl: false,
        saw_jump: false,
        server_particles: 0,
    };
    p.c.capture_also = vec![cb_meta, cb_sound, cb_sound_entity, cb_particles];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 2 true".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 30,
            Z - 20,
            X + 30,
            Z + 20
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 30,
            Z - 20,
            X + 30,
            Y + 8,
            Z + 20
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:breeze {}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}",
            X + 14
        ),
    ] {
        p.cmd(&line).await;
    }

    // Звук громкости 1 слышен в 16 блоках, поэтому бриз начинает в 14.
    let mut waited = 0;
    while waited < 35_000 && !(p.saw_pose && p.saw_sound) {
        p.pump(250).await;
        waited += 250;
    }
    assert!(
        p.saw_pose,
        "не пришла поза SLIDING (6/20/15): {:?}",
        p.poses
    );
    assert!(p.saw_sound, "не пришёл звук entity.breeze.slide");

    // Длинный прыжок: цель на виду дальше четырёх блоков.
    let mut waited = 0;
    while waited < 25_000 && !p.saw_jump {
        p.pump(250).await;
        waited += 250;
    }
    if !p.saw_jump {
        for line in [
            "data get entity @e[type=minecraft:breeze,limit=1] Pos",
            "data get entity @s Pos",
            "data get entity @s Rotation",
        ] {
            p.cmd(line).await;
        }
    }
    assert!(
        p.saw_jump,
        "не пришла поза LONG_JUMPING (6/20/6): {:?}",
        p.poses
    );
    // Частицы и свист вихря клиент делает сам по позе (`Breeze.tick`).
    assert_eq!(p.server_particles, 0, "сервер прислал частицы бриза");
    assert!(!p.saw_whirl, "сервер прислал entity.breeze.whirl");
    println!("breeze slide/long-jump poses ok, particles left to the client");
    println!("breeze_slide_probe: ok");
}
