//! Обычные спавнеры (`BaseSpawner`): блок `minecraft:spawner` и вагонетка.
//!
//! Блоки загруженных чанков лежат в индексе [`TrialBlocks`](super::trial_blocks)
//! рядом с испытательными: тик там же, отсчёт задержки идёт в памяти, в NBT он
//! попадает при каждой новой задержке.

use super::*;
use crate::mobs::{self as mb, Category, Species};

/// `BaseSpawner.EVENT_SPAWN`: клиент сбрасывает вращение.
const EVENT_SPAWN: u8 = 1;
/// `levelEvent` частиц спавнера.
const SPAWN_PARTICLES: i32 = 2004;

/// `SpawnData`: 26.3 хранит сущность под `entity`, старый формат — прямо в
/// `SpawnData`/`data`; оба дают NBT с `id`.
fn spawner_entity(data: &Compound) -> Option<(Species, &Compound)> {
    let entity = data
        .get("entity")
        .and_then(Tag::as_compound)
        .unwrap_or(data);
    let id = entity.get("id").and_then(Tag::as_str)?;
    Some((Species::from_name(id)?, entity))
}

/// `BaseSpawner`: настройки и состояние обычного спавнера.
#[derive(Clone, Debug)]
pub(super) struct SpawnerState {
    pub(super) delay: i32,
    pub(super) min_delay: i32,
    pub(super) max_delay: i32,
    pub(super) spawn_count: i32,
    pub(super) max_nearby: i32,
    pub(super) required_player_range: i32,
    pub(super) spawn_range: i32,
    pub(super) spawn_data: Option<Compound>,
    /// `SpawnPotentials`: вес и `data`.
    pub(super) potentials: Vec<(i32, Compound)>,
}

impl Default for SpawnerState {
    fn default() -> Self {
        Self {
            delay: 20,
            min_delay: 200,
            max_delay: 800,
            spawn_count: 4,
            max_nearby: 6,
            required_player_range: 16,
            spawn_range: 4,
            spawn_data: None,
            potentials: Vec::new(),
        }
    }
}

#[chunkwake_units::own_unit]
impl SpawnerState {
    pub(super) fn load(c: &Compound) -> Self {
        let mut s = Self::default();
        let int = |k: &str| match c.get(k) {
            Some(Tag::Short(v)) => Some(i32::from(*v)),
            Some(Tag::Int(v)) => Some(*v),
            Some(Tag::Byte(v)) => Some(i32::from(*v)),
            _ => None,
        };
        s.delay = int("Delay").unwrap_or(s.delay);
        s.min_delay = int("MinSpawnDelay").unwrap_or(s.min_delay);
        s.max_delay = int("MaxSpawnDelay").unwrap_or(s.max_delay);
        s.spawn_count = int("SpawnCount").unwrap_or(s.spawn_count);
        s.max_nearby = int("MaxNearbyEntities").unwrap_or(s.max_nearby);
        s.required_player_range = int("RequiredPlayerRange").unwrap_or(s.required_player_range);
        s.spawn_range = int("SpawnRange").unwrap_or(s.spawn_range);
        if let Some(Tag::Compound(data)) = c.get("SpawnData") {
            s.spawn_data = Some(data.clone());
        }
        for t in c
            .get("SpawnPotentials")
            .and_then(Tag::as_list)
            .unwrap_or(&[])
        {
            let Some(entry) = t.as_compound() else {
                continue;
            };
            let weight = entry
                .get("weight")
                .and_then(Tag::as_i64)
                .unwrap_or(1)
                .max(1) as i32;
            let data = entry
                .get("data")
                .and_then(Tag::as_compound)
                .cloned()
                .or_else(|| entry.get("entity").and_then(Tag::as_compound).cloned());
            if let Some(data) = data {
                s.potentials.push((weight, data));
            }
        }
        s
    }

