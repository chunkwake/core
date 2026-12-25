//! `TrialSpawner`, `TrialSpawnerState` и `TrialSpawnerStateData`: автомат
//! состояний без привязки к серверу. Мир он видит через [`TrialEnv`].

use super::trial_config::{FullConfig, TrialConfig, weighted};
use chunkwake_world::nbt::{Compound, Tag};
use std::sync::Arc;

/// `DELAY_BETWEEN_PLAYER_SCANS`.
const SCAN_PERIOD: i64 = 20;
/// `TIME_BETWEEN_EACH_EJECTION`.
const EJECT_PERIOD: f32 = 30.0;
/// `DELAY_BEFORE_EJECT_AFTER_KILLING_LAST_MOB`.
const SHUTTER_DELAY: f32 = 40.0;
/// `TrialSpawnerConfig.ticksBetweenItemSpawners`.
const ITEM_PERIOD: i64 = 160;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Inactive,
    WaitingForPlayers,
    Active,
    WaitingForRewardEjection,
    EjectingReward,
    Cooldown,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::WaitingForPlayers => "waiting_for_players",
            Self::Active => "active",
            Self::WaitingForRewardEjection => "waiting_for_reward_ejection",
            Self::EjectingReward => "ejecting_reward",
            Self::Cooldown => "cooldown",
        }
    }

    pub fn from_name(name: &str) -> Self {
        [
            Self::WaitingForPlayers,
            Self::Active,
            Self::WaitingForRewardEjection,
            Self::EjectingReward,
            Self::Cooldown,
        ]
        .into_iter()
        .find(|s| s.name() == name)
        .unwrap_or_default()
    }
}

/// `TrialSpawnerStateData.Packed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct SpawnerData {
    pub registered: Vec<u128>,
    pub mobs: Vec<u128>,
    pub cooldown_ends_at: i64,
    pub next_spawn_at: i64,
    pub total_spawned: i32,
    pub spawn_data: Option<Compound>,
    pub ejecting: Option<String>,
}

pub(super) fn uuid_tag(u: u128) -> Tag {
    Tag::IntArray(
        (0..4)
            .rev()
            .map(|i| (u >> (32 * i)) as u32 as i32)
            .collect(),
    )
}

pub(super) fn uuid_of(t: &Tag) -> Option<u128> {
    let a = t.as_int_array()?;
    (a.len() == 4).then(|| a.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128))
}

pub(super) fn uuid_list(nbt: &Compound, key: &str) -> Vec<u128> {
    match nbt.get(key) {
        Some(Tag::List(l)) => l.iter().filter_map(uuid_of).collect(),
        _ => Vec::new(),
    }
}

/// Значение по умолчанию кодеков в NBT не пишется.
pub(super) fn put_or_remove(nbt: &mut Compound, key: &str, value: Option<Tag>) {
    match value {
        Some(v) => {
            nbt.insert(key.to_owned(), v);
        }
        None => {
            nbt.remove(key);
        }
    }
}

impl SpawnerData {
    pub fn load(nbt: &Compound) -> Self {
        let long = |k: &str| nbt.get(k).and_then(Tag::as_i64).unwrap_or(0);
        Self {
            registered: uuid_list(nbt, "registered_players"),
            mobs: uuid_list(nbt, "current_mobs"),
            cooldown_ends_at: long("cooldown_ends_at"),
            next_spawn_at: long("next_mob_spawns_at"),
            total_spawned: long("total_mobs_spawned") as i32,
            spawn_data: nbt.get("spawn_data").and_then(Tag::as_compound).cloned(),
            ejecting: nbt
                .get("ejecting_loot_table")
                .and_then(Tag::as_str)
                .map(str::to_owned),
        }
    }

    pub fn store(&self, nbt: &mut Compound) {
        let list = |v: &[u128]| {
            (!v.is_empty()).then(|| Tag::List(v.iter().map(|&u| uuid_tag(u)).collect()))
        };
        let long = |v: i64| (v != 0).then_some(Tag::Long(v));
        put_or_remove(nbt, "registered_players", list(&self.registered));
        put_or_remove(nbt, "current_mobs", list(&self.mobs));
        put_or_remove(nbt, "cooldown_ends_at", long(self.cooldown_ends_at));
        put_or_remove(nbt, "next_mob_spawns_at", long(self.next_spawn_at));
        put_or_remove(
            nbt,
            "total_mobs_spawned",
            (self.total_spawned != 0).then_some(Tag::Int(self.total_spawned)),
        );
        put_or_remove(
            nbt,
            "spawn_data",
            self.spawn_data.clone().map(Tag::Compound),
        );
        put_or_remove(
            nbt,
            "ejecting_loot_table",
            self.ejecting.clone().map(Tag::String),
        );
    }
}

