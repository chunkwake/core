//! `Zombie.finalizeSpawn` и курица-наездник: шанс детёныша 5% у `/summon`
//! без NBT, `DATA_BABY_ID` (16) у всех наследников зомби, `IsChickenJockey`
//! в NBT и отсутствие яиц у курицы-наездника.
//!
//! `zombie_finalize_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::HashMap;
use std::time::Duration;

const WAIT_MS: u64 = 180_000;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_add: i32,
    cb_meta: i32,
    cb_sound: i32,
    cb_time: i32,
    zombie_type: i32,
    husk_type: i32,
    drowned_type: i32,
    zombie_villager_type: i32,
    zombified_piglin_type: i32,
    chicken_type: i32,
    item_type: i32,
    egg_sound: i32,
    entities: HashMap<i32, i32>,
    zombie_added: usize,
    zombie_baby: usize,
    zombie_adult: usize,
    baby_meta: HashMap<i32, Option<bool>>,
    chicken_added: usize,
    item_spawned: usize,
    egg_sounds: usize,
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
                let Ok(ty) = r.var_int() else {
                    continue;
                };
                self.entities.insert(entity, ty);
                if ty == self.zombie_type {
                    self.zombie_added += 1;
                } else if ty == self.chicken_type {
                    self.chicken_added += 1;
                } else if ty == self.item_type {
                    self.item_spawned += 1;
                }
                if ty == self.husk_type
                    || ty == self.drowned_type
                    || ty == self.zombie_villager_type
                    || ty == self.zombified_piglin_type
                {
                    self.baby_meta.entry(ty).or_insert(None);
                }
            } else if id == self.cb_meta {
                let Ok(entity) = r.var_int() else {
                    continue;
                };
                let Some(&ty) = self.entities.get(&entity) else {
                    continue;
                };
                let Ok(n) = r.var_int() else {
                    continue;
                };
                for _ in 0..n {
                    let (Ok(idx), Ok(kind)) = (r.var_int(), r.var_int()) else {
                        break;
                    };
                    let ok = match kind {
                        0 => r.u8().is_ok(),
                        1 => r.var_int().is_ok(),
                        3 => r.f32().is_ok(),
                        8 => match r.bool() {
                            Ok(v) => {
                                if idx == 16 {
                                    if ty == self.zombie_type {
                                        if v {
                                            self.zombie_baby += 1;
                                        } else {
                                            self.zombie_adult += 1;
                                        }
                                    } else if let Some(slot) = self.baby_meta.get_mut(&ty) {
                                        *slot = Some(v);
                                    }
                                }
                                true
                            }
                            Err(_) => false,
                        },
                        // Реестровые варианты (корова/курица/волк и т.п.): VarInt.
                        21..=31 | 35..=38 => r.var_int().is_ok(),
                        _ => false,
                    };
                    if !ok {
                        break;
                    }
                }
            } else if id == self.cb_sound {
                if let Ok(sound) = r.var_int()
                    && sound == self.egg_sound
                {
                    self.egg_sounds += 1;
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
        self.cmd_nowait(line).await;
        self.pump(250).await;
    }

    async fn cmd_nowait(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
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
    let cb_meta = cb("set_entity_data");
    let cb_sound = cb("sound");
    let cb_time = cb("set_time");
    let mut c = Client::connect(&a[1], "rider", ids, 777, "26.3")
        .await
        .unwrap();
    c.capture_also = vec![cb_add, cb_meta, cb_sound, cb_time];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_add,
        cb_meta,
        cb_sound,
        cb_time,
        zombie_type: pid("minecraft:entity_type", "minecraft:zombie"),
        husk_type: pid("minecraft:entity_type", "minecraft:husk"),
        drowned_type: pid("minecraft:entity_type", "minecraft:drowned"),
        zombie_villager_type: pid("minecraft:entity_type", "minecraft:zombie_villager"),
        zombified_piglin_type: pid("minecraft:entity_type", "minecraft:zombified_piglin"),
        chicken_type: pid("minecraft:entity_type", "minecraft:chicken"),
        item_type: pid("minecraft:entity_type", "minecraft:item"),
        egg_sound: pid("minecraft:sound_event", "minecraft:entity.chicken.egg") + 1,
        entities: HashMap::new(),
        zombie_added: 0,
        zombie_baby: 0,
        zombie_adult: 0,
        baby_meta: HashMap::new(),
        chicken_added: 0,
        item_spawned: 0,
        egg_sounds: 0,
        game_time: 0,
    };
    p.pump(800).await;
    for line in [
        "difficulty normal",
        "gamemode survival",
        "time set midnight",
        "weather clear",
        "kill @e[type=minecraft:zombie]",
        "kill @e[type=minecraft:husk]",
        "kill @e[type=minecraft:drowned]",
        "kill @e[type=minecraft:zombie_villager]",
        "kill @e[type=minecraft:zombified_piglin]",
        "kill @e[type=minecraft:chicken]",
        "kill @e[type=minecraft:item]",
    ] {
        p.cmd(line).await;
    }
    assert!(
        p.wait_until(60_000, |p| p.game_time > 0).await,
        "нет set_time от сервера"
    );

    // 1) `/summon zombie` без NBT: `finalizeSpawn` -> 5% детёнышей.
    // Одиночные команды быстро обрабатываются: оператор не кикается за спам.
    // Убийство идёт сразу за summon и гарантирует, что зомби не задержатся.
    p.zombie_added = 0;
    p.zombie_baby = 0;
    p.zombie_adult = 0;
    const ZOMBIES: usize = 120;
    for _ in 0..ZOMBIES {
        p.cmd_nowait("summon minecraft:zombie ~ ~ ~").await;
    }
    // `kill` в том же тике не даст трекеру разослать `add_entity`/метаданные,
    // поэтому сначала ждём пакеты, а уже потом убираем зомби.
    let got_added = p.wait_until(30_000, |p| p.zombie_added >= ZOMBIES).await;
    p.cmd_nowait("kill @e[type=minecraft:zombie]").await;
    let got_zombies = got_added
        && p.wait_until(WAIT_MS, |p| {
            p.zombie_baby + p.zombie_adult >= ZOMBIES
        })
        .await;
    assert!(
        got_zombies,
        "не дошли метаданные зомби: added={} adult={} baby={}",
        p.zombie_added, p.zombie_adult, p.zombie_baby
    );
    assert!(
        p.zombie_baby > 0 && p.zombie_adult > 0,
        "finalizeSpawn не дал детёнышей: adult={} baby={}",
        p.zombie_adult,
        p.zombie_baby
    );
    println!(
        "zombie spawn: {} adult, {} baby из {}",
        p.zombie_adult, p.zombie_baby, ZOMBIES
    );
    p.cmd("kill @e[type=minecraft:zombie]").await;

    // 2) `DATA_BABY_ID` (16) синхронизируется у всех наследников Zombie.
    p.baby_meta.clear();
    for (name, ty) in [
        ("minecraft:husk", p.husk_type),
        ("minecraft:drowned", p.drowned_type),
        ("minecraft:zombie_villager", p.zombie_villager_type),
        ("minecraft:zombified_piglin", p.zombified_piglin_type),
    ] {
        p.cmd_nowait(&format!("summon {name} ~ ~ ~ {{IsBaby:1b}}"))
            .await;
        p.baby_meta.entry(ty).or_insert(None);
    }
    let got_baby_meta = p
        .wait_until(WAIT_MS, |p| {
            [
                p.husk_type,
                p.drowned_type,
                p.zombie_villager_type,
                p.zombified_piglin_type,
            ]
            .iter()
            .all(|ty| p.baby_meta.get(ty) == Some(&Some(true)))
        })
        .await;
    assert!(
        got_baby_meta,
        "нет DATA_BABY_ID=true у наследников: {:?}",
        p.baby_meta
    );
    println!("zombie-like baby metadata ok: {:?}", p.baby_meta);
    for name in [
        "minecraft:husk",
        "minecraft:drowned",
        "minecraft:zombie_villager",
        "minecraft:zombified_piglin",
    ] {
        p.cmd(&format!("kill @e[type={name}]")).await;
    }

    // 3) `Chicken.isChickenJockey`: NBT читается, яйца не несутся; после
    // снятия флага через `data merge` яйцо выпадает на следующем тике.
    p.cmd("kill @e[type=minecraft:chicken]").await;
    p.cmd("kill @e[type=minecraft:item]").await;
    p.pump(300).await;
    p.chicken_added = 0;
    p.item_spawned = 0;
    p.egg_sounds = 0;
    p.cmd("summon minecraft:chicken ~ ~ ~ {IsChickenJockey:1b,EggLayTime:1}")
        .await;
    assert!(
        p.wait_until(WAIT_MS, |p| p.chicken_added >= 1).await,
        "курица не появилась"
    );
    // Дожидаемся следующей сверки часов (раз в 20 тиков) уже после призыва.
    let t1 = p.game_time;
    assert!(
        p.wait_until(WAIT_MS, |p| p.game_time > t1).await,
        "тики не дошли после призыва курицы: t1={t1}"
    );
    assert!(
        p.egg_sounds == 0 && p.item_spawned == 0,
        "курица-наездник снесла яйцо: sounds={} items={}",
        p.egg_sounds,
        p.item_spawned
    );
    p.cmd("data merge entity @e[type=minecraft:chicken,limit=1] {IsChickenJockey:0b}")
        .await;
    assert!(
        p.wait_until(30_000, |p| p.egg_sounds > 0 || p.item_spawned > 0)
            .await,
        "после снятия IsChickenJockey яйцо не выпало: sounds={} items={}",
        p.egg_sounds,
        p.item_spawned
    );
    println!(
        "chicken jockey ok: egg sounds={} items={}",
        p.egg_sounds, p.item_spawned
    );
    p.cmd("kill @e[type=minecraft:chicken]").await;
    p.cmd("kill @e[type=minecraft:item]").await;
    println!("zombie_finalize_probe: ok");
}
