//! Золотой одуванчик: заморозка/возобновление роста детёныша, частицы
//! `pause_mob_growth`/`reset_mob_growth`, `AGE_LOCKED` (17) и NBT, расход
//! предмета из выбранной ячейки.
//!
//! `golden_dandelion_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

const WAIT_MS: u64 = 180_000;
/// Слот хотбара 0 в инвентаре игрока (`HOTBAR = 36`).
const HELD_SLOT: i32 = 36;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_interact: i32,
    cb_add: i32,
    cb_particles: i32,
    cb_meta: i32,
    cb_sound: i32,
    cb_slot: i32,
    cb_time: i32,
    cow_type: i32,
    golden_item: i32,
    pause_id: i32,
    reset_id: i32,
    use_sound: i32,
    unuse_sound: i32,
    cow: Option<i32>,
    baby: Option<bool>,
    age_locked: Option<bool>,
    held_count: Option<i32>,
    held_item: Option<i32>,
    pause: usize,
    reset: usize,
    use_sounds: usize,
    unuse_sounds: usize,
    game_time: i64,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.cb_add {
                let Ok(entity) = r.var_int() else {
                    continue;
                };
                if r.bytes(16).is_err() {
                    continue;
                }
                if r.var_int().ok() == Some(self.cow_type) {
                    self.cow = Some(entity);
                }
            } else if id == self.cb_particles {
                if let Ok(particle) = r.var_int() {
                    if particle == self.pause_id {
                        self.pause += 1;
                    } else if particle == self.reset_id {
                        self.reset += 1;
                    }
                }
            } else if id == self.cb_meta {
                let Ok(entity) = r.var_int() else {
                    continue;
                };
                if Some(entity) != self.cow {
                    continue;
                }
                while let Ok(idx) = r.u8() {
                    if idx == 0xff {
                        break;
                    }
                    let Ok(ty) = r.var_int() else {
                        break;
                    };
                    let ok = match ty {
                        0 => r.u8().is_ok(),
                        1 => r.var_int().is_ok(),
                        3 => r.f32().is_ok(),
                        8 => match r.bool() {
                            Ok(v) => {
                                if idx == 16 {
                                    self.baby = Some(v);
                                } else if idx == 17 {
                                    self.age_locked = Some(v);
                                }
                                true
                            }
                            Err(_) => false,
                        },
                        // `CowVariant`/`CowSoundVariant`: Registry-ссылка (VarInt).
                        23 | 24 => r.var_int().is_ok(),
                        _ => false,
                    };
                    if !ok {
                        break;
                    }
                }
            } else if id == self.cb_sound {
                if let Ok(sound) = r.var_int() {
                    if sound == self.use_sound {
                        self.use_sounds += 1;
                    } else if sound == self.unuse_sound {
                        self.unuse_sounds += 1;
                    }
                }
            } else if id == self.cb_slot {
                let Ok(_window) = r.var_int() else {
                    continue;
                };
                let Ok(_state) = r.var_int() else {
                    continue;
                };
                let Ok(slot) = r.u16() else {
                    continue;
                };
                let Ok(count) = r.var_int() else {
                    continue;
                };
                if i32::from(slot) == HELD_SLOT {
                    self.held_count = Some(count);
                    self.held_item = if count > 0 { r.var_int().ok() } else { None };
                }
            } else if id == self.cb_time
                && let Ok(t) = r.i64()
            {
                self.game_time = t;
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            }
        }
        self.drain();
    }

    async fn wait_until(&mut self, ms: u64, mut done: impl FnMut(&Self) -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            self.drain();
            if done(self) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    return done(self);
                }
                Err(_) => return done(self),
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn interact(&mut self, cow: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(cow).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        eprintln!("interact cow={cow}");
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let pid = |reg_name: &str, name: &str| {
        reg[reg_name]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let cb_add = cb("add_entity");
    let cb_particles = cb("level_particles");
    let cb_meta = cb("set_entity_data");
    let cb_sound = cb("sound");
    let cb_slot = cb("container_set_slot");
    let cb_time = cb("set_time");
    let cow_type = pid("minecraft:entity_type", "minecraft:cow");
    let golden_item = pid("minecraft:item", "minecraft:golden_dandelion");
    let mut c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![cb_add, cb_particles, cb_meta, cb_sound, cb_slot, cb_time];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_select: sb("set_carried_item"),
        sb_interact: sb("interact"),
        cb_add,
        cb_particles,
        cb_meta,
        cb_sound,
        cb_slot,
        cb_time,
        cow_type,
        golden_item,
        pause_id: pid("minecraft:particle_type", "minecraft:pause_mob_growth"),
        reset_id: pid("minecraft:particle_type", "minecraft:reset_mob_growth"),
        use_sound: pid(
            "minecraft:sound_event",
            "minecraft:item.golden_dandelion.use",
        ) + 1,
        unuse_sound: pid(
            "minecraft:sound_event",
            "minecraft:item.golden_dandelion.unuse",
        ) + 1,
        cow: None,
        baby: None,
        age_locked: None,
        held_count: None,
        held_item: None,
        pause: 0,
        reset: 0,
        use_sounds: 0,
        unuse_sounds: 0,
        game_time: 0,
    };
    p.pump(1000).await;
    for line in [
        "difficulty peaceful",
        "gamemode survival",
        "effect clear @s",
        "clear @s",
        "give @s minecraft:golden_dandelion 2",
        "give @s minecraft:bucket 1",
        "kill @e[type=minecraft:cow]",
    ] {
        p.cmd(line).await;
    }
    p.select(0).await;
    // Дожидаемся, пока сервер обработает выдачу: слот 0 — 2 золотых одуванчика.
    assert!(
        p.wait_until(WAIT_MS, |p| p.held_count == Some(2)
            && p.held_item == Some(p.golden_item))
            .await,
        "выдача не дошла: count={:?} item={:?}",
        p.held_count,
        p.held_item
    );

    // Существующие коровы убиты; призываем детёныша и ждём его метаданные.
    p.cow = None;
    p.baby = None;
    p.cmd(
        "execute at @s run summon minecraft:cow ~1 ~ ~ {NoAI:1b,Age:-24000,PersistenceRequired:1b}",
    )
    .await;
    assert!(
        p.wait_until(WAIT_MS, |p| p.cow.is_some() && p.baby == Some(true))
            .await,
        "призванная корова не появилась: cow={:?} baby={:?}",
        p.cow,
        p.baby
    );
    let cow = p.cow.unwrap();
    p.pause = 0;
    p.reset = 0;
    p.age_locked = None;
    p.use_sounds = 0;
    p.unuse_sounds = 0;

    // Первое кормление замораживает рост: 40-тиковая анимация даёт 20 частиц
    // `pause_mob_growth`, метаданные 17 = true, звук `use` и расход предмета.
    p.c.confirm_loaded().await.unwrap();
    p.interact(cow).await;
    let frozen = p
        .wait_until(WAIT_MS, |p| {
            p.pause == 20
                && p.age_locked == Some(true)
                && p.held_count == Some(1)
                && p.held_item == Some(p.golden_item)
                && p.use_sounds >= 1
                && p.reset == 0
        })
        .await;
    assert!(
        frozen,
        "нет заморозки: pause={} reset={} age_locked={:?} baby={:?} held={:?}/{:?} use_sounds={} game_time={}",
        p.pause,
        p.reset,
        p.age_locked,
        p.baby,
        p.held_count,
        p.held_item,
        p.use_sounds,
        p.game_time
    );
    println!(
        "frozen: pause={} age_locked={:?} held={:?} use_sounds={} game_time={}",
        p.pause, p.age_locked, p.held_count, p.use_sounds, p.game_time
    );

    // Последняя частица приходит на таймере 2; ждём ещё 40 игровых тиков,
    // чтобы `ageLockParticleTimer` гарантированно дошёл до нуля.
    let ready_at = p.game_time + 40;
    assert!(
        p.wait_until(WAIT_MS, |p| p.game_time >= ready_at).await,
        "тики не дошли до {ready_at}: game_time={}",
        p.game_time
    );

    // Второе кормление возобновляет рост: 20 частиц `reset_mob_growth`,
    // метаданные 17 = false, звук `unuse`, предмет заканчивается.
    p.interact(cow).await;
    let resumed = p
        .wait_until(WAIT_MS, |p| {
            p.reset == 20
                && p.age_locked == Some(false)
                && p.held_count == Some(0)
                && p.held_item.is_none()
                && p.unuse_sounds >= 1
        })
        .await;
    assert!(
        resumed,
        "нет возобновления: pause={} reset={} age_locked={:?} held={:?}/{:?} unuse_sounds={} game_time={}",
        p.pause, p.reset, p.age_locked, p.held_count, p.held_item, p.unuse_sounds, p.game_time
    );
    println!(
        "unlocked: reset={} age_locked={:?} held={:?} unuse_sounds={}",
        p.reset, p.age_locked, p.held_count, p.unuse_sounds
    );
    p.cmd("kill @e[type=minecraft:cow]").await;
    println!("golden_dandelion_probe: ok");
}
