//! `gameEvent` (`GameEventDispatcher`, `GameEventListenerRegistry`): вибрации
//! идут к скалк-сенсорам по секциям 16×16×16 с задержкой `distance` тиков,
//! затеняются блоками `#minecraft:occludes_vibration_signals` (шерсть) и
//! рисуют частицу `minecraft:vibration` от источника к сенсору.
//!
//! За тик сенсор обрабатывает только ближайшую вибрацию, а пока к нему летит
//! сигнал, новые не принимаются (как в ванили: «other vibrations cannot be
//! detected when a signal is already travelling»).

use super::*;
use crate::mobs::{POSE_ROARING, Species};
use chunkwake_protocol::Writer;
use std::collections::HashMap;

/// Ключ слушателя вибраций: блок скалка или сущность (страж).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum VibrationSensor {
    Block([i32; 3]),
    Entity(i32),
}

/// Ожидающая доставки вибрация (запись `GameEventListenerRegistry`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingVibration {
    /// Тик доставки: `game_time + distance` (1 тик на блок).
    pub at: i64,
    pub sensor: VibrationSensor,
    /// Позиция слушателя (центр блока или глаза стража).
    pub sensor_pos: [f64; 3],
    pub origin: [f64; 3],
    pub frequency: i32,
    /// `GameEvent.Context.sourceEntity` (UUID).
    pub source: Option<u128>,
    /// Владелец снаряда (`VibrationInfo.getProjectileOwner`).
    pub projectile_owner: Option<u128>,
}

/// За тик сенсор получает только ближайшую из созревших вибраций.
fn pick_nearest(due: Vec<PendingVibration>) -> Vec<PendingVibration> {
    let mut best: HashMap<VibrationSensor, PendingVibration> = HashMap::new();
    for v in due {
        let d = (v.sensor_pos[0] - v.origin[0]).powi(2)
            + (v.sensor_pos[1] - v.origin[1]).powi(2)
            + (v.sensor_pos[2] - v.origin[2]).powi(2);
        match best.get(&v.sensor) {
            Some(old) => {
                let od = (old.sensor_pos[0] - old.origin[0]).powi(2)
                    + (old.sensor_pos[1] - old.origin[1]).powi(2)
                    + (old.sensor_pos[2] - old.origin[2]).powi(2);
                if d < od {
                    best.insert(v.sensor, v);
                }
            }
            None => {
                best.insert(v.sensor, v);
            }
        }
    }
    best.into_values().collect()
}

/// `LivingEntity.getVoicePitch`: `1.0 + (random - random) * 0.2`.
fn voice_pitch() -> f32 {
    1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2
}

/// `#ignore_vibrations_sneaking`.
fn quiet_when_sneaking(event: &str) -> bool {
    matches!(
        event,
        "minecraft:hit_ground"
            | "minecraft:projectile_shoot"
            | "minecraft:step"
            | "minecraft:swim"
            | "minecraft:item_interact_start"
            | "minecraft:item_interact_finish"
    )
}

/// Центр блока.
fn center(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ]
}

#[own_unit]
impl PlayPlan {
    /// Сенсоры секций вокруг точки. Есть ли они в секции, столбец помнит сам
    /// (`Mark::Sculk`), поэтому пустые места ничего не стоят; клетки занятых
    /// секций запоминаются до первой правки (`after_block_change`).
    fn sensors_around(&self, origin: [f64; 3], range: i32) -> Vec<[i32; 3]> {
        let min = origin.map(|v| (v.floor() as i32 - range).div_euclid(16));
        let max = origin.map(|v| (v.floor() as i32 + range).div_euclid(16));
        let sculk = |state: u32| {
            let name = self.state_name(state);
            crate::redstone::is_sculk_sensor(name) || crate::redstone::is_sculk_shrieker(name)
        };
        self.with_world(|w| {
            let mut out = Vec::new();
            let floor = self.min_y().div_euclid(16);
            for sx in min[0]..=max[0] {
                for sz in min[2]..=max[2] {
                    let Some(column) = w.column(sx, sz) else {
                        continue;
                    };
                    for i in column.sections_with(chunkwake_world::Mark::Sculk, sculk) {
                        let sy = i as i32 + floor;
                        if !(min[1]..=max[1]).contains(&sy) {
                            continue;
                        }
                        let mut known = self.sim().sculk_sections.lock().unwrap();
                        let cells = known.entry([sx, sy, sz]).or_insert_with(|| {
                            (0..4096)
                                .map(|c| {
                                    [
                                        sx * 16 + (c & 15),
                                        sy * 16 + (c >> 8),
                                        sz * 16 + (c >> 4 & 15),
                                    ]
                                })
                                .filter(|&at| w.block(at).is_some_and(sculk))
                                .collect()
                        });
                        out.extend_from_slice(cells);
                    }
                }
            }
            out
        })
    }

