//! Breeze: `BreezeAi.SlideToTargetSink` — поза `SLIDING` (Entity.Pose id 15,
//! `DATA_POSE` индекс 6, сериализатор 20), звук `entity.breeze.slide` и
//! частицы блока под ногами.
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
    cb_particles: i32,
    slide_sound: i32,
    block_particle: i32,
    saw_pose: bool,
    saw_sound: bool,
    saw_particles: bool,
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
                // `entity_meta` с одной позой: entity id, 6, 20, 15, ff.
                if body.windows(3).any(|w| w == [6, 20, 15]) {
                    self.saw_pose = true;
                }
            } else if id == self.cb_sound {
                let mut r = Reader::new(&body);
                if let Ok(sound) = r.var_int() {
                    // `play::sound` пишет id реестра как `sound + 1`.
                    if sound - 1 == self.slide_sound {
                        self.saw_sound = true;
                    }
                }
            } else if id == self.cb_particles {
                let mut r = Reader::new(&body);
                if let Ok(particle) = r.var_int()
                    && particle == self.block_particle
                {
                    self.saw_particles = true;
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
    let slide_sound = registries["minecraft:sound_event"]["entries"]
        ["minecraft:entity.breeze.slide"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let block_particle =
        registries["minecraft:particle_type"]["entries"]["minecraft:block"]["protocol_id"]
            .as_i64()
            .unwrap() as i32;

    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let c = Client::connect(&a[1], "boater", ids, 777, "26.3")
        .await
        .unwrap();
    let cb_meta = cb("set_entity_data");
    let cb_sound = cb("sound");
    let cb_particles = cb("level_particles");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        cb_sound,
        cb_particles,
        slide_sound,
        block_particle,
        saw_pose: false,
        saw_sound: false,
        saw_particles: false,
    };
    p.c.capture_also = vec![cb_meta, cb_sound, cb_particles];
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
            X + 26
        ),
    ] {
        p.cmd(&line).await;
    }

    // У бриза цель в 26 блоках: `MeleeAttackGoal` ведёт его к игроку, на пути
    // включается `SLIDING`; ближе 24 блоков он может начать вдох/выстрел.
    let mut waited = 0;
    while waited < 20_000 && !(p.saw_pose && p.saw_sound && p.saw_particles) {
        p.pump(250).await;
        waited += 250;
    }
    assert!(p.saw_pose, "не пришла поза SLIDING (6/20/15)");
    assert!(p.saw_sound, "не пришёл звук entity.breeze.slide");
    assert!(p.saw_particles, "не пришли частицы блока под ногами");
    println!("breeze slide pose, sound and ground particles ok");
    println!("breeze_slide_probe: ok");
}