/// Всё, что спавнеру нужно от мира.
pub(super) trait TrialEnv {
    fn now(&self) -> i64;
    /// Число от 0 до 1.
    fn random(&mut self) -> f64;
    /// `canSpawnInLevel`: правила и сложность.
    fn can_spawn(&mut self) -> bool;
    /// `shouldMobBeUntracked`.
    fn mob_gone(&mut self, mob: u128) -> bool;
    /// `PlayerDetector.NO_CREATIVE_PLAYERS`.
    fn detect(&mut self, range: i32, line_of_sight: bool) -> Vec<u128>;
    /// Игрок с `trial_omen` (`false`) или `bad_omen` (`true`).
    fn omen_player(&mut self, players: &[u128]) -> Option<(u128, bool)>;
    /// `transformBadOmenIntoTrialOmen` (если `bad`) и уровневое событие 3020.
    fn accept_omen(&mut self, player: u128, bad: bool);
    fn level_event(&mut self, event: i32, data: i32);
    fn sound(&mut self, name: &str);
    /// Свойство блока `ominous`.
    fn set_ominous(&mut self, ominous: bool);
    /// Сброс волны при переходе в зловещий режим.
    fn discard_mob(&mut self, mob: u128);
    fn spawn(&mut self, data: &Compound, range: i32, ominous: bool) -> Option<u128>;
    fn eject(&mut self, table: &str);
    /// `spawnOminousOminousItemSpawner` без учёта времени: `true`, если
    /// сущность появилась. `ready` — пора ли.
    fn drop_ominous(
        &mut self,
        table: &str,
        ready: bool,
        range: i32,
        players: &[u128],
        mobs: &[u128],
    ) -> bool;
}

#[derive(Clone, Debug)]
pub(super) struct Spawner {
    pub data: SpawnerData,
    pub config: Arc<FullConfig>,
    pub state: State,
    pub ominous: bool,
    /// Надо записать NBT.
    pub dirty: bool,
    /// `markUpdated`: разослать `block_entity_data`.
    pub updated: bool,
}

impl Spawner {
    pub fn new(data: SpawnerData, config: Arc<FullConfig>, state: State, ominous: bool) -> Self {
        Self {
            data,
            config,
            state,
            ominous,
            dirty: false,
            updated: false,
        }
    }

    pub fn active_config(&self) -> &TrialConfig {
        if self.ominous {
            &self.config.ominous
        } else {
            &self.config.normal
        }
    }

    fn touch(&mut self) {
        self.dirty = true;
    }

    fn mark_updated(&mut self) {
        self.dirty = true;
        self.updated = true;
    }

    /// `getOrCreateNextSpawnData`.
    fn next_data(&mut self, env: &mut dyn TrialEnv) -> Compound {
        if let Some(d) = &self.data.spawn_data {
            return d.clone();
        }
        let config = Arc::clone(&self.config);
        let potentials = if self.ominous {
            &config.ominous.potentials
        } else {
            &config.normal.potentials
        };
        if potentials.is_empty() {
            return Compound::new();
        }
        let data = weighted(potentials, env.random())
            .cloned()
            .unwrap_or_default();
        self.data.spawn_data = Some(data.clone());
        self.mark_updated();
        data
    }

    fn has_entity(data: &Compound) -> bool {
        data.get("entity")
            .and_then(Tag::as_compound)
            .is_some_and(|e| e.get("id").and_then(Tag::as_str).is_some())
    }

    /// `hasMobToSpawn`.
    fn has_mob(&mut self, env: &mut dyn TrialEnv) -> bool {
        let data = self.next_data(env);
        Self::has_entity(&data) || !self.active_config().potentials.is_empty()
    }

    /// `resetStatistics`.
    fn reset_statistics(&mut self) {
        let d = &mut self.data;
        if d.registered.is_empty()
            && d.total_spawned == 0
            && d.next_spawn_at == 0
            && d.cooldown_ends_at == 0
        {
            return;
        }
        d.registered.clear();
        d.total_spawned = 0;
        d.next_spawn_at = 0;
        d.cooldown_ends_at = 0;
        self.touch();
    }

    /// `reset`.
    pub fn reset(&mut self) {
        self.data.mobs.clear();
        self.data.spawn_data = None;
        self.reset_statistics();
        self.touch();
    }

