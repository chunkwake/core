//! Кровати, сон и точка возрождения.

use super::*;

pub(super) fn sleep_required(players: usize, percentage: i64) -> usize {
    players
        .saturating_mul(percentage.clamp(0, 100) as usize)
        .div_ceil(100)
        .max(1)
}

pub(super) fn sleep_voters(game_modes: impl IntoIterator<Item = i32>) -> usize {
    game_modes.into_iter().filter(|&mode| mode != 3).count()
}

/// `Player.isReachableBedBlock`: до низа-центра половины кровати не дальше
/// 3 по горизонтали и 2 по вертикали.
pub(super) fn bed_in_range(feet: [f64; 3], half: [i32; 3]) -> bool {
    (feet[0] - (f64::from(half[0]) + 0.5)).abs() <= 3.0
        && (feet[1] - f64::from(half[1])).abs() <= 2.0
        && (feet[2] - (f64::from(half[2]) + 0.5)).abs() <= 3.0
}

pub(super) fn bed_pair_at(
    pos: [i32; 3],
    block: impl Fn([i32; 3]) -> Option<u32>,
    placement: &crate::placement::Placement,
) -> Option<([i32; 3], [i32; 3])> {
    let state = block(pos)?;
    let name = placement.name(state)?;
    if !name.ends_with("_bed") {
        return None;
    }
    let offset = placement.partner(state)?;
    let other = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
    let other_state = block(other)?;
    if placement.name(other_state) != Some(name)
        || placement.prop(state, "facing") != placement.prop(other_state, "facing")
        || placement.partner(other_state) != Some([-offset[0], -offset[1], -offset[2]])
    {
        return None;
    }
    match placement.prop(state, "part")? {
        "head" => Some((pos, other)),
        "foot" => Some((other, pos)),
        _ => None,
    }
}

pub(super) fn find_bed_spawn(
    head: [i32; 3],
    passable: impl Fn([i32; 3]) -> bool,
    support: impl Fn([i32; 3]) -> bool,
    occupied: impl Fn([f64; 3]) -> bool,
) -> Option<[f64; 3]> {
    for distance in 1i32..=2 {
        for dz in -distance..=distance {
            for dx in -distance..=distance {
                if dx.abs().max(dz.abs()) != distance {
                    continue;
                }
                for dy in [0, 1, -1] {
                    let pos = [head[0] + dx, head[1] + dy, head[2] + dz];
                    if !passable(pos)
                        || !passable([pos[0], pos[1] + 1, pos[2]])
                        || !support([pos[0], pos[1] - 1, pos[2]])
                    {
                        continue;
                    }
                    let point = [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5];
                    if !occupied(point) {
                        return Some(point);
                    }
                }
            }
        }
    }
    None
}

/// `ServerPlayer.RespawnConfig`: блок (кровать, якорь) или точка `/spawnpoint`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpawnPoint {
    pub(crate) dim: Dimension,
    pub(crate) pos: [i32; 3],
    /// `yaw`, `pitch` из `RespawnData`.
    pub(crate) angle: [f32; 2],
    pub(crate) forced: bool,
}

#[own_unit]
impl PlayPlan {
    /// Нормализует любую половину целой кровати к изголовью и изножью.
    pub(super) fn bed_pair(&self, pos: [i32; 3]) -> Option<([i32; 3], [i32; 3])> {
        bed_pair_at(pos, |p| self.block(p), &self.survival.placement)
    }