    /// Шаги мобов за тик. Их сотни, а слушателей обычно нет: сначала
    /// проверка, есть ли рядом сенсор или страж.
    pub(super) fn emit_treads(&self, treads: &[([f64; 3], &str, u128)]) {
        if treads.is_empty() {
            return;
        }
        let wardens: Vec<[f64; 3]> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .filter(|e| e.mob.species == Species::Warden)
                .map(|e| e.mob.eye())
                .collect()
        };
        let asked = self.wants(Event::GenericGame);
        for &(pos, event, who) in treads {
            if asked
                || wardens.iter().any(|&w| in_range(pos, w, 16))
                || !self
                    .sensors_around(pos, crate::redstone::SCULK_LISTENER_RANGE)
                    .is_empty()
            {
                self.dispatch_vibration(pos, event, Some(who), None);
            }
        }
    }

    /// Есть ли между источником и сенсором блок `#occludes_vibration_signals`.
    fn vibration_occluded(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let Some(tag) = self
            .survival
            .block_tags
            .get("minecraft:occludes_vibration_signals")
        else {
            return false;
        };
        let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        if len <= 0.0 {
            return false;
        }
        let steps = (len / 0.25).ceil() as i32;
        // Первый блок (источник) пропускаем: вибрация рождается внутри него.
        for i in 1..steps {
            let t = f64::from(i) / f64::from(steps);
            let p = [
                (from[0] + delta[0] * t).floor() as i32,
                (from[1] + delta[1] * t).floor() as i32,
                (from[2] + delta[2] * t).floor() as i32,
            ];
            if self
                .block(p)
                .is_some_and(|s| tag.contains(self.state_name(s)))
            {
                return true;
            }
        }
        false
    }

    /// Частица `minecraft:vibration`: источник → сенсор за `ticks` тиков.
    fn vibration_particle(&self, from: [f64; 3], sensor: [i32; 3], ticks: i32) {
        let Some(&particle) = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:vibration")
        else {
            return;
        };
        let mut body = Writer::new();
        // `PositionSource`: тип 0 — блок, затем упакованная позиция.
        body.var_int(0)
            .i64(chunkwake_protocol::play::pack_block_pos(sensor))
            .var_int(ticks);
        self.hub.send(
            None,
            chunkwake_protocol::play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                from,
                [0.0; 3],
                0.0,
                1,
            ),
        );
    }

    /// Частица `minecraft:vibration` для сущности-слушателя
    /// (`EntityPositionSource`: id сущности и смещение глаз).
    fn vibration_particle_entity(&self, from: [f64; 3], entity_id: i32, y_offset: f32, ticks: i32) {
        let Some(&particle) = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:vibration")
        else {
            return;
        };
        let mut body = Writer::new();
        body.var_int(1)
            .var_int(entity_id)
            .f32(y_offset)
            .var_int(ticks);
        self.hub.send(
            None,
            chunkwake_protocol::play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                from,
                [0.0; 3],
                0.0,
                1,
            ),
        );
    }

    /// `Level.gameEvent`: разослать событие слушателям. События без частоты
    /// (например `jukebox_play`/`jukebox_stop_play`) скалк-сенсоры не слышат.
    pub(super) fn emit_game_event(&self, origin: [f64; 3], event: &str) {
        self.dispatch_vibration(origin, event, None, None);
    }

    /// `canReceiveVibration` сенсора и крикуна: занятый не слышит, крикун
    /// отзывается только на щелчок сенсора, до которого дошёл игрок.
    fn sculk_listens(&self, state: u32, clicking: bool, player: bool) -> bool {
        let pl = &self.survival.placement;
        if crate::redstone::is_sculk_shrieker(self.state_name(state)) {
            return clicking && player && pl.prop(state, "shrieking") != Some("true");
        }
        !clicking && pl.prop(state, "sculk_sensor_phase") == Some("inactive")
    }

    /// `GameEventDispatcher.post`: разложить вибрацию по секциям-регистраторам.
    pub(super) fn dispatch_vibration(
        &self,
        origin: [f64; 3],
        event: &str,
        source: Option<u128>,
        projectile_owner: Option<u128>,
    ) {
        let at_block = || {
            super::world_events::xyz([
                origin[0].floor() as i32,
                origin[1].floor() as i32,
                origin[2].floor() as i32,
            ])
        };
        if self.wants(Event::GenericGame)
            && self.world_cancelled(Event::GenericGame, || {
                format!("{} {event} 16 -", at_block())
            })
        {
            return;
        }
        let frequency = crate::redstone::vibration_frequency(event);
        // Щелчок сенсора и крик слышат не все: первый — крикуны и хранитель,
        // второй — только хранитель.
        let clicking = event == "minecraft:sculk_sensor_tendrils_clicking";
        let shriek = event == "minecraft:shriek";
        if frequency == 0 && !clicking && !shriek {
            return;
        }
        let range = crate::redstone::SCULK_LISTENER_RANGE;
        // `VibrationSystem.User.isValidVibration`: наблюдателя не слышно, а
        // крадущийся не шумит шагами, прыжками и предметами.
        if let Some(who) = source.map(Uuid::from_u128) {
            let (mode, sneaking) = self
                .live
                .lock()
                .unwrap()
                .get(&who)
                .map_or((0, false), |l| (l.game_mode, l.sneaking));
            if mode == 3 {
                return;
            }
            if sneaking && quiet_when_sneaking(event) {
                let heard = |s: &[i32; 3]| {
                    in_range(origin, center(*s), range)
                        && self
                            .block(*s)
                            .is_some_and(|s| crate::redstone::is_sculk_sensor(self.state_name(s)))
                };
                if self.sensors_around(origin, range).iter().any(heard) {
                    self.advancement_trigger(who, "minecraft:avoid_vibration", None);
                }
                return;
            }
        }
        let now = self.game_time.load(Ordering::Relaxed);
        // Слушатели-стражи (`Warden.VibrationUser`, радиус 16): снимок до
        // блокировки очереди, чтобы не держать замок мобов под замком вибраций.
        // `Warden.canReceiveVibration`: на творческого, наблюдателя и другого
        // стража он не отзывается вовсе.
        let mut wardens: Vec<(i32, [f64; 3], f32)> = if crate::mobs::Mob::warden_can_listen(event) {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter_map(|(&id, e)| {
                    let m = &e.mob;
                    (m.species == Species::Warden
                        && m.alive()
                        && !m.no_ai
                        && !m.warden_burrowed()
                        && m.warden_vibration_cooldown == 0)
                        .then(|| (id, m.eye(), m.eye_height() as f32))
                })
                .collect()
        } else {
            Vec::new()
        };
        wardens.retain(|w| in_range(origin, w.1, 16));
        if !wardens.is_empty()
            && let Some(who) = source
            && matches!(self.warden_entity_info(who), Some((_, false)))
        {
            wardens.clear();
        }
        let mut sensors = if shriek {
            Vec::new()
        } else {
            self.sensors_around(origin, range)
        };
        if !sensors.is_empty() {
            let player = clicking && self.noise_player(source, projectile_owner).is_some();
            let own = matches!(event, "minecraft:block_destroy" | "minecraft:block_place");
            let own = own.then(|| origin.map(|v| v.floor() as i32));
            sensors.retain(|&at| {
                self.block(at)
                    .is_some_and(|s| self.sculk_listens(s, clicking, player))
                    && own != Some(at)
            });
        }
        let mut add = Vec::new();
        {
            let queue = self.sim().vibrations.lock().unwrap();
            for sensor in sensors {
                let at = center(sensor);
                let dx = at[0] - origin[0];
                let dy = at[1] - origin[1];
                let dz = at[2] - origin[2];
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                if !in_range(origin, at, range) {
                    continue;
                }
                if self.vibration_occluded(origin, at) {
                    continue;
                }
                // Сигнал уже летит к этому сенсору.
                let key = VibrationSensor::Block(sensor);
                if queue.iter().any(|v| v.sensor == key) {
                    continue;
                }
                let ticks = travel_ticks(dist);
                add.push(PendingVibration {
                    at: now + i64::from(ticks.max(1)),
                    sensor: key,
                    sensor_pos: at,
                    origin,
                    frequency,
                    source,
                    projectile_owner,
                });
                self.vibration_particle(origin, sensor, ticks);
            }
            for (id, eye, eye_height) in wardens {
                let key = VibrationSensor::Entity(id);
                if queue.iter().any(|v| v.sensor == key)
                    || add.iter().any(|v: &PendingVibration| v.sensor == key)
                {
                    continue;
                }
                let dx = eye[0] - origin[0];
                let dy = eye[1] - origin[1];
                let dz = eye[2] - origin[2];
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                if !in_range(origin, eye, 16) {
                    continue;
                }
                if self.vibration_occluded(origin, eye) {
                    continue;
                }
                let ticks = travel_ticks(dist);
                add.push(PendingVibration {
                    at: now + i64::from(ticks.max(1)),
                    sensor: key,
                    sensor_pos: eye,
                    origin,
                    frequency,
                    source,
                    projectile_owner,
                });
                self.vibration_particle_entity(origin, id, eye_height, ticks);
            }
        }
        // `BlockReceiveGameEvent`: уже вне замка очереди.
        if !add.is_empty() && self.wants(Event::BlockReceiveGame) {
            add.retain(|v| match v.sensor {
                VibrationSensor::Block(sensor) => !self
                    .world_cancelled(Event::BlockReceiveGame, || {
                        format!("{} {event} -", super::world_events::xyz(sensor))
                    }),
                _ => true,
            });
        }
        if !add.is_empty() {
            self.sim().vibrations.lock().unwrap().extend(add);
        }
    }

    /// `Warden.VibrationUser.onReceiveVibration`: клики усиков (событие 61),
    /// рост злости и звук слушания.
    fn warden_hear_vibration(
        &self,
        id: i32,
        origin: [f64; 3],
        source: Option<u128>,
        projectile_owner: Option<u128>,
    ) {
        let _ = origin;
        let src_info = source.and_then(|u| self.warden_entity_info(u));
        let owner_info = projectile_owner.and_then(|u| self.warden_entity_info(u));
        let out_pos;
        let mut listening = None;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return;
            };
            let m = &mut e.mob;
            if m.species != Species::Warden
                || !m.alive()
                || m.no_ai
                || m.warden_vibration_cooldown > 0
            {
                return;
            }
            m.warden_vibration_cooldown = 40;
            m.warden_stay();
            let pos = m.pos;
            let mut play_listening = false;
            if let Some(owner) = projectile_owner
                && let Some((po_pos, po_ok)) = owner_info
            {
                if crate::mobs::dist2(pos, po_pos) <= 30.0 * 30.0 && po_ok {
                    let amount = if m.warden_recent_projectile > 0 {
                        35
                    } else {
                        10
                    };
                    m.warden_increase_anger(owner, amount);
                    play_listening = true;
                }
                m.warden_recent_projectile = 100;
            } else if let Some(src) = source
                && let Some((_, true)) = src_info
            {
                m.warden_increase_anger(src, 35);
                play_listening = true;
            }
            let level = m.warden_anger_level_now();
            out_pos = Some(pos);
            if play_listening && m.pose != POSE_ROARING {
                listening = Some((level, pos));
            }
        }
        if let Some(pos) = out_pos {
            self.hub.send_about(
                id,
                chunkwake_protocol::inventory::entity_event(self.ids.entity_event, id, 61),
            );
            self.play_sound(
                None,
                "minecraft:entity.warden.tendril_clicks",
                crate::sounds::HOSTILE,
                pos,
                5.0,
                voice_pitch(),
            );
        }
        if let Some((level, pos)) = listening {
            let name = if level == 0 {
                "minecraft:entity.warden.listening"
            } else {
                "minecraft:entity.warden.listening_angry"
            };
            self.play_sound(None, name, crate::sounds::HOSTILE, pos, 10.0, voice_pitch());
        }
    }

    /// Позиция и `Warden.canTargetEntity` для UUID среди игроков и мобов.
    fn warden_entity_info(&self, uuid: u128) -> Option<([f64; 3], bool)> {
        {
            let live = self.live.lock().unwrap();
            let players = self.hub.players.lock().unwrap();
            if let Some(p) = players.values().find(|p| p.entry.uuid.as_u128() == uuid) {
                let targetable = live
                    .get(&p.entry.uuid)
                    .is_none_or(|l| matches!(l.game_mode, 0 | 2));
                return Some((p.pos, targetable));
            }
        }
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.values().find_map(|e| {
            (e.mob.uuid == uuid).then(|| {
                (
                    e.mob.pos,
                    e.mob.alive() && !matches!(e.mob.species, Species::Warden),
                )
            })
        })
    }

    /// Тик вибраций: доставить созревшие и выбрать ближайшую на сенсор.
    pub(super) fn tick_vibrations(&self) {
        let now = self.game_time.load(Ordering::Relaxed);
        let due: Vec<PendingVibration> = {
            let mut queue = self.sim().vibrations.lock().unwrap();
            if queue.is_empty() {
                return;
            }
            let mut due = Vec::new();
            let mut rest = Vec::with_capacity(queue.len());
            for v in queue.drain(..) {
                if v.at <= now {
                    due.push(v);
                } else {
                    rest.push(v);
                }
            }
            *queue = rest;
            due
        };
        if due.is_empty() {
            return;
        }
        for v in pick_nearest(due) {
            match v.sensor {
                VibrationSensor::Block(sensor) => {
                    let shrieker = self.block(sensor).is_some_and(|state| {
                        crate::redstone::is_sculk_shrieker(self.state_name(state))
                    });
                    if shrieker {
                        let player = self.noise_player(v.source, v.projectile_owner);
                        self.try_shriek(sensor, player);
                    } else {
                        let noise = (v.source, v.projectile_owner);
                        self.sculk_hears(sensor, v.origin, v.frequency, noise);
                    }
                }
                VibrationSensor::Entity(id) => {
                    self.warden_hear_vibration(id, v.origin, v.source, v.projectile_owner)
                }
            }
        }
    }
}