    /// `countAdditionalPlayers`.
    fn extra_players(&self) -> i32 {
        (self.data.registered.len() as i32 - 1).max(0)
    }

    fn apply_ominous(&mut self, env: &mut dyn TrialEnv) {
        env.set_ominous(true);
        env.level_event(3020, 1);
        self.ominous = true;
        // `resetAfterBecomingOminous`.
        for mob in std::mem::take(&mut self.data.mobs) {
            env.discard_mob(mob);
        }
        if !self.config.ominous.potentials.is_empty() {
            self.data.spawn_data = None;
        }
        self.data.total_spawned = 0;
        self.data.next_spawn_at = env.now() + self.config.ominous.ticks_between_spawn;
        self.mark_updated();
        self.data.cooldown_ends_at = env.now() + ITEM_PERIOD;
    }

    /// `tryDetectPlayers`.
    fn try_detect(&mut self, pos: [i32; 3], env: &mut dyn TrialEnv) {
        if (block_key(pos).wrapping_add(env.now())) % SCAN_PERIOD != 0 {
            return;
        }
        if self.state == State::Cooldown && self.ominous {
            return;
        }
        let range = self.config.player_range;
        let seen = env.detect(range, true);
        let mut became = false;
        if !self.ominous
            && !seen.is_empty()
            && let Some((player, bad)) = env.omen_player(&seen)
        {
            env.accept_omen(player, bad);
            self.apply_ominous(env);
            became = true;
        }
        if self.state == State::Cooldown && !became {
            return;
        }
        let found = if self.data.registered.is_empty() {
            seen
        } else {
            env.detect(range, false)
        };
        let mut added = false;
        for p in found {
            if !self.data.registered.contains(&p) {
                self.data.registered.push(p);
                added = true;
            }
        }
        if added {
            self.data.next_spawn_at = (env.now() + 40).max(self.data.next_spawn_at);
            if !became {
                let event = if self.ominous { 3019 } else { 3013 };
                env.level_event(event, self.data.registered.len() as i32);
            }
            self.touch();
        }
    }

    /// `TrialSpawner.tickServer`.
    pub fn tick(&mut self, pos: [i32; 3], env: &mut dyn TrialEnv) {
        let before = self.data.mobs.len();
        self.data.mobs.retain(|&m| !env.mob_gone(m));
        if self.data.mobs.len() != before {
            self.data.next_spawn_at = env.now() + self.active_config().ticks_between_spawn;
            self.touch();
        }
        let next = self.tick_state(pos, env);
        if next != self.state {
            self.state = next;
            self.touch();
        }
    }

    /// `TrialSpawnerState.tickAndGetNext`.
    fn tick_state(&mut self, pos: [i32; 3], env: &mut dyn TrialEnv) -> State {
        match self.state {
            State::Inactive => {
                // `getOrCreateDisplayEntity`: без `id` показывать нечего.
                if Self::has_entity(&self.next_data(env)) {
                    State::WaitingForPlayers
                } else {
                    State::Inactive
                }
            }
            State::WaitingForPlayers => {
                if !env.can_spawn() {
                    self.reset_statistics();
                    return State::WaitingForPlayers;
                }
                if !self.has_mob(env) {
                    return State::Inactive;
                }
                self.try_detect(pos, env);
                if self.data.registered.is_empty() {
                    State::WaitingForPlayers
                } else {
                    State::Active
                }
            }
            State::Active => self.tick_active(pos, env),
            State::WaitingForRewardEjection => {
                let from = self.data.cooldown_ends_at - i64::from(self.config.cooldown_length);
                if env.now() as f32 >= from as f32 + SHUTTER_DELAY {
                    env.sound("minecraft:block.trial_spawner.open_shutter");
                    State::EjectingReward
                } else {
                    self.state
                }
            }
            State::EjectingReward => {
                let from = self.data.cooldown_ends_at - i64::from(self.config.cooldown_length);
                if (env.now() - from) as f32 % EJECT_PERIOD != 0.0 {
                    return self.state;
                }
                if self.data.registered.is_empty() {
                    env.sound("minecraft:block.trial_spawner.close_shutter");
                    self.data.ejecting = None;
                    self.touch();
                    return State::Cooldown;
                }
                if self.data.ejecting.is_none() {
                    let roll = env.random();
                    self.data.ejecting = weighted(&self.active_config().loot, roll).cloned();
                }
                if let Some(table) = self.data.ejecting.clone() {
                    env.eject(&table);
                }
                self.data.registered.remove(0);
                self.touch();
                self.state
            }
            State::Cooldown => {
                self.try_detect(pos, env);
                if !self.data.registered.is_empty() {
                    self.data.total_spawned = 0;
                    self.data.next_spawn_at = 0;
                    self.touch();
                    State::Active
                } else if env.now() >= self.data.cooldown_ends_at {
                    env.set_ominous(false);
                    self.ominous = false;
                    self.reset();
                    State::WaitingForPlayers
                } else {
                    State::Cooldown
                }
            }
        }
    }

