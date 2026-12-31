//! `Enderman` вживую: крик и стойка под взглядом, прыжок от взгляда вблизи,
//! погоня, покой в творческом.
//!
//! `enderman_probe <addr> <packets.json>`; ник `probe` должен быть оператором.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

const FEET: [f64; 3] = [0.5, -60.0, 0.5];

struct Probe {
    c: Client,
    sb_command: i32,
    sb_rot: i32,
    cb_meta: i32,
    cb_event: i32,
    mob: Option<(i32, [f64; 3])>,
    creepy: bool,
    stared: bool,
    jumps: u32,
    path: f64,
    fails: u32,
}

impl Probe {
    fn read(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let Some((mob, _)) = self.mob else { continue };
            if id == self.cb_event {
                // `entity_event`: int id, байт события.
                let hit = body.len() >= 5 && body[..4] == mob.to_be_bytes() && body[4] == 46;
                self.jumps += u32::from(hit);
            } else if id == self.cb_meta {
                // Тройки «индекс, 8 (bool), значение» ищем с хвоста: до 0xFF.
                let mut own = Writer::new();
                own.var_int(mob);
                if !body.starts_with(&own.buf) {
                    continue;
                }
                for f in body[own.buf.len()..].windows(3) {
                    match f {
                        [17, 8, v @ 0..=1] => self.creepy = *v == 1,
                        [18, 8, v @ 0..=1] => self.stared = *v == 1,
                        _ => {}
                    }
                }
            }
        }
    }

    /// Ждать `ms`, каждые 50 мс глядя мобу в глаза или в пол.
    async fn watch(&mut self, ms: u64, stare: bool) {
        for _ in 0..ms / 50 {
            let (mut yaw, mut pitch) = (180.0, 90.0);
            if let Some((_, at)) = self.mob.filter(|_| stare) {
                let d = [
                    at[0] - FEET[0],
                    at[1] + 2.55 - FEET[1] - 1.62,
                    at[2] - FEET[2],
                ];
                yaw = (-d[0]).atan2(d[2]).to_degrees() as f32;
                pitch = -d[1].atan2(d[0].hypot(d[2])).to_degrees() as f32;
            }
            let mut w = Writer::new();
            w.var_int(self.sb_rot).f32(yaw).f32(pitch).u8(1);
            self.c.send_raw(&w.buf).await.unwrap();
            let end = tokio::time::Instant::now() + Duration::from_millis(50);
            while let Ok(event) = tokio::time::timeout_at(end, self.c.next_event()).await {
                match event.expect("соединение") {
                    Event::EntitySpawned { entity_id, pos, .. } => {
                        if self.mob.is_none_or(|m| m.0 == entity_id) {
                            self.mob = Some((entity_id, pos));
                        }
                    }
                    Event::EntityMoved {
                        entity_id, delta, ..
                    } => {
                        if let Some((_, at)) = self.mob.as_mut().filter(|m| m.0 == entity_id) {
                            for i in 0..3 {
                                at[i] += delta[i];
                            }
                            self.path += delta[0].hypot(delta[2]);
                        }
                    }
                    _ => {}
                }
            }
            self.read();
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.sb_command).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.watch(200, false).await;
    }

    async fn summon(&mut self, z: i32) {
        self.cmd("kill @e[type=!player]").await;
        self.watch(1500, false).await;
        (self.mob, self.creepy, self.stared) = (None, false, false);
        self.cmd(&format!("summon enderman 0.5 -60 {z}.5")).await;
        self.watch(500, false).await;
        self.jumps = 0;
        self.path = 0.0;
    }

    fn check(&mut self, what: &str, ok: bool) {
        println!(
            "{} {what}: creepy {} stared {} jumps {} path {:.2} at {:?}",
            if ok { "ok  " } else { "FAIL" },
            self.creepy,
            self.stared,
            self.jumps,
            self.path,
            self.mob.map(|m| m.1)
        );
        self.fails += u32::from(!ok);
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "probe",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![cb("set_entity_data"), cb("entity_event")];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_rot: sb("move_player_rot"),
        cb_meta: cb("set_entity_data"),
        cb_event: cb("entity_event"),
        mob: None,
        creepy: false,
        stared: false,
        jumps: 0,
        path: 0.0,
        fails: 0,
    };
    p.watch(2000, false).await;
    for line in [
        "gamerule spawn_mobs false",
        "time set midnight",
        "weather clear",
        "effect give @s resistance infinite 255 true",
        "effect give @s saturation infinite 1 true",
        "tp @s 0.5 -60 0.5",
        "gamemode creative",
    ] {
        p.cmd(line).await;
    }
    p.summon(10).await;
    p.watch(2500, true).await;
    p.check("творческий: покой", !p.creepy && !p.stared && p.jumps == 0);

    p.cmd("gamemode survival").await;
    p.summon(10).await;
    p.watch(2000, false).await;
    p.check("не смотрим: покой", !p.creepy && !p.stared);
    p.summon(10).await;
    p.watch(1000, true).await;
    p.path = 0.0;
    p.watch(2500, true).await;
    p.check(
        "взгляд: крик и стойка",
        p.creepy && p.stared && p.path < 0.5,
    );
    p.watch(3000, false).await;
    let near = p.mob.is_some_and(|m| m.1[2].hypot(m.1[0]) < 4.0);
    p.check("отвернулись: подошёл", p.creepy && near);
    let before = p.jumps;
    p.watch(1500, true).await;
    p.check("взгляд вплотную: отскок", p.jumps > before);
    // Дальше 16 блоков моб не идёт пешком, а прыгает к цели.
    p.summon(60).await;
    p.watch(1000, true).await;
    p.watch(7000, false).await;
    let near = p.mob.is_some_and(|m| m.1[2].hypot(m.1[0]) < 17.0);
    p.check("вдали: рывок к игроку", p.creepy && p.jumps > 0 && near);
    p.cmd("kill @e[type=!player]").await;
    println!("enderman_probe: fails {}", p.fails);
}