/// `VibrationSystem.User.calculateTravelTimeInTicks`.
fn travel_ticks(dist: f64) -> i32 {
    (dist as f32).floor() as i32
}

/// `EuclideanGameEventListenerRegistry.getPostableListenerPosition`: радиус
/// меряется между блоками, а не между точками.
fn in_range(origin: [f64; 3], listener: [f64; 3], range: i32) -> bool {
    let square: f64 = (0..3)
        .map(|i| (origin[i].floor() - listener[i].floor()).powi(2))
        .sum();
    square <= f64::from(range * range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_of_negative_coordinates() {
        // `div_euclid` не уводит секцию в ноль у отрицательных координат.
        assert_eq!((-1i32).div_euclid(16), -1);
        assert_eq!((-16i32).div_euclid(16), -1);
        assert_eq!((-17i32).div_euclid(16), -2);
    }

    #[test]
    fn pending_is_delivered_after_distance_ticks() {
        // 1 тик на целый блок пути: дробный остаток не считается.
        assert_eq!(travel_ticks(3.0), 3);
        assert_eq!(travel_ticks(3.9), 3);
        assert_eq!(travel_ticks(0.4), 0);
    }

    #[test]
    fn range_is_measured_between_blocks() {
        // Точки в 8,8 блока, но сами блоки — ровно в 8: сенсор слышит.
        assert!(in_range([0.1, 0.0, 0.0], [8.9, 0.0, 0.0], 8));
        assert!(!in_range([-0.1, 0.0, 0.0], [8.0, 0.0, 0.0], 8));
    }

    #[test]
    fn nearest_vibration_wins_per_sensor() {
        let sensor = VibrationSensor::Block([0, 0, 0]);
        let near = PendingVibration {
            at: 10,
            sensor,
            sensor_pos: [0.5, 0.5, 0.5],
            origin: [2.5, 0.5, 0.5],
            frequency: 1,
            source: None,
            projectile_owner: None,
        };
        let far = PendingVibration {
            at: 10,
            sensor,
            sensor_pos: [0.5, 0.5, 0.5],
            origin: [7.5, 0.5, 0.5],
            frequency: 13,
            source: None,
            projectile_owner: None,
        };
        let other = VibrationSensor::Block([20, 0, 0]);
        let other_sensor = PendingVibration {
            at: 10,
            sensor: other,
            sensor_pos: [20.5, 0.5, 0.5],
            origin: [20.5, 0.5, 0.5],
            frequency: 7,
            source: None,
            projectile_owner: None,
        };
        let picked = pick_nearest(vec![far, near, other_sensor]);
        assert_eq!(picked.len(), 2);
        let near_pick = picked.iter().find(|v| v.sensor == sensor).unwrap();
        assert_eq!(near_pick.frequency, 1);
        assert!(picked.iter().any(|v| v.sensor == other));
    }
}