    fn tick_active(&mut self, pos: [i32; 3], env: &mut dyn TrialEnv) -> State {
        if !env.can_spawn() {
            self.reset_statistics();
            return State::WaitingForPlayers;
        }
        if !self.has_mob(env) {
            return State::Inactive;
        }
        let extra = self.extra_players();
        // Настройки читаются до `tryDetectPlayers`, как у ванилы: в тик перехода
        // в зловещий режим волна считается ещё по прежним.
        let config = Arc::clone(&self.config);
        let c = if self.ominous {
            &config.ominous
        } else {
            &config.normal
        };
        self.try_detect(pos, env);
        if self.ominous {
            let c = &config.ominous;
            let ready = env.now() >= self.data.cooldown_ends_at;
            if env.drop_ominous(
                &c.ominous_items,
                ready,
                config.player_range,
                &self.data.registered,
                &self.data.mobs,
            ) {
                self.data.cooldown_ends_at = env.now() + ITEM_PERIOD;
                self.touch();
            }
        }
        if self.data.total_spawned >= c.target_total(extra) {
            if self.data.mobs.is_empty() {
                self.data.cooldown_ends_at = env.now() + i64::from(config.cooldown_length);
                self.data.total_spawned = 0;
                self.data.next_spawn_at = 0;
                self.touch();
                return State::WaitingForRewardEjection;
            }
        } else if env.now() >= self.data.next_spawn_at
            && (self.data.mobs.len() as i32) < c.target_simultaneous(extra)
        {
            let data = self.next_data(env);
            if let Some(mob) = env.spawn(&data, c.spawn_range, self.ominous) {
                self.data.mobs.push(mob);
                self.data.total_spawned += 1;
                self.data.next_spawn_at = env.now() + c.ticks_between_spawn;
                if let Some(next) = weighted(&c.potentials, env.random()) {
                    self.data.spawn_data = Some(next.clone());
                    self.mark_updated();
                }
                self.touch();
            }
        }
        State::Active
    }
}