    pub(super) fn save(&self, c: &mut Compound) {
        c.insert("Delay".into(), Tag::Short(self.delay as i16));
        c.insert("MinSpawnDelay".into(), Tag::Short(self.min_delay as i16));
        c.insert("MaxSpawnDelay".into(), Tag::Short(self.max_delay as i16));
        c.insert("SpawnCount".into(), Tag::Short(self.spawn_count as i16));
        c.insert(
            "MaxNearbyEntities".into(),
            Tag::Short(self.max_nearby as i16),
        );
        c.insert(
            "RequiredPlayerRange".into(),
            Tag::Short(self.required_player_range as i16),
        );
        c.insert("SpawnRange".into(), Tag::Short(self.spawn_range as i16));
        if let Some(data) = &self.spawn_data {
            c.insert("SpawnData".into(), Tag::Compound(data.clone()));
        }
        if !self.potentials.is_empty() {
            let list = self
                .potentials
                .iter()
                .map(|(weight, data)| {
                    Tag::Compound(Compound::from([
                        ("weight".into(), Tag::Int(*weight)),
                        ("data".into(), Tag::Compound(data.clone())),
                    ]))
                })
                .collect();
            c.insert("SpawnPotentials".into(), Tag::List(list));
        }
    }

    /// Взвешенный выбор из `SpawnPotentials`; `r` — в `[0, 1)`.
    fn pick(&self, r: f64) -> Option<Compound> {
        let total: i64 = self.potentials.iter().map(|(w, _)| i64::from(*w)).sum();
        let mut pick = (r * total as f64) as i64;
        for (weight, data) in &self.potentials {
            pick -= i64::from(*weight);
            if pick < 0 {
                return Some(data.clone());
            }
        }
        None
    }

    /// `getOrCreateNextSpawnData`: текущая запись остаётся до новой задержки.
    fn next_data(&mut self, r: f64) -> Compound {
        if self.spawn_data.is_none() {
            self.spawn_data = Some(self.pick(r).unwrap_or_default());
        }
        self.spawn_data.clone().unwrap_or_default()
    }

    /// `delay`: новая задержка (верхняя граница не входит) и следующий моб.
    fn reset(&mut self, delay: f64, next: f64) {
        self.delay = if self.max_delay <= self.min_delay {
            self.min_delay
        } else {
            self.min_delay + (delay * f64::from(self.max_delay - self.min_delay)) as i32
        };
        if let Some(data) = self.pick(next) {
            self.spawn_data = Some(data);
        }
    }

    /// Шаг задержки (`serverTick` до попыток): `true` — пора призывать.
    pub(super) fn countdown(&mut self) -> bool {
        if self.delay == -1 {
            self.reset(rand::random(), rand::random());
        }
        if self.delay > 0 {
            self.delay -= 1;
            return false;
        }
        true
    }

    /// `isNearPlayer`: игрок строго ближе `RequiredPlayerRange` к центру блока;
    /// отрицательная дальность — без предела.
    pub(super) fn near(&self, block: [i32; 3], players: &[[f64; 3]]) -> bool {
        let range = f64::from(self.required_player_range);
        let centre = block.map(|v| f64::from(v) + 0.5);
        players
            .iter()
            .any(|p| range < 0.0 || crate::mobs::dist2(*p, centre) < range * range)
    }
}

/// `InclusiveRange<Integer>`: число, пара или `min_inclusive`/`max_inclusive`.
fn light_limit(rules: &Compound, key: &str) -> (i64, i64) {
    match rules.get(key) {
        Some(Tag::Compound(c)) => {
            let at = |k: &str, or: i64| c.get(k).and_then(Tag::as_i64).unwrap_or(or);
            (at("min_inclusive", 0), at("max_inclusive", 15))
        }
        Some(Tag::IntArray(a)) if a.len() == 2 => (i64::from(a[0]), i64::from(a[1])),
        Some(Tag::List(l)) if l.len() == 2 => {
            (l[0].as_i64().unwrap_or(0), l[1].as_i64().unwrap_or(15))
        }
        Some(t) => t.as_i64().map_or((0, 15), |v| (v, v)),
        None => (0, 15),
    }
}