    pub(super) fn set_bed_occupied(&self, head: [i32; 3], occupied: bool) {
        let candidates = if let Some((head, foot)) = self.bed_pair(head) {
            vec![head, foot]
        } else if occupied {
            return;
        } else {
            // При разрушении первой половины оставшаяся ещё должна стать свободной.
            let mut positions = vec![head];
            for offset in [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]] {
                let foot = [head[0] + offset[0], head[1], head[2] + offset[2]];
                if let Some(state) = self.block(foot)
                    && self.state_name(state).ends_with("_bed")
                    && self.survival.placement.prop(state, "part") == Some("foot")
                    && self.survival.placement.partner(state) == Some([-offset[0], 0, -offset[2]])
                {
                    positions.push(foot);
                }
            }
            positions
        };
        for pos in candidates {
            if let Some(state) = self.block(pos)
                && self.state_name(state).ends_with("_bed")
                && let Some(next) = self.survival.placement.with_prop(
                    state,
                    "occupied",
                    if occupied { "true" } else { "false" },
                )
            {
                self.set_block(pos, next);
            }
        }
    }

    /// `Monster.isPreventingPlayerRest` в коробке 8×5×8 от низа-центра кровати;
    /// зомби-пиглин мешает, только если зол на этого игрока.
    pub(super) fn monster_prevents_rest(&self, uuid: Uuid, head: [i32; 3]) -> bool {
        use crate::mobs::Species as S;
        let c = [
            f64::from(head[0]) + 0.5,
            f64::from(head[1]),
            f64::from(head[2]) + 0.5,
        ];
        let me = uuid.as_u128();
        self.sim().mobs.lock().unwrap().values().any(|e| {
            let m = &e.mob;
            if !m.alive() || !m.species.is_monster() {
                return false;
            }
            // Категория MONSTER, но не класс `Monster`.
            if matches!(
                m.species,
                S::Hoglin
                    | S::Slime
                    | S::MagmaCube
                    | S::Ghast
                    | S::Phantom
                    | S::Shulker
                    | S::EnderDragon
            ) {
                return false;
            }
            if m.species == S::ZombifiedPiglin && m.target != Some(me) {
                return false;
            }
            (m.pos[0] - c[0]).abs() <= 8.0
                && (m.pos[1] - c[1]).abs() <= 5.0
                && (m.pos[2] - c[2]).abs() <= 8.0
        })
    }

    pub(super) fn sleep_player(&self, uuid: Uuid, head: [i32; 3]) -> bool {
        self.wake_player(uuid);
        if self.bed_pair(head).is_none() {
            return false;
        }
        let mut sleepers = self.sleepers.lock().unwrap();
        if sleepers.values().any(|&p| p == head) {
            return false;
        }
        sleepers.insert(uuid, head);
        drop(sleepers);
        self.set_bed_occupied(head, true);
        if let Some(player) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            player.sleeping = Some(head);
            player.sleep_timer = 0;
            self.hub.send(
                None,
                chunkwake_protocol::inventory::set_entity_sleeping(
                    self.ids.set_entity_data,
                    player.entity_id,
                    Some(head),
                ),
            );
        }
        // `ServerPlayer.startSleepInBed`: `awardStat(SLEEP_IN_BED)` до триггера.
        self.award_stat(uuid, "minecraft:custom", "minecraft:sleep_in_bed", 1);
        self.advancement_trigger(uuid, "minecraft:slept_in_bed", None);
        true
    }

    pub(super) fn wake_player(&self, uuid: Uuid) {
        if self.event_listens(Event::PlayerBedLeave) {
            let bed = self.sleepers.lock().unwrap().get(&uuid).copied();
            if let Some([x, y, z]) = bed
                && self.veto(Event::PlayerBedLeave, uuid, || format!("{x} {y} {z} 1"))
            {
                return;
            }
        }
        self.wake_now(uuid);
    }

    /// Поднять без события: игрок выходит, отмена оставила бы его в кровати.
    pub(super) fn wake_now(&self, uuid: Uuid) {
        let head = self.sleepers.lock().unwrap().remove(&uuid);
        let Some(head) = head else { return };
        if !self.sleepers.lock().unwrap().values().any(|&p| p == head) {
            self.set_bed_occupied(head, false);
        }
        if let Some(player) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            player.sleeping = None;
            self.hub.send(
                None,
                chunkwake_protocol::inventory::set_entity_sleeping(
                    self.ids.set_entity_data,
                    player.entity_id,
                    None,
                ),
            );
        }
    }

    pub(super) fn wake_bed(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else { return };
        self.wake_bed_state(pos, state);
    }

    pub(super) fn wake_bed_state(&self, pos: [i32; 3], state: u32) {
        if !self.state_name(state).ends_with("_bed") {
            return;
        }
        let Some(offset) = self.survival.placement.partner(state) else {
            return;
        };
        let head = if self.survival.placement.prop(state, "part") == Some("head") {
            pos
        } else {
            [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]]
        };
        let uuids: Vec<_> = self
            .sleepers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&uuid, &bed)| (bed == head).then_some(uuid))
            .collect();
        for uuid in uuids {
            self.wake_player(uuid);
        }
    }

    pub(super) fn tick_sleep(&self) {
        let sleepers: Vec<_> = self.sleepers.lock().unwrap().keys().copied().collect();
        if sleepers.is_empty() {
            return;
        }
        // `Player.tick`: пока игрок спит, `sleepCounter` растёт до 100 и
        // держится до пробуждения (кошка проверяет его в `CatRelax.stop`).
        {
            let mut players = self.hub.players.lock().unwrap();
            for p in players.values_mut() {
                if p.sleeping.is_some() {
                    p.sleep_timer = p
                        .sleep_timer
                        .saturating_add(1)
                        .min(crate::mobs::FULL_SLEEP_TICKS);
                }
            }
        }
        // Спят и голосуют в пределах одного мира, как `ServerLevel.sleepStatus`.
        let mut worlds: std::collections::BTreeMap<Dimension, Vec<Uuid>> = Default::default();
        for uuid in sleepers {
            let dim = self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .map(|p| p.dimension);
            let home = dim.unwrap_or(Dimension::Overworld).sky_home();
            worlds.entry(home).or_default().push(uuid);
        }
        for (home, sleepers) in worlds {
            with_dim(home, || self.tick_world_sleep(home, sleepers));
        }
    }

    fn tick_world_sleep(&self, home: Dimension, sleepers: Vec<Uuid>) {
        let day = self.day_time();
        if !(12_541..23_458).contains(&day.rem_euclid(24_000)) {
            for uuid in sleepers {
                self.wake_player(uuid);
            }
            return;
        }
        let total = sleep_voters(
            self.hub
                .players
                .lock()
                .unwrap()
                .values()
                .filter(|p| p.dimension.sky_home() == home)
                .map(|p| p.entry.game_mode),
        );
        let required = sleep_required(total, self.rule_number("players_sleeping_percentage"));
        if sleepers.len() < required {
            return;
        }
        // `TimeSkipEvent`: отмена оставляет ночь, но будит спящих как обычно.
        // Часы переходят на метку `wake_up_from_sleep`, только если идут.
        if self.rule_flag("advance_time")
            && let Some(wake) =
                super::clocks::time_marker(super::clocks::OVERWORLD, "minecraft:wake_up_from_sleep")
            && let Some(to) = self.time_skip("NIGHT_SKIP", wake.resolve(self.day_time()))
        {
            self.set_day_time(to);
        }
        let old = self.weather();
        let mut clear = commands::state::Weather {
            rain: false,
            thunder: false,
            ticks: 6000,
            ..Default::default()
        };
        // `ServerLevel.resetWeatherCycle`: таймеры сбрасываются всегда, а
        // плагин может оставить дождь (`WeatherChangeEvent` с причиной SLEEP).
        self.weather_events(old, &mut clear, "SLEEP");
        self.set_weather(clear);
        for uuid in sleepers {
            self.wake_player(uuid);
        }
    }

    pub(super) fn bed_spawn(&self, head: [i32; 3], uuid: Uuid) -> Option<[f64; 3]> {
        let (head, foot) = self.bed_pair(head)?;
        for bed in [head, foot] {
            let support = self.block([bed[0], bed[1] - 1, bed[2]])?;
            if !chunkwake_world::has_flag(support, chunkwake_world::flags::SOLID) {
                return None;
            }
        }
        let players = self.hub.players.lock().unwrap();
        find_bed_spawn(
            head,
            |pos| {
                self.block(pos)
                    .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::AIR))
            },
            |pos| {
                self.block(pos)
                    .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID))
            },
            |point| {
                players.values().any(|p| {
                    p.entry.uuid != uuid
                        && (p.pos[0] - point[0]).abs() < 0.6
                        && (p.pos[1] - point[1]).abs() < 1.8
                        && (p.pos[2] - point[2]).abs() < 0.6
                })
            },
        )
    }

    /// Точка возрождения в оверворлде без траты заряда; иначе спавн мира.
    pub(super) fn respawn_position(&self, uuid: Uuid) -> [f64; 3] {
        let at = self.respawn_target(uuid, false);
        if at.dim == Dimension::Overworld {
            at.pos
        } else {
            self.vars.world_spawn(at.dim.key()).unwrap_or(self.spawn)
        }
    }
}
