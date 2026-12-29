//! Крикинги и их сердца.

use super::*;
use crate::play::redstone_signals::creaking_heart_signal;

#[own_unit]
impl PlayPlan {
    /// `CreakingHeartBlockEntity.serverTick`: сердце держит состояние
    /// `dormant`/`active`/`uprooted` (время суток и брёвна по оси) и в
    /// `active` поднимает защитника, если игрок в 32 блоках.
    ///
    /// В ванили у каждого сердца свой `ticker` (`20 + nextInt(5)`); здесь
    /// попытки идут общим шагом 20 тиков, а поиск сердец в 32 блоках вокруг
    /// игроков — раз в 200 тиков (плюс мгновенно по `/setblock`, плагину или
    /// изменению блока).
    pub(super) fn tick_creaking_hearts(&self) {
        if self.active_dim() != crate::play::Dimension::Overworld {
            return;
        }
        self.tick_heart_signals();
        self.tick_heart_emitters();
        let now = self.game_time.load(Ordering::Relaxed);
        let dim = self.active_dim();
        let players: Vec<[f64; 3]> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| p.pos)
                .collect()
        };
        if players.is_empty() {
            return;
        }
        let scan = {
            let last = self.sim().creaking_scan.lock().unwrap();
            *last == 0 || now - *last >= 200
        };
        if scan {
            *self.sim().creaking_scan.lock().unwrap() = now;
            let mut found = Vec::new();
            self.with_world(|w| {
                let mut seen = std::collections::HashSet::new();
                let min_y = self.min_y();
                let is_heart = |s: u32| self.state_name(s) == "minecraft:creaking_heart";
                for player in &players {
                    let base = [
                        player[0].floor() as i32,
                        player[1].floor() as i32,
                        player[2].floor() as i32,
                    ];
                    let (x0, x1) = (base[0] - 32, base[0] + 32);
                    let (y0, y1) = (base[1] - 32, base[1] + 32);
                    let (z0, z1) = (base[2] - 32, base[2] + 32);
                    for cx in (x0 >> 4)..=(x1 >> 4) {
                        for cz in (z0 >> 4)..=(z1 >> 4) {
                            let column = match w.columns.get(&(cx, cz)) {
                                Some((column, _)) => column,
                                None if w.flat => w.template,
                                None => continue,
                            };
                            for (sy, section) in column.sections.iter().enumerate() {
                                let base_y = min_y + sy as i32 * 16;
                                if base_y + 15 < y0 || base_y > y1 {
                                    continue;
                                }
                                // Секции без сердца в палитре пропускаются целиком:
                                // плоский мир в ясную погоду не сканирует 274 тыс. клеток.
                                if !section.any_state(is_heart) {
                                    continue;
                                }
                                for ly in 0..16 {
                                    let y = base_y + ly as i32;
                                    if y < y0 || y > y1 {
                                        continue;
                                    }
                                    for lz in 0..16 {
                                        let z = cz * 16 + lz as i32;
                                        if z < z0 || z > z1 {
                                            continue;
                                        }
                                        for lx in 0..16 {
                                            let x = cx * 16 + lx as i32;
                                            if x < x0 || x > x1 {
                                                continue;
                                            }
                                            if is_heart(section.get(ly * 256 + lz * 16 + lx)) {
                                                let p = [x, y, z];
                                                if seen.insert(p) {
                                                    found.push(p);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            });
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            hearts.retain(|h, _| {
                let hp = [
                    f64::from(h[0]) + 0.5,
                    f64::from(h[1]) + 0.5,
                    f64::from(h[2]) + 0.5,
                ];
                players.iter().any(|p| mb::dist2(hp, *p) <= 64.0 * 64.0)
            });
            for h in found {
                hearts
                    .entry(h)
                    .or_insert(now + mb::creaking_heart_interval(rand::random()));
            }
        }
        // `CreakingHeartBlockEntity.serverTick`: у каждого сердца свой
        // `ticker` (`20 + nextInt(5)`); на нуле — попытка поднять защитника.
        let hearts: Vec<[i32; 3]> = {
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            let mut due = Vec::new();
            for (&h, next) in hearts.iter_mut() {
                if now < *next {
                    continue;
                }
                *next = now + mb::creaking_heart_interval(rand::random());
                let hp = [
                    f64::from(h[0]) + 0.5,
                    f64::from(h[1]) + 0.5,
                    f64::from(h[2]) + 0.5,
                ];
                if players.iter().any(|p| mb::dist2(hp, *p) <= 32.0 * 32.0) {
                    due.push(h);
                }
            }
            due
        };
        if hearts.is_empty() {
            return;
        }
        // `gameplay/creaking_active` таймлайна `day`: 12600..23401 — ночь.
        let awake = crate::plants::eyeblossom_open_at(self.day_time.load(Ordering::Relaxed));
        let spawning =
            self.difficulty() != Difficulty::Peaceful && self.vars.flag("spawn_monsters");
        // Защитник: `(id, дом, позиция, persistenceRequired)`. Днём или
        // дальше 34 блоков от сердца `removeProtector(null)` рассыпает его.
        let protectors: Vec<(i32, [i32; 3], [f64; 3], bool)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter(|(_, e)| e.mob.species == Species::Creaking && e.mob.alive())
                .filter_map(|(&id, e)| {
                    e.mob
                        .creaking_home
                        .map(|home| (id, home, e.mob.pos, e.mob.persistent))
                })
                .collect()
        };
        let protector_homes: std::collections::HashSet<[i32; 3]> =
            protectors.iter().map(|p| p.1).collect();
        let mut updates = Vec::new();
        let mut spawns = Vec::new();
        let mut gone = Vec::new();
        self.with_world(|w| {
            let logs_tag = self.survival.block_tags.get("minecraft:pale_oak_logs");
            let air = |q: [i32; 3]| {
                w.block(q)
                    .is_some_and(|s| self.state_name(s).ends_with(":air"))
            };
            let solid = |q: [i32; 3]| {
                w.block(q).is_some_and(|s| {
                    self.survival.placement.sturdy(s, 1) && !self.state_name(s).ends_with("_leaves")
                })
            };
            for heart in hearts {
                let Some(state) = w.block(heart) else {
                    continue;
                };
                if self.state_name(state) != "minecraft:creaking_heart" {
                    gone.push(heart);
                    continue;
                }
                // `CreakingHeartBlock.hasRequiredLogs`: соседи по оси — брёвна
                // из `#minecraft:pale_oak_logs` с той же осью.
                let logs = match self.survival.placement.prop(state, "axis") {
                    Some(axis) => {
                        let dirs: [[i32; 3]; 2] = match axis {
                            "x" => [[-1, 0, 0], [1, 0, 0]],
                            "y" => [[0, -1, 0], [0, 1, 0]],
                            _ => [[0, 0, -1], [0, 0, 1]],
                        };
                        dirs.iter().all(|o| {
                            let q = [heart[0] + o[0], heart[1] + o[1], heart[2] + o[2]];
                            w.block(q).is_some_and(|s| {
                                logs_tag.is_some_and(|t| t.contains(self.state_name(s)))
                                    && self.survival.placement.prop(s, "axis") == Some(axis)
                            })
                        })
                    }
                    None => false,
                };
                let protected = protector_homes.contains(&heart);
                let desired = mb::creaking_heart_state(logs, protected, awake);
                if self.survival.placement.prop(state, "creaking_heart_state") != Some(desired)
                    && let Some(next) =
                        self.survival
                            .placement
                            .with_prop(state, "creaking_heart_state", desired)
                {
                    updates.push((heart, next));
                }
                if !awake || !spawning || protected || !logs {
                    continue;
                }
                // `SpawnUtil.trySpawnMob`: 5 попыток, ±16 XZ, ±8 Y,
                // `ON_TOP_OF_COLLIDER_NO_LEAVES`.
                'spot: for _ in 0..5 {
                    let dx = rand::random::<i32>().rem_euclid(33) - 16;
                    let dy = rand::random::<i32>().rem_euclid(17) - 8;
                    let dz = rand::random::<i32>().rem_euclid(33) - 16;
                    let x = heart[0] + dx;
                    let y = heart[1] + dy;
                    let z = heart[2] + dz;
                    if air([x, y, z]) && air([x, y + 1, z]) && solid([x, y - 1, z]) {
                        spawns.push((
                            [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                            heart,
                        ));
                        break 'spot;
                    }
                }
            }
        });
        if !gone.is_empty() {
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            for heart in gone {
                hearts.remove(&heart);
            }
        }
        for (pos, state) in updates {
            self.set_block(pos, state);
        }
        let mut tears = Vec::new();
        for &(id, home, pos, persistent) in &protectors {
            let at = [
                f64::from(home[0]) + 0.5,
                f64::from(home[1]) + 0.5,
                f64::from(home[2]) + 0.5,
            ];
            if (!awake && !persistent) || mb::dist2(pos, at) > 34.0 * 34.0 {
                tears.push(id);
            }
        }
        let mut tear_sounds = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for id in tears {
                if let Some(e) = mobs.get_mut(&id)
                    && e.mob.creaking_tearing == 0
                {
                    e.mob.creaking_tearing = 100;
                    tear_sounds.push(e.mob.pos);
                }
            }
        }
        for pos in tear_sounds {
            self.play_sound(
                None,
                "minecraft:entity.creaking.death",
                crate::sounds::HOSTILE,
                pos,
                1.0,
                1.0,
            );
        }
        for (pos, heart) in spawns {
            if self
                .spawn_mob_with(Species::Creaking, pos, 0.0, false, Some("SPAWNER"), |m| {
                    m.creaking_home = Some(heart)
                })
                .is_some()
            {
                self.play_sound(
                    None,
                    "minecraft:entity.creaking.spawn",
                    crate::sounds::HOSTILE,
                    pos,
                    1.0,
                    1.0,
                );
                self.block_sound(
                    None,
                    "minecraft:block.creaking_heart.spawn",
                    heart,
                    1.0,
                    1.0,
                );
            }
        }
    }

    /// `Creaking.hurtServer` с сердцем: крикун отмахивается, а удар игрока
    /// заставляет сердце выделить смолу.
    pub(super) fn creaking_struck(&self, id: i32, by: Option<u128>) {
        let Some((home, pos, center, sound, volume)) = ({
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).and_then(|e| {
                let m = &e.mob;
                let center = [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]];
                let home = m.creaking_home?;
                Some((home, m.pos, center, m.sound("hurt"), m.volume()))
            })
        }) else {
            return;
        };
        self.hub.send_about(
            id,
            chunkwake_protocol::inventory::entity_event(self.ids.entity_event, id, 66),
        );
        self.emit_vibration(pos, "minecraft:entity_action");
        let Some(state) = self
            .block(home)
            .filter(|&s| self.state_name(s) == "minecraft:creaking_heart")
        else {
            return;
        };
        let pitch = crate::sounds::pitch_voice(false);
        self.play_sound(None, &sound, crate::sounds::HOSTILE, pos, volume, pitch);
        let player = by.is_some_and(|by| {
            let players = self.hub.players.lock().unwrap();
            players.contains_key(&Uuid::from_u128(by))
        });
        if !player
            || self
                .sim()
                .creaking_emitters
                .lock()
                .unwrap()
                .contains_key(&home)
        {
            return;
        }
        // `CreakingHeartBlockEntity.creakingHurt`.
        self.heart_trail(home, center, 20, false);
        if self.survival.placement.prop(state, "creaking_heart_state") == Some("awake") {
            for _ in 0..2 + rand::random::<u32>() % 2 {
                if let Some(at) = self.spread_resin(home) {
                    self.block_sound(None, "minecraft:block.resin.place", at, 1.0, 1.0);
                    let at = at.map(|v| f64::from(v) + 0.5);
                    self.emit_vibration(at, "minecraft:block_place");
                }
            }
        }
        self.sim()
            .creaking_emitters
            .lock()
            .unwrap()
            .insert(home, (100, center));
    }

    /// `CreakingHeartBlockEntity.serverTick`: чем дальше крикун от сердца, тем
    /// слабее сигнал компаратору.
    fn tick_heart_signals(&self) {
        if self.sim().creaking_hearts.lock().unwrap().is_empty()
            && self.sim().creaking_signals.lock().unwrap().is_empty()
        {
            return;
        }
        let now: FastMap<[i32; 3], i32> = {
            let mobs = self.sim().mobs.lock().unwrap();
            let bound = mobs.values().map(|e| &e.mob).filter(|m| m.alive());
            bound
                .filter(|m| m.species == Species::Creaking)
                .filter_map(|m| {
                    let heart = m.creaking_home?;
                    let [x, y, z] = heart.map(f64::from);
                    let away = mb::dist2(m.pos, [x + 0.5, y, z + 0.5]).sqrt();
                    Some((heart, creaking_heart_signal(Some(away))))
                })
                .collect()
        };
        let old = {
            let mut signals = self.sim().creaking_signals.lock().unwrap();
            std::mem::replace(&mut *signals, now.clone())
        };
        let of = |map: &FastMap<[i32; 3], i32>, heart| map.get(heart).copied().unwrap_or(0);
        for heart in now
            .keys()
            .chain(old.keys().filter(|h| !now.contains_key(*h)))
        {
            if of(&now, heart) != of(&old, heart) {
                self.contents_changed(*heart);
            }
        }
    }

    /// Пять секунд после удара между сердцем и крикуном тянется след, а стон
    /// сердца уходит от крикуна к сердцу.
    fn tick_heart_emitters(&self) {
        let due: Vec<([i32; 3], i32, [f64; 3])> = {
            let mut emitters = self.sim().creaking_emitters.lock().unwrap();
            if emitters.is_empty() {
                return;
            }
            let due = emitters.iter().map(|(&h, &(left, at))| (h, left, at));
            let due = due.collect();
            emitters.retain(|_, (left, _)| {
                *left -= 1;
                *left > 0
            });
            due
        };
        for (heart, left, mut target) in due {
            let stands = self.block(heart);
            if !stands.is_some_and(|s| self.state_name(s) == "minecraft:creaking_heart") {
                self.sim().creaking_emitters.lock().unwrap().remove(&heart);
                continue;
            }
            let live = {
                let mobs = self.sim().mobs.lock().unwrap();
                let mut all = mobs.values().map(|e| &e.mob);
                all.find(|m| m.creaking_home == Some(heart) && m.alive())
                    .map(|m| [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]])
            };
            if let Some(at) = live {
                target = at;
                if left > 50 {
                    self.heart_trail(heart, at, 1, true);
                    self.heart_trail(heart, at, 1, false);
                }
            }
            if left % 10 == 0 {
                let part = 0.2 + 0.8 * f64::from(100 - left) / 100.0;
                let heart = heart.map(|v| f64::from(v) + 0.5);
                let at: [i32; 3] = std::array::from_fn(|i| {
                    ((heart[i] - target[i]) * part + target[i]).floor() as i32
                });
                let volume = left as f32 / 200.0 + 0.5;
                self.block_sound(None, "minecraft:block.creaking_heart.hurt", at, volume, 1.0);
            }
        }
    }

    /// `CreakingHeartBlockEntity.emitParticles`: `center` — середина крикуна.
    fn heart_trail(&self, heart: [i32; 3], center: [f64; 3], count: usize, back: bool) {
        let Some(trail) = self.particle_id("minecraft:trail") else {
            return;
        };
        let color = if back { 16_545_810 } else { 6_250_335 };
        let (w, h) = Species::Creaking.size();
        let size = [w, h, w];
        for _ in 0..count {
            let body: [f64; 3] =
                std::array::from_fn(|i| center[i] + (rand::random::<f64>() - 0.5) * size[i]);
            let block = heart.map(|v| f64::from(v) + rand::random::<f64>());
            let (from, to) = if back { (block, body) } else { (body, block) };
            let ticks = 10 + (rand::random::<u32>() % 40) as i32;
            let id = self.ids.level_particles;
            self.hub
                .send(None, play::trail(id, trail, from, to, color, ticks));
        }
    }

    /// `CreakingHeartBlockEntity.spreadResin`: ком смолы на свободной грани
    /// бревна бледного дуба не дальше двух блоков от сердца.
    fn spread_resin(&self, heart: [i32; 3]) -> Option<[i32; 3]> {
        const FACES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
        let shuffled = || {
            let mut order = [0usize, 1, 2, 3, 4, 5];
            for i in (1..6).rev() {
                order.swap(i, rand::random::<u32>() as usize % (i + 1));
            }
            order
        };
        let pl = &self.survival.placement;
        let log = |p: [i32; 3]| {
            let tag = self.survival.block_tags.get("minecraft:pale_oak_logs");
            self.block(p)
                .is_some_and(|s| tag.is_some_and(|t| t.contains(self.state_name(s))))
        };
        let step = |p, dir: usize| crate::redstone::place(p, dir, 1);
        let mut queue = std::collections::VecDeque::from([(heart, 0)]);
        let mut seen = std::collections::HashSet::from([heart]);
        let mut visited = 0;
        while let Some((at, depth)) = queue.pop_front() {
            if log(at) {
                for dir in shuffled() {
                    let next = step(at, dir);
                    let Some(was) = self.block(next) else {
                        continue;
                    };
                    let name = self.state_name(was);
                    let fluid = crate::fluids::state_fluid(pl, was);
                    let mut clump = if name == "minecraft:resin_clump" {
                        was
                    } else if chunkwake_world::has_flag(was, chunkwake_world::flags::AIR) {
                        pl.default_state("minecraft:resin_clump")?
                    } else if name == "minecraft:water" && fluid.is_some_and(|f| f.source) {
                        let dry = pl.default_state("minecraft:resin_clump")?;
                        pl.with_prop(dry, "waterlogged", "true")?
                    } else {
                        continue;
                    };
                    let face = FACES[dir ^ 1];
                    if pl.prop(clump, face) == Some("true") {
                        continue;
                    }
                    clump = pl.with_prop(clump, face, "true")?;
                    self.set_block(next, clump);
                    return Some(next);
                }
            }
            visited += 1;
            if visited >= 64 {
                break;
            }
            if depth < 2 {
                for dir in shuffled() {
                    let next = step(at, dir);
                    if log(next) && seen.insert(next) {
                        queue.push_back((next, depth + 1));
                    }
                }
            }
        }
        None
    }
}