/// `Pos` из NBT сущности: точка появления вместо случайной.
pub(super) fn fixed_pos(entity: &Compound) -> Option<[f64; 3]> {
    let Some(Tag::List(l)) = entity.get("Pos") else {
        return None;
    };
    let v: Vec<f64> = l
        .iter()
        .filter_map(|t| match t {
            Tag::Double(d) => Some(*d),
            _ => None,
        })
        .collect();
    v.try_into().ok()
}

/// Свет, сложность и блоки вокруг точки — всё, что видят правила вида.
struct SpawnSite {
    sky: u8,
    block: u8,
    darken: i32,
    thundering: bool,
    rules: mb::MonsterLight,
    /// `EntitySpawnReason.ignoresLightRequirements`.
    ignore_light: bool,
}

#[own_unit]
impl PlayPlan {
    /// Тик блоков-спавнеров индекса; `active` — тикает ли чанк блока.
    pub(super) fn tick_block_spawners(&self, active: impl Fn([i32; 3]) -> bool) {
        if self.sim().trials.lock().unwrap().mob_spawners.is_empty()
            || !self.rule_flag("spawner_blocks_work")
        {
            return;
        }
        let players = self.spawner_players();
        if players.is_empty() {
            return;
        }
        let ready: Vec<([i32; 3], SpawnerState)> = self
            .sim()
            .trials
            .lock()
            .unwrap()
            .mob_spawners
            .iter_mut()
            .filter(|(pos, s)| s.near(**pos, &players) && active(**pos))
            .filter_map(|(pos, s)| s.countdown().then(|| (*pos, s.clone())))
            .collect();
        for (pos, mut s) in ready {
            if self
                .block(pos)
                .is_none_or(|b| self.state_name(b) != trial_blocks::MOB_SPAWNER)
            {
                self.sim().trials.lock().unwrap().mob_spawners.remove(&pos);
                continue;
            }
            let reset = self.spawner_attempts(&mut s, pos);
            // Плагин мог поменять блок из события: его запись новее.
            if let Some(known) = self.sim().trials.lock().unwrap().mob_spawners.get_mut(&pos) {
                *known = s.clone();
            }
            if reset {
                self.save_trial_entity(pos, trial_blocks::MOB_SPAWNER_ENTITY, true, |c| s.save(c));
                if let Some(&block) = self.survival.block_types.get(trial_blocks::MOB_SPAWNER) {
                    self.hub.send(
                        None,
                        play::block_event(self.ids.block_event, pos, EVENT_SPAWN, 0, block),
                    );
                }
            }
        }
    }

    /// `EntitySelector.NO_SPECTATORS` живых игроков измерения.
    fn spawner_players(&self) -> Vec<[f64; 3]> {
        self.trial_players()
            .into_iter()
            .filter(|&(_, _, mode)| mode != 3)
            .map(|(_, at, _)| at)
            .collect()
    }

    /// `serverTick` для вагонетки: `None` — рядом никого, `Some(true)` — задержка
    /// назначена заново.
    pub(super) fn run_spawner(&self, s: &mut SpawnerState, block: [i32; 3]) -> Option<bool> {
        if !self.rule_flag("spawner_blocks_work") || !s.near(block, &self.spawner_players()) {
            return None;
        }
        Some(s.countdown() && self.spawner_attempts(s, block))
    }