/// `BlockPos.asLong`.
pub(super) fn block_key([x, y, z]: [i32; 3]) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38)
        | ((i64::from(z) & 0x3FF_FFFF) << 12)
        | (i64::from(y) & 0xFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct World {
        now: i64,
        seen: Vec<u128>,
        omen: Option<(u128, bool)>,
        dead: Vec<u128>,
        next_id: u128,
        ejected: Vec<String>,
        events: Vec<(i32, i32)>,
        discarded: Vec<u128>,
        peaceful: bool,
        items: u32,
    }

    impl TrialEnv for World {
        fn now(&self) -> i64 {
            self.now
        }
        fn random(&mut self) -> f64 {
            0.0
        }
        fn can_spawn(&mut self) -> bool {
            !self.peaceful
        }
        fn mob_gone(&mut self, mob: u128) -> bool {
            self.dead.contains(&mob)
        }
        fn detect(&mut self, _: i32, _: bool) -> Vec<u128> {
            self.seen.clone()
        }
        fn omen_player(&mut self, _: &[u128]) -> Option<(u128, bool)> {
            self.omen
        }
        fn accept_omen(&mut self, _: u128, _: bool) {}
        fn level_event(&mut self, event: i32, data: i32) {
            self.events.push((event, data));
        }
        fn sound(&mut self, _: &str) {}
        fn set_ominous(&mut self, _: bool) {}
        fn discard_mob(&mut self, mob: u128) {
            self.discarded.push(mob);
        }
        fn spawn(&mut self, _: &Compound, _: i32, _: bool) -> Option<u128> {
            self.next_id += 1;
            Some(self.next_id)
        }
        fn eject(&mut self, table: &str) {
            self.ejected.push(table.to_owned());
        }
        fn drop_ominous(&mut self, _: &str, ready: bool, _: i32, _: &[u128], _: &[u128]) -> bool {
            self.items += u32::from(ready);
            ready
        }
    }

    fn zombie() -> Compound {
        let entity = Compound::from([("id".to_owned(), Tag::String("minecraft:zombie".into()))]);
        Compound::from([("entity".to_owned(), Tag::Compound(entity))])
    }

    fn spawner() -> Spawner {
        let normal = TrialConfig {
            total_mobs: 3.0,
            simultaneous_mobs: 2.0,
            total_per_player: 1.0,
            simultaneous_per_player: 0.0,
            potentials: vec![(1, zombie())],
            ..Default::default()
        };
        let config = FullConfig {
            ominous: normal.clone(),
            normal,
            cooldown_length: 36_000,
            player_range: 14,
        };
        Spawner::new(
            SpawnerData::default(),
            Arc::new(config),
            State::Inactive,
            false,
        )
    }

    const POS: [i32; 3] = [0, 0, 0];

    fn run(s: &mut Spawner, w: &mut World, ticks: i64) {
        for _ in 0..ticks {
            w.now += 1;
            s.tick(POS, w);
        }
    }

    #[test]
    fn wave_reward_and_cooldown() {
        let (mut s, mut w) = (spawner(), World::default());
        run(&mut s, &mut w, 1);
        assert_eq!(s.state, State::WaitingForPlayers);
        w.seen = vec![7];
        run(&mut s, &mut w, 20);
        assert_eq!(s.state, State::Active);
        assert!(w.events.contains(&(3013, 1)));
        // Первый моб не раньше чем через 40 тиков, одновременно не больше двух.
        assert!(s.data.mobs.is_empty());
        run(&mut s, &mut w, 200);
        assert_eq!((s.data.mobs.len(), s.data.total_spawned), (2, 2));
        w.dead = vec![1];
        run(&mut s, &mut w, 50);
        assert_eq!((s.data.mobs.len(), s.data.total_spawned), (2, 3));
        w.dead = vec![1, 2, 3];
        w.seen.clear();
        run(&mut s, &mut w, 1);
        assert_eq!(s.state, State::WaitingForRewardEjection);
        let ends = s.data.cooldown_ends_at;
        assert_eq!(ends, w.now + 36_000);
        run(&mut s, &mut w, 40);
        assert_eq!(s.state, State::EjectingReward);
        run(&mut s, &mut w, 70);
        assert_eq!(w.ejected.len(), 1);
        assert_eq!(s.state, State::Cooldown);
        assert!(s.data.registered.is_empty());
        w.now = ends - 1;
        run(&mut s, &mut w, 1);
        assert_eq!(s.state, State::WaitingForPlayers);
    }

    #[test]
    fn more_players_more_mobs() {
        let (mut s, mut w) = (spawner(), World::default());
        s.state = State::WaitingForPlayers;
        w.seen = vec![1, 2, 3];
        run(&mut s, &mut w, 20);
        for _ in 0..10 {
            run(&mut s, &mut w, 45);
            w.dead = (1..=w.next_id).collect();
        }
        // 3 + 1×2 дополнительных игрока.
        assert_eq!(w.next_id, 5);
    }

    #[test]
    fn omen_turns_ominous_and_resets_the_wave() {
        let (mut s, mut w) = (spawner(), World::default());
        s.state = State::Active;
        s.data.mobs = vec![100];
        s.data.total_spawned = 1;
        w.seen = vec![7];
        w.omen = Some((7, true));
        run(&mut s, &mut w, 20);
        assert!(s.ominous);
        // Старый моб и тот, что успел появиться до поиска игроков.
        assert_eq!(w.discarded, vec![100, 1]);
        assert!(w.events.contains(&(3020, 1)));
        assert_eq!(s.data.registered, vec![7]);
        run(&mut s, &mut w, 200);
        assert!(w.items >= 1);
    }

    #[test]
    fn peaceful_world_drops_the_statistics() {
        let (mut s, mut w) = (spawner(), World::default());
        s.state = State::Active;
        s.data.registered = vec![1];
        w.peaceful = true;
        run(&mut s, &mut w, 1);
        assert_eq!(s.state, State::WaitingForPlayers);
        assert!(s.data.registered.is_empty());
    }

    #[test]
    fn data_roundtrips_through_nbt() {
        let data = SpawnerData {
            registered: vec![u128::MAX - 5],
            mobs: vec![42],
            cooldown_ends_at: 100,
            next_spawn_at: 7,
            total_spawned: 2,
            spawn_data: Some(zombie()),
            ejecting: Some("minecraft:spawners/trial_chamber/key".into()),
        };
        let mut nbt = Compound::new();
        data.store(&mut nbt);
        assert_eq!(SpawnerData::load(&nbt), data);
        SpawnerData::default().store(&mut nbt);
        assert!(nbt.is_empty());
    }
}