    /// До `SpawnCount` попыток. `true` — задержка назначена заново; без единой
    /// удачи спавнер пробует снова на следующем тике.
    fn spawner_attempts(&self, s: &mut SpawnerState, block: [i32; 3]) -> bool {
        let data = s.next_data(rand::random());
        let mut spawned = false;
        for _ in 0..s.spawn_count {
            let Some((species, entity)) = spawner_entity(&data) else {
                s.reset(rand::random(), rand::random());
                return true;
            };
            let range = f64::from(s.spawn_range);
            let at = fixed_pos(entity).unwrap_or_else(|| {
                let spread = |c: i32| {
                    f64::from(c) + (rand::random::<f64>() - rand::random::<f64>()) * range + 0.5
                };
                let y = block[1] + (rand::random::<u8>() % 3) as i32 - 1;
                [spread(block[0]), f64::from(y), spread(block[2])]
            });
            let custom = data.get("custom_spawn_rules");
            if !self.spawner_place_fits(species, at, custom, false) {
                continue;
            }
            // `PreSpawnerSpawnEvent` Paper зовёт до создания моба.
            match self.pre_spawner_veto(species, at, block) {
                Some(true) => break,
                Some(false) => continue,
                None => {}
            }
            if self.spawner_nearby(block, range, species) >= s.max_nearby.max(0) as usize {
                s.reset(rand::random(), rand::random());
                return true;
            }
            let equipment = self.trial_equipment(block, &data);
            let Some(id) = self.spawn_mob_spawner(species, at, entity, equipment) else {
                s.reset(rand::random(), rand::random());
                return true;
            };
            if !self.spawner_spawned(id, block) {
                continue;
            }
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, SPAWN_PARTICLES, block, 0, false),
            );
            self.emit_game_event(at, "entity_place");
            spawned = true;
        }
        if spawned {
            s.reset(rand::random(), rand::random());
        }
        spawned
    }

    /// Мобы того же вида, чья рамка задевает блок, расширенный на `range`.
    fn spawner_nearby(&self, block: [i32; 3], range: f64, species: Species) -> usize {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.values()
            .filter(|e| {
                let (w, h) = e.mob.size();
                let p = e.mob.pos;
                let hits = |lo: f64, hi: f64, b: i32| {
                    hi > f64::from(b) - range && lo < f64::from(b) + 1.0 + range
                };
                e.mob.species == species
                    && e.mob.alive()
                    && hits(p[0] - w / 2.0, p[0] + w / 2.0, block[0])
                    && hits(p[1], p[1] + h, block[1])
                    && hits(p[2] - w / 2.0, p[2] + w / 2.0, block[2])
            })
            .count()
    }

    /// Место из `serverTick`: рамка свободна, правила записи либо вида
    /// (`SpawnPlacements.checkSpawnRules` с причиной `SPAWNER`) и
    /// `Mob.checkSpawnObstruction`. Опора под ногами спавнеру не нужна.
    ///
    /// `trial` — испытательный спавнер: свет ему не важен
    /// (`EntitySpawnReason.ignoresLightRequirements`), а правила записи
    /// дополняют правила вида, а не заменяют их.
    pub(super) fn spawner_place_fits(
        &self,
        species: Species,
        at: [f64; 3],
        custom: Option<&Tag>,
        trial: bool,
    ) -> bool {
        let (w, h) = species.size();
        if !mb::box_free(at, w, h, &|c| self.shape_at(self.block(c), c)) {
            return false;
        }
        let monster = species.category() == Category::Monster;
        if monster && self.difficulty() == Difficulty::Peaceful {
            return false;
        }
        let cell = at.map(|v| v.floor() as i32);
        let custom = custom.and_then(Tag::as_compound);
        if custom.is_some_and(|rules| !self.custom_spawn_rules_fit(rules, cell)) {
            return false;
        }
        if custom.is_none() || trial {
            let dim = self.active_dim();
            let weather = self.weather();
            let (sky, block) = self.light_pair(cell);
            let site = SpawnSite {
                sky,
                block,
                darken: self.sky_darken_now(dim, weather.rain, weather.thunder),
                thundering: weather.thunder,
                rules: if dim.environment() == DynamicEnvironment::Nether {
                    mb::MonsterLight::NETHER
                } else {
                    mb::MonsterLight::OVERWORLD
                },
                ignore_light: trial,
            };
            if !self.spawner_species_rules(species, cell, &site) {
                return false;
            }
        }
        // Водным мобам жидкость не мешает, остальным — мешает.
        if species.category().is_water()
            || matches!(
                species,
                Species::Guardian | Species::ElderGuardian | Species::Drowned | Species::Strider
            )
        {
            return true;
        }
        let half = w / 2.0;
        let lo = [at[0] - half, at[1], at[2] - half].map(|v| v.floor() as i32);
        let hi = [at[0] + half, at[1] + h, at[2] + half].map(|v| v.ceil() as i32);
        !(lo[0]..hi[0]).any(|x| {
            (lo[1]..hi[1]).any(|y| {
                (lo[2]..hi[2]).any(|z| {
                    self.block([x, y, z]).is_some_and(|s| {
                        crate::fluids::state_fluid(&self.survival.placement, s).is_some()
                    })
                })
            })
        })
    }

    fn light_pair(&self, cell: [i32; 3]) -> (u8, u8) {
        self.with_world(|v| {
            (
                v.sky_light_at(cell).unwrap_or(0),
                v.block_light_at(cell).unwrap_or(0),
            )
        })
    }

    /// `CustomSpawnRules.isValidPosition`.
    pub(super) fn custom_spawn_rules_fit(&self, rules: &Compound, cell: [i32; 3]) -> bool {
        let (sky, block) = self.light_pair(cell);
        let within = |key, level: u8| {
            let (min, max) = light_limit(rules, key);
            (min..=max).contains(&i64::from(level))
        };
        within("block_light_limit", block) && within("sky_light_limit", sky)
    }

    /// Правило вида из `SpawnPlacements` при `EntitySpawnReason.SPAWNER`.
    fn spawner_species_rules(&self, species: Species, pos: [i32; 3], site: &SpawnSite) -> bool {
        let below = [pos[0], pos[1] - 1, pos[2]];
        let floor = self.block(below).map_or("", |s| self.state_name(s));
        let water = |p: [i32; 3]| {
            self.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        };
        let sea = self.login.spawn.sea_level;
        let one_in = |n: u32| rand::random::<u32>().is_multiple_of(n);
        let dark = || {
            site.ignore_light
                || mb::dark_enough(
                    site.sky,
                    site.block,
                    site.darken,
                    site.thundering,
                    site.rules,
                    &mut rand::random,
                )
        };
        match species {
            // `checkAnyLightMonsterSpawnRules` и правила, где спавнеру
            // достаточно сложности.
            Species::Blaze
            | Species::Breeze
            | Species::Zoglin
            | Species::Endermite
            | Species::Silverfish
            | Species::Slime
            | Species::MagmaCube
            | Species::SulfurCube
            | Species::Shulker
            | Species::Phantom
            | Species::EnderDragon
            | Species::IronGolem
            | Species::SnowGolem => true,
            Species::Ghast => one_in(20),
            Species::ZombifiedPiglin | Species::Piglin | Species::Hoglin => {
                floor != "minecraft:nether_wart_block"
            }
            Species::Pillager => site.block <= 8,
            Species::Guardian | Species::ElderGuardian => {
                (one_in(20) || site.sky < 15) && water(below)
            }
            // `checkStriderSpawnRules`: над столбом лавы — воздух.
            Species::Strider => {
                let mut y = pos[1];
                let fluid = |p: [i32; 3]| {
                    self.block(p)
                        .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                        .is_some_and(|f| f.kind == crate::fluids::Kind::Lava)
                };
                loop {
                    y += 1;
                    if !fluid([pos[0], y, pos[2]]) {
                        break;
                    }
                }
                self.block([pos[0], y, pos[2]])
                    .is_some_and(|s| self.state_name(s).ends_with("air"))
            }
            Species::Bat => {
                let surface = self.with_world(|w| self.surface_y(w, pos[0], pos[2]));
                surface.is_some_and(|top| pos[1] < top)
                    && one_in(2)
                    && i32::from(mb::raw_brightness(site.sky, site.block, site.darken))
                        <= (rand::random::<u32>() % 4) as i32
            }
            Species::GlowSquid => {
                pos[1] <= sea - 33 && mb::raw_brightness(site.sky, site.block, 0) == 0 && water(pos)
            }
            _ if species.category().is_water() => {
                let above = [pos[0], pos[1] + 1, pos[2]];
                (sea - 13..=sea).contains(&pos[1]) && water(below) && water(above)
            }
            _ if species.category() == Category::Monster => dark(),
            _ if species.category() == Category::Creature => {
                // `SkeletonHorse.checkSkeletonHorseSpawnRules`: спавнеру хватает света.
                if species == Species::SkeletonHorse {
                    return site.ignore_light || mb::bright_enough(site.sky, site.block);
                }
                let biome = self.biome_name_at(pos);
                self.animal_spawn_rules(
                    species,
                    floor,
                    pos,
                    biome.as_deref(),
                    if site.ignore_light {
                        (15, 15)
                    } else {
                        (site.sky, site.block)
                    },
                )
            }
            _ => true,
        }
    }

    /// `SpawnEggItem.useOn` по спавнеру: `None` — это не спавнер, `Some(false)` —
    /// спавнеры выключены правилом.
    pub(super) fn set_spawner_mob(&self, pos: [i32; 3], species: Species) -> Option<bool> {
        let block = self.block(pos)?;
        let trial = match self.state_name(block) {
            trial_blocks::MOB_SPAWNER => false,
            trial_blocks::SPAWNER_ID => true,
            _ => return None,
        };
        if !self.rule_flag("spawner_blocks_work") {
            return Some(false);
        }
        let entity = Tag::Compound(Compound::from([(
            "id".into(),
            Tag::String(species.name().into()),
        )]));
        if trial {
            self.override_trial_mob(pos, entity);
        } else {
            self.save_trial_entity(pos, trial_blocks::MOB_SPAWNER_ENTITY, true, |c| {
                let mut data = match c.remove("SpawnData") {
                    Some(Tag::Compound(data)) => data,
                    _ => Compound::new(),
                };
                // Прежние поля сущности остаются: меняется только `id`.
                match data.get_mut("entity") {
                    Some(Tag::Compound(old)) => {
                        old.insert("id".into(), Tag::String(species.name().into()));
                    }
                    _ => {
                        data.insert("entity".into(), entity);
                    }
                }
                c.insert("SpawnData".into(), Tag::Compound(data));
            });
        }
        self.trial_block_changed(pos);
        self.emit_game_event(pos.map(|v| f64::from(v) + 0.5), "block_change");
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Compound {
        Compound::from([(
            "entity".into(),
            Tag::Compound(Compound::from([("id".into(), Tag::String(id.into()))])),
        )])
    }

    #[test]
    fn countdown_waits_and_minus_one_rolls_a_delay() {
        let mut s = SpawnerState {
            delay: 2,
            ..SpawnerState::default()
        };
        assert!(!s.countdown());
        assert!(!s.countdown());
        assert!(s.countdown(), "ноль — пора");
        assert!(s.countdown(), "без удачи задержка остаётся нулевой");
        s.delay = -1;
        assert!(!s.countdown());
        assert!((199..799).contains(&s.delay), "{}", s.delay);
    }

    #[test]
    fn reset_keeps_the_upper_bound_out_and_picks_the_next_mob() {
        let mut s = SpawnerState {
            potentials: vec![
                (1, entry("minecraft:zombie")),
                (3, entry("minecraft:spider")),
            ],
            ..SpawnerState::default()
        };
        s.reset(0.0, 0.0);
        assert_eq!(s.delay, 200);
        assert_eq!(s.spawn_data, Some(entry("minecraft:zombie")));
        s.reset(0.999_999, 0.26);
        assert_eq!(s.delay, 799);
        assert_eq!(s.spawn_data, Some(entry("minecraft:spider")));
        s.max_delay = 100;
        s.reset(0.5, 0.5);
        assert_eq!(s.delay, 200, "верхняя граница ниже нижней");
    }

    #[test]
    fn current_mob_stays_until_the_next_delay() {
        let mut s = SpawnerState {
            spawn_data: Some(entry("minecraft:pig")),
            potentials: vec![(1, entry("minecraft:cow"))],
            ..SpawnerState::default()
        };
        assert_eq!(s.next_data(0.0), entry("minecraft:pig"));
        s.reset(0.0, 0.0);
        assert_eq!(s.next_data(0.0), entry("minecraft:cow"));
    }

    #[test]
    fn player_range_is_measured_from_the_block_centre() {
        let s = SpawnerState::default();
        assert!(s.near([0, 0, 0], &[[16.4, 0.5, 0.5]]));
        assert!(!s.near([0, 0, 0], &[[16.5, 0.5, 0.5]]));
        assert!(!s.near([0, 0, 0], &[]));
    }

    #[test]
    fn light_limits_read_every_form() {
        let rules = Compound::from([
            ("a".into(), Tag::Int(7)),
            (
                "b".into(),
                Tag::Compound(Compound::from([("max_inclusive".into(), Tag::Int(4))])),
            ),
            ("c".into(), Tag::IntArray(vec![2, 9])),
        ]);
        assert_eq!(light_limit(&rules, "a"), (7, 7));
        assert_eq!(light_limit(&rules, "b"), (0, 4));
        assert_eq!(light_limit(&rules, "c"), (2, 9));
        assert_eq!(light_limit(&rules, "d"), (0, 15));
    }

    #[test]
    fn spawner_state_reads_nbt_and_picks_weighted_data() {
        let zombie = Compound::from([("id".into(), Tag::String("minecraft:zombie".into()))]);
        let skeleton = Compound::from([(
            "entity".into(),
            Tag::Compound(Compound::from([(
                "id".into(),
                Tag::String("minecraft:skeleton".into()),
            )])),
        )]);
        let c = Compound::from([
            ("Delay".into(), Tag::Short(7)),
            ("MinSpawnDelay".into(), Tag::Short(20)),
            ("MaxSpawnDelay".into(), Tag::Short(40)),
            ("SpawnCount".into(), Tag::Short(2)),
            ("MaxNearbyEntities".into(), Tag::Short(3)),
            ("RequiredPlayerRange".into(), Tag::Short(9)),
            ("SpawnRange".into(), Tag::Short(2)),
            ("SpawnData".into(), Tag::Compound(zombie)),
            (
                "SpawnPotentials".into(),
                Tag::List(vec![
                    Tag::Compound(Compound::from([
                        ("weight".into(), Tag::Int(1)),
                        ("data".into(), Tag::Compound(skeleton.clone())),
                    ])),
                    Tag::Compound(Compound::from([
                        ("weight".into(), Tag::Int(3)),
                        ("data".into(), Tag::Compound(skeleton)),
                    ])),
                ]),
            ),
        ]);
        let mut s = SpawnerState::load(&c);
        assert_eq!(
            (
                s.delay,
                s.min_delay,
                s.max_delay,
                s.spawn_count,
                s.max_nearby,
                s.required_player_range,
                s.spawn_range
            ),
            (7, 20, 40, 2, 3, 9, 2)
        );
        assert_eq!(
            spawner_entity(&s.next_data(0.0)).unwrap().0,
            crate::mobs::Species::Zombie
        );
        s.reset(0.0, 0.0);
        let next = s.next_data(0.0);
        assert_eq!(
            spawner_entity(&next).unwrap().0,
            crate::mobs::Species::Skeleton
        );
        let mut back = Compound::new();
        s.save(&mut back);
        assert_eq!(SpawnerState::load(&back).spawn_count, 2);
    }
}
