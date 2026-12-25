//! Рейды (`net.minecraft.world.entity.raid.Raid`): Bad Omen у деревни
//! запускает волны разбойников; после последней волны герои получают
//! `hero_of_the_village`, статистику `raid_win` и достижение.
//!
//! Состав волн взят из ванильного `Raid.RaiderType`: базовые количества по
//! таблицам `spawnsPerWaveBeforeBonus`, плюс вероятностные добавки по
//! сложности (`getPotentialBonusSpawns`); при уровне Bad Omen II и выше
//! добавляется бонусная волна силой финальной. Ездовые разбойники на
//! раввагерах, знамя капитана и лечение ведьмами реализованы.

use super::*;
use crate::mobs::dist2;
use std::collections::{HashMap, HashSet};

/// `Raid.RAID_TIMEOUT_TICKS`.
const RAID_TIMEOUT_TICKS: i64 = 48_000;
/// `Raid.DEFAULT_PRE_RAID_TICKS`: зарядка бара и пауза между волнами.
const PRE_RAID_TICKS: i64 = 300;
/// `Raid.POST_RAID_TICK_LIMIT`.
const POST_RAID_TICK_LIMIT: i32 = 40;
/// `Raid.MAX_CELEBRATION_TICKS` — бар «победа» висит 30 секунд.
const MAX_CELEBRATION_TICKS: i32 = 600;
/// `Raid.HERO_OF_THE_VILLAGE_DURATION`.
const HERO_OF_THE_VILLAGE_DURATION: i32 = 48_000;

/// `VillageSiege`: 20 зомби, `nextSpawnTime` 2 тика, проверка ночи.
fn siege_night(day_time: i64) -> bool {
    (13_000..23_000).contains(&day_time.rem_euclid(24_000))
}

#[derive(Default)]
pub(super) struct SiegeState {
    center: Option<[i32; 3]>,
    remaining: i32,
    next: i32,
    /// Ночь, для которой бросок 1/10 уже сделан.
    rolled: i64,
}

/// `PatrolSpawner`: тики до следующей попытки спавна патруля.
#[derive(Default)]
pub(super) struct PatrolState {
    next_tick: i32,
}

/// `PatrolSpawner.tick`: следующий срок через `12000 + nextInt(1200)`.
fn patrol_reschedule(now: i32, roll: u32) -> i32 {
    now + 12_000 + (roll % 1_200) as i32
}

/// `PatrolSpawner`: смещение на `24 + nextInt(24)` блоков со знаком.
fn patrol_offset(roll: u32, negative: bool) -> i32 {
    let distance = 24 + (roll % 24) as i32;
    if negative { -distance } else { distance }
}

/// `PatrolSpawner`: `ceil(effectiveDifficulty) + 1` пиллагеров.
fn patrol_member_count(difficulty: u8) -> i32 {
    f64::from(difficulty).ceil() as i32 + 1
}

/// `CAN_PILLAGER_PATROL_SPAWN` (`timeline/early_game.json`): с 120000 тиков.
fn patrol_time_ok(game_time: i64) -> bool {
    game_time >= 120_000
}

/// `Raider.aiStep`: условия попытки вступить в существующий рейд.
fn raider_join_ready(can_join: bool, has_raid: bool, tick_count: i32, no_action: i32) -> bool {
    can_join && !has_raid && no_action <= 2400 && tick_count.rem_euclid(20) == 0
}

/// `Raids.getNearbyRaid(pos, 96)`: текущий рейд в 96 блоках.
fn raid_join_in_range(center: [f64; 3], pos: [f64; 3]) -> bool {
    dist2(center, pos) < 96.0 * 96.0
}

/// `Raid.updateRaiders`: нужно ли убрать разбойника из учёта рейда.
#[allow(clippy::too_many_arguments)]
fn raid_raider_should_remove(
    center: [f64; 3],
    pos: Option<[f64; 3]>,
    other_dim: bool,
    tick_count: i32,
    no_action: i32,
    in_village: bool,
    ticks_outside: &mut u16,
) -> bool {
    if other_dim {
        return true;
    }
    let Some(pos) = pos else {
        return tick_count > 600;
    };
    if dist2(center, pos) >= 12_544.0 {
        return true;
    }
    if tick_count <= 600 {
        return false;
    }
    if !in_village && no_action > 2400 {
        *ticks_outside = ticks_outside.saturating_add(1);
    }
    *ticks_outside >= 30
}

/// Виды разбойников (`Raid.RaiderType`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RaiderKind {
    Vindicator,
    Evoker,
    Pillager,
    Witch,
    Ravager,
}

#[chunkwake_units::own_unit]
impl RaiderKind {
    /// Значения из `spawnsPerWaveBeforeBonus` (индекс — номер волны).
    fn wave_counts(self) -> [i32; 8] {
        match self {
            RaiderKind::Vindicator => [0, 0, 2, 0, 1, 4, 2, 5],
            RaiderKind::Evoker => [0, 0, 0, 0, 0, 1, 1, 2],
            RaiderKind::Pillager => [0, 4, 3, 3, 4, 4, 4, 2],
            RaiderKind::Witch => [0, 0, 0, 0, 3, 0, 0, 1],
            RaiderKind::Ravager => [0, 0, 0, 1, 0, 1, 0, 2],
        }
    }

    fn species(self) -> crate::mobs::Species {
        match self {
            RaiderKind::Vindicator => crate::mobs::Species::Vindicator,
            RaiderKind::Evoker => crate::mobs::Species::Evoker,
            RaiderKind::Pillager => crate::mobs::Species::Pillager,
            RaiderKind::Witch => crate::mobs::Species::Witch,
            RaiderKind::Ravager => crate::mobs::Species::Ravager,
        }
    }
}

/// Порядок обхода `RaiderType.VALUES`.
const RAIDER_KINDS: [RaiderKind; 5] = [
    RaiderKind::Vindicator,
    RaiderKind::Evoker,
    RaiderKind::Pillager,
    RaiderKind::Witch,
    RaiderKind::Ravager,
];

/// Активный рейд (центр деревни, волна, живые разбойники).
pub(super) struct Raid {
    /// `Raid.getId`: совпадает с NBT `RaidId` разбойников.
    pub id: i32,
    pub dim: Dimension,
    pub center: [f64; 3],
    /// `groupsSpawned`.
    pub groups: i32,
    /// `numGroups` (3/5/7 по сложности).
    pub num_groups: i32,
    /// `raidOmenLevel` (усиление Bad Omen + 1).
    pub omen_level: i32,
    /// UUID разбойников текущей волны.
    pub raiders: Vec<u128>,
    /// `Raider.ticksOutsideRaid` по UUID.
    pub(super) ticks_outside: HashMap<u128, u16>,
    /// `raidCooldownTicks`: 300 до первой волны и между волнами.
    pub cooldown: i64,
    /// `ticksActive` (по нему же таймаут рейда).
    pub ticks: i64,
    /// `postRaidTicks`.
    pub post_raid: i32,
    /// `celebrationTicks` после победы/поражения.
    pub celebration: i32,
    /// `Raid.Status.LOSS`: деревня исчезла после первой волны.
    pub loss: bool,
    /// `heroesOfTheVillage`: игроки, убившие разбойника.
    pub heroes: HashSet<Uuid>,
    /// UUID босс-бара (`Raid.raidBossBar`).
    bar: Uuid,
    /// Игроки, которым сейчас показан бар.
    bar_players: HashSet<Uuid>,
    /// Суммарное здоровье разбойников текущей волны (`totalHealth`).
    pub(super) wave_health: f32,
    /// Последний отправленный прогресс.
    bar_progress: f32,
    /// Последнее показанное число оставшихся (для имени бара).
    bar_remaining: i32,
}

/// `Raid.getBannerComponentPatch`: восемь слоёв знамени капитана
/// (`BannerPatterns` + `DyeColor` ID).
const OMINOUS_BANNER_LAYERS: [(&str, i32); 8] = [
    ("minecraft:rhombus", 9),
    ("minecraft:stripe_bottom", 8),
    ("minecraft:stripe_center", 7),
    ("minecraft:border", 8),
    ("minecraft:stripe_middle", 15),
    ("minecraft:half_horizontal", 8),
    ("minecraft:circle", 8),
    ("minecraft:border", 15),
];

/// Слои знамени по именам: неизвестные шаблоны пропускаются
/// (`addIfRegistered`).
fn ominous_banner_layers(patterns: &HashMap<String, i32>) -> Vec<(i32, i32)> {
    OMINOUS_BANNER_LAYERS
        .iter()
        .filter_map(|(name, color)| Some((*patterns.get(*name)?, *color)))
        .collect()
}

/// `Raid.spawnGroup`: наездник раввагера по номеру группы и индексу.
fn ravager_rider(group_number: i32, ravager_index: i32) -> Option<crate::mobs::Species> {
    if group_number == 5 {
        Some(crate::mobs::Species::Pillager)
    } else if group_number >= 7 {
        Some(if ravager_index == 0 {
            crate::mobs::Species::Evoker
        } else {
            crate::mobs::Species::Vindicator
        })
    } else {
        None
    }
}

#[chunkwake_units::own_unit]
impl Raid {
    /// Строка для Bukkit `Raid`: `id x y z омен тики статус волна волн
    /// здоровье герои разбойники`.
    pub(super) fn line(&self) -> String {
        fn list(ids: impl Iterator<Item = Uuid>) -> String {
            let all: Vec<String> = ids.map(|u| u.to_string()).collect();
            if all.is_empty() {
                "-".into()
            } else {
                all.join(",")
            }
        }
        let status = match (self.celebration > 0, self.loss) {
            (false, _) => "ONGOING",
            (true, true) => "LOSS",
            (true, false) => "VICTORY",
        };
        let [x, y, z] = self.center;
        format!(
            "{} {x} {y} {z} {} {} {status} {} {} {} {} {}",
            self.id,
            self.omen_level,
            self.ticks,
            self.groups,
            self.num_groups,
            self.wave_health * self.bar_progress.clamp(0.0, 1.0),
            list(self.heroes.iter().copied()),
            list(self.raiders.iter().map(|&u| Uuid::from_u128(u))),
        )
    }
}

#[own_unit]
impl PlayPlan {
    /// `PoiManager.getInRange` по кроватям (`minecraft:home`).
    fn raid_bed_near(&self, origin: [i32; 3], radius: i32) -> bool {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if *kind != "minecraft:home" {
                    continue;
                }
                let d = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if d <= (radius as i64).pow(2) {
                    return true;
                }
            }
        }
        false
    }

    /// UUID босс-бара рейда: уникальный для каждого запуска.
    fn raid_bar_uuid(&self) -> Uuid {
        let n = self.next_entity_id.fetch_add(1, Ordering::Relaxed) as u128;
        Uuid::from_u128(0x7261_6964_5a1d_4e70_8000_0000_0000_0000 ^ n)
    }

    /// `Raid.getNumGroups`: 3/5/7 волн, на мирной — 0.
    fn raid_num_groups(&self) -> i32 {
        match self.difficulty() {
            survival::Difficulty::Easy => 3,
            survival::Difficulty::Normal => 5,
            survival::Difficulty::Hard => 7,
            survival::Difficulty::Peaceful => 0,
        }
    }

    /// `Raid.updateBossbar`: доля живого здоровья текущей волны.
    fn raid_bar_progress(raid: &Raid, alive_health: f32) -> f32 {
        if raid.wave_health > 0.0 {
            (alive_health / raid.wave_health).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// `RaiderType` плюс `getPotentialBonusSpawns`.
    fn raid_group_counts(&self, group_number: i32, bonus_group: bool) -> Vec<(RaiderKind, i32)> {
        let difficulty = self.difficulty();
        let easy = difficulty == survival::Difficulty::Easy;
        let normal = difficulty == survival::Difficulty::Normal;
        let index = if bonus_group {
            self.raid_num_groups()
        } else {
            group_number
        }
        .clamp(0, 7) as usize;
        let next = |n: u32| -> i32 {
            if n == 0 {
                0
            } else {
                (rand::random::<u32>() % n) as i32
            }
        };
        let mut out = Vec::new();
        for kind in RAIDER_KINDS {
            let base = kind.wave_counts()[index];
            let extra = match kind {
                // `WITCH`: не на Easy, с 3-й волны кроме 4-й.
                RaiderKind::Witch => {
                    if !easy && group_number > 2 && group_number != 4 {
                        next(2)
                    } else {
                        0
                    }
                }
                // `VINDICATOR`/`PILLAGER`: Easy 0..1, Normal 0..1, Hard 0..2.
                RaiderKind::Vindicator | RaiderKind::Pillager => {
                    next(if normal || easy { 2 } else { 3 })
                }
                // `RAVAGER`: только в бонусной волне и не на Easy.
                RaiderKind::Ravager => {
                    if !easy && bonus_group {
                        next(2)
                    } else {
                        0
                    }
                }
                RaiderKind::Evoker => 0,
            };
            let count = base + extra;
            if count > 0 {
                out.push((kind, count));
            }
        }
        out
    }

    /// `Raid.createOrExtendRaid`: первый игрок с Bad Omen у деревни.
    fn raid_start(&self, uuid: Uuid, center: [f64; 3], omen_level: i32) {
        let num_groups = self.raid_num_groups();
        if num_groups == 0 {
            return;
        }
        let raid = Raid {
            id: self.next_entity_id.fetch_add(1, Ordering::Relaxed),
            dim: Dimension::Overworld,
            center,
            groups: 0,
            num_groups,
            omen_level,
            raiders: Vec::new(),
            ticks_outside: HashMap::new(),
            cooldown: PRE_RAID_TICKS,
            ticks: 0,
            post_raid: 0,
            celebration: 0,
            loss: false,
            heroes: HashSet::new(),
            bar: self.raid_bar_uuid(),
            bar_players: HashSet::new(),
            wave_health: 0.0,
            bar_progress: -1.0,
            bar_remaining: -1,
        };
        if self.veto(Event::RaidTrigger, uuid, || raid.line()) {
            return;
        }
        self.raids.lock().unwrap().push(raid);
        // `absorbRaidOmen`: статистика только до первой волны.
        self.award_stat(uuid, "minecraft:custom", "minecraft:raid_trigger", 1);
        // `Raid.absorbRaidOmen`: снимается только Bad Omen, остальные
        // эффекты остаются.
        self.push_control(
            uuid,
            Control::ClearEffect {
                id: self.survival.effects.get("minecraft:bad_omen").copied(),
                command: false,
            },
        );
    }

    /// Спавн одной волны: `Raid.spawnGroup`.
    ///
    /// Возвращает UUID разбойников и суммарное здоровье волны.
    fn raid_spawn_group(
        &self,
        raid_id: i32,
        center: [f64; 3],
        group_number: i32,
        bonus_group: bool,
    ) -> (Vec<u128>, f32) {
        let counts = self.raid_group_counts(group_number, bonus_group);
        let total: i32 = counts.iter().map(|(_, n)| n).sum();
        if total == 0 {
            return (Vec::new(), 0.0);
        }
        let (x, z) = (center[0].floor() as i32, center[2].floor() as i32);
        let base = center[1].floor() as i32;
        let ground = (0..8)
            .rev()
            .find(|dy| {
                self.block([x, base + dy, z])
                    .is_some_and(|s| !self.state_name(s).ends_with(":air"))
            })
            .map_or(base, |dy| base + dy + 1);
        let mut out = Vec::new();
        let mut health = 0.0;
        let mut index = 0i32;
        let mut leader_set = false;
        let mut leader_packet: Option<(i32, Stack)> = None;
        let mut ravagers = 0i32;
        let mut passengers: Vec<(i32, i32)> = Vec::new();
        for (kind, count) in counts {
            for _ in 0..count {
                let angle = f64::from(index) * std::f64::consts::TAU / f64::from(total);
                index += 1;
                let pos = [
                    center[0] + angle.cos() * 6.0,
                    f64::from(ground),
                    center[2] + angle.sin() * 6.0,
                ];
                if let Some(id) =
                    self.spawn_mob_with(kind.species(), pos, 0.0f32, false, Some("RAID"), |m| {
                        m.raider_wave = group_number;
                        m.raider_can_join = true;
                        m.raider_raid_id = Some(raid_id);
                    })
                {
                    // `Raid.spawnGroup`: на раввагера сажаем наездника —
                    // пиллагера на Normal-волне (5) или эвокера/виндикатора
                    // на Hard (7+).
                    if kind == RaiderKind::Ravager {
                        let rider = ravager_rider(group_number, ravagers);
                        ravagers += 1;
                        if let Some(species) = rider
                            && let Some(rider_id) = self.spawn_mob_with(
                                species,
                                [pos[0], pos[1] + 1.6, pos[2]],
                                0.0f32,
                                false,
                                Some("RAID"),
                                |m| {
                                    m.raider_wave = group_number;
                                    m.raider_can_join = true;
                                    m.raider_raid_id = Some(raid_id);
                                },
                            )
                        {
                            let mut mobs = self.sim().mobs.lock().unwrap();
                            if let Some(rider) = mobs.get_mut(&rider_id) {
                                rider.set_vehicle(Some(id));
                                rider.mob.pos = [pos[0], pos[1] + 1.6, pos[2]];
                                rider.mob.no_gravity = false;
                                out.push(rider.mob.uuid);
                                health += rider.mob.health;
                            }
                            passengers.push((id, rider_id));
                        }
                    }
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(entry) = mobs.get_mut(&id) else {
                        continue;
                    };
                    // `Raid.spawnGroup` → `setLeader`: знамя в HEAD и шанс
                    // дропа 2.0 (выпадает всегда).
                    if !leader_set {
                        leader_set = true;
                        let banner = self.ominous_banner();
                        entry.mob.raid_leader = true;
                        entry.mob.equipment[5] = banner;
                        entry.mob.drop_chances[5] = 2.0;
                        if let Some(banner) = banner {
                            leader_packet = Some((id, banner));
                        }
                    }
                    out.push(entry.mob.uuid);
                    health += entry.mob.health;
                }
            }
        }
        for (vehicle, passenger) in passengers {
            self.hub.send_about(
                vehicle,
                play::set_passengers(self.ids.set_passengers, vehicle, &[passenger]),
            );
        }
        // Спавн уже отправлен `spawn_mob`; знамя в HEAD — отдельным пакетом.
        if let Some((id, banner)) = leader_packet {
            self.hub.send_about(
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(4, Some(banner))]),
            );
        }
        (out, health)
    }

    /// `Raid.getOminousBannerInstance`: белое знамя с восемью узорами.
    pub(super) fn ominous_banner(&self) -> Option<Stack> {
        let item = self.item_id("minecraft:white_banner")?;
        let extra = chunkwake_protocol::components::Extra {
            custom_name: Some(r#"{"translate":"block.minecraft.ominous_banner"}"#.to_owned()),
            banner_patterns: ominous_banner_layers(&self.survival.banner_patterns),
            ..Default::default()
        };
        Some(Stack {
            extra: chunkwake_protocol::components::intern(extra),
            ..Stack::new(item, 1)
        })
    }

    /// `Raid.hasMoreWaves`: бонусная волна при Bad Omen II и выше.
    fn raid_has_more_waves(raid: &Raid) -> bool {
        if raid.omen_level > 1 {
            raid.groups <= raid.num_groups
        } else {
            raid.groups < raid.num_groups
        }
    }

    /// Игрок убил разбойника: `Raider.die` → `addHeroOfTheVillage`.
    pub(super) fn raid_hero(&self, player: Uuid, mob: u128) {
        for raid in self.raids.lock().unwrap().iter_mut() {
            if raid.raiders.contains(&mob) {
                raid.heroes.insert(player);
            }
        }
    }

    /// Пересчёт видимых игроков и рассылка пакетов босс-бара.
    #[allow(clippy::type_complexity)]
    fn raid_bossbar(
        &self,
        raid: &mut Raid,
        players: &[(Uuid, [f64; 3], Dimension)],
        packets: &mut Vec<(Uuid, Vec<u8>)>,
    ) {
        let in_range: HashSet<Uuid> = players
            .iter()
            .filter(|(_, pos, dim)| *dim == raid.dim && dist2(*pos, raid.center) <= 32.0 * 32.0)
            .map(|(uuid, _, _)| *uuid)
            .collect();
        let lost: Vec<Uuid> = raid.bar_players.difference(&in_range).copied().collect();
        for uuid in lost {
            raid.bar_players.remove(&uuid);
            packets.push((
                uuid,
                chunkwake_protocol::play::boss_event_remove(self.ids.boss_event, raid.bar),
            ));
        }
        let progress = raid.bar_progress.max(0.0);
        for uuid in in_range {
            if raid.bar_players.insert(uuid) {
                packets.push((
                    uuid,
                    chunkwake_protocol::play::boss_event_add(
                        self.ids.boss_event,
                        raid.bar,
                        &serde_json::json!({"translate": "event.minecraft.raid"}),
                        progress,
                        0,
                        2,
                        0,
                    ),
                ));
            }
        }
    }

    /// Тик рейдов: старт по Bad Omen у кроватей, волны, босс-бар, победа.
    /// `VillageSiege.tick`: ночью раз в ночь бросок 1/10, затем 20 зомби
    /// вокруг деревни по одному раз в 2 тика.
    pub(super) fn siege_tick(&self) {
        if self.difficulty() == survival::Difficulty::Peaceful {
            *self.siege.lock().unwrap() = SiegeState::default();
            return;
        }
        let night = siege_night(self.day_time.load(Ordering::Relaxed));
        let mut siege = self.siege.lock().unwrap();
        if !night {
            *siege = SiegeState::default();
            return;
        }
        if siege.center.is_none() {
            let night_index = self.day_time.load(Ordering::Relaxed).div_euclid(24_000);
            if siege.rolled == night_index {
                return;
            }
            siege.rolled = night_index;
            if !rand::random::<u8>().is_multiple_of(10) {
                return;
            }
            let players: Vec<[f64; 3]> = self
                .live
                .lock()
                .unwrap()
                .values()
                .filter(|l| l.dimension == Dimension::Overworld)
                .map(|l| l.pos)
                .collect();
            'players: for pos in players {
                let feet = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                if !self.raid_bed_near(feet, 32) {
                    continue;
                }
                for _ in 0..10 {
                    let angle = rand::random::<f32>() * std::f32::consts::TAU;
                    let center = [
                        feet[0] + (angle.cos() * 32.0) as i32,
                        feet[1],
                        feet[2] + (angle.sin() * 32.0) as i32,
                    ];
                    if self
                        .with_world(|w| self.surface_y(w, center[0], center[2]))
                        .is_some()
                    {
                        siege.center = Some(center);
                        siege.remaining = 20;
                        siege.next = 0;
                        break 'players;
                    }
                }
            }
            return;
        }
        let Some(center) = siege.center else {
            return;
        };
        if siege.next > 0 {
            siege.next -= 1;
            return;
        }
        siege.next = 2;
        if siege.remaining <= 0 {
            *siege = SiegeState::default();
            return;
        }
        let x = center[0] + rand::random::<i32>().rem_euclid(17) - 8;
        let z = center[2] + rand::random::<i32>().rem_euclid(17) - 8;
        let Some(y) = self.with_world(|w| self.surface_y(w, x, z)) else {
            return;
        };
        let at = [x, y, z];
        if self.raid_bed_near(at, 32) && self.place_fits(crate::mobs::Species::Zombie, at) {
            let _ = self.spawn_mob(
                crate::mobs::Species::Zombie,
                [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                rand::random::<f32>() * 360.0,
                false,
                Some("VILLAGE_INVASION"),
            );
            siege.remaining -= 1;
        }
    }

    /// `PatrolSpawner.tick`: раз в 12000–13199 тиков днём пытается поднять
    /// патруль пиллагеров в 24–47 блоках от случайного игрока вне деревни.
    pub(super) fn patrol_tick(&self) {
        if self.difficulty() == survival::Difficulty::Peaceful
            || !self.vars.flag("spawn_patrols")
            || !self.vars.flag("spawn_mobs")
            || !self.vars.flag("spawn_monsters")
        {
            return;
        }
        with_dim(Dimension::Overworld, || {
            if !patrol_time_ok(self.game_time.load(Ordering::Relaxed)) {
                return;
            }
            let weather = self.vars.weather();
            if self.sky_darken_now(Dimension::Overworld, weather.rain, weather.thunder) >= 4 {
                return;
            }
            {
                let mut patrol = self.patrol.lock().unwrap();
                patrol.next_tick -= 1;
                if patrol.next_tick > 0 {
                    return;
                }
                patrol.next_tick = patrol_reschedule(patrol.next_tick, rand::random());
            }
            if !rand::random::<u32>().is_multiple_of(5) {
                return;
            }
            let players: Vec<([f64; 3], u8)> = self
                .live
                .lock()
                .unwrap()
                .values()
                .filter(|p| p.dimension == Dimension::Overworld)
                .map(|p| (p.pos, p.game_mode))
                .collect();
            if players.is_empty() {
                return;
            }
            let (ppos, mode) = players[rand::random::<usize>() % players.len()];
            if mode == 3 {
                return;
            }
            let feet = [
                ppos[0].floor() as i32,
                ppos[1].floor() as i32,
                ppos[2].floor() as i32,
            ];
            if self.raid_bed_near(feet, 32) {
                return;
            }
            let mut pos = [
                feet[0] + patrol_offset(rand::random(), rand::random()),
                feet[1],
                feet[2] + patrol_offset(rand::random(), rand::random()),
            ];
            let loaded = self.with_world(|w| {
                [(pos[0] - 10, pos[2] - 10), (pos[0] + 10, pos[2] + 10)]
                    .iter()
                    .all(|&(x, z)| w.block([x, feet[1], z]).is_some())
            });
            if !loaded {
                return;
            }
            let count = patrol_member_count(self.difficulty().id());
            for i in 0..count {
                let Some(y) = self.with_world(|w| self.surface_y(w, pos[0], pos[2])) else {
                    break;
                };
                pos[1] = y;
                let ok = self.spawn_patrol_member(pos, i == 0);
                if i == 0 && !ok {
                    break;
                }
                pos[0] += rand::random::<i32>().rem_euclid(5) - rand::random::<i32>().rem_euclid(5);
                pos[2] += rand::random::<i32>().rem_euclid(5) - rand::random::<i32>().rem_euclid(5);
            }
        });
    }

    fn spawn_patrol_member(&self, at: [i32; 3], leader: bool) -> bool {
        if !self.place_fits(crate::mobs::Species::Pillager, at)
            || !self.with_world(|w| w.block_light_at(at).unwrap_or(0) <= 8)
        {
            return false;
        }
        let yaw = rand::random::<f32>() * 360.0;
        let patrol_target = leader.then(|| {
            [
                at[0] - 500 + rand::random::<i32>().rem_euclid(1000),
                at[1],
                at[2] - 500 + rand::random::<i32>().rem_euclid(1000),
            ]
        });
        self.spawn_mob_with(
            crate::mobs::Species::Pillager,
            [
                f64::from(at[0]) + 0.5,
                f64::from(at[1]),
                f64::from(at[2]) + 0.5,
            ],
            yaw,
            false,
            Some("PATROL"),
            |m| {
                if leader {
                    m.patrol_leader = true;
                    m.patrol_target = patrol_target;
                }
            },
        )
        .is_some()
    }

    pub(super) fn raid_tick(&self) {
        if self.difficulty() == survival::Difficulty::Peaceful {
            // Мирная сложность снимает рейды вместе с их барами.
            let old: Vec<Raid> = std::mem::take(&mut *self.raids.lock().unwrap());
            for raid in old {
                self.notify_event(Event::Raid, Uuid::nil(), || {
                    format!("STOP PEACE\n{}", raid.line())
                });
                for uuid in raid.bar_players {
                    self.send_to(
                        uuid,
                        chunkwake_protocol::play::boss_event_remove(self.ids.boss_event, raid.bar),
                    );
                }
            }
            return;
        }
        with_dim(Dimension::Overworld, || {
            let Some(bad_omen) = self.survival.effects.get("minecraft:bad_omen").copied() else {
                return;
            };
            // 1) Старт новых рейдов.
            let candidates: Vec<(Uuid, [f64; 3], u8)> = self
                .live
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, l)| l.dimension == Dimension::Overworld)
                .filter_map(|(uuid, l)| {
                    l.effects
                        .iter()
                        .find(|e| e.id == bad_omen)
                        .map(|e| (*uuid, l.pos, e.amplifier))
                })
                .collect();
            for (uuid, pos, amplifier) in candidates {
                let feet = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                if !self.raid_bed_near(feet, 32) {
                    continue;
                }
                if self
                    .raids
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|r| dist2(r.center, pos) < 96.0 * 96.0)
                {
                    continue;
                }
                // `Raid.absorbRaidOmen`: усиление + 1, максимум 5.
                let level = (i32::from(amplifier) + 1).clamp(1, 5);
                self.raid_start(uuid, pos, level);
            }

            // 2) Прогресс волн и босс-бар.
            // Рейдов нет — снимок мобов не нужен: раньше он строился каждый
            // тик по всем мобам (SipHash на каждого), а читается только в
            // цикле рейдов ниже.
            if self.raids.lock().unwrap().is_empty() {
                return;
            }
            #[allow(clippy::type_complexity)]
            let (alive, raider_health, raider_info, joinable): (
                HashSet<u128>,
                HashMap<u128, f32>,
                HashMap<u128, ([f64; 3], i32, i32)>,
                Vec<(u128, [f64; 3], f32, i32, i32)>,
            ) = {
                let mobs = self.sim().mobs.lock().unwrap();
                let mut alive = HashSet::new();
                let mut health = HashMap::new();
                let mut info = HashMap::new();
                let mut joinable = Vec::new();
                for entry in mobs.values() {
                    if entry.mob.alive() {
                        alive.insert(entry.mob.uuid);
                        health.insert(entry.mob.uuid, entry.mob.health);
                        info.insert(
                            entry.mob.uuid,
                            (
                                entry.mob.pos,
                                entry.mob.tick_count as i32,
                                entry.mob.no_action as i32,
                            ),
                        );
                        if entry.mob.species.is_raider()
                            && entry.mob.raider_can_join
                            && entry.mob.raider_raid_id.is_none()
                        {
                            joinable.push((
                                entry.mob.uuid,
                                entry.mob.pos,
                                entry.mob.health,
                                entry.mob.tick_count as i32,
                                entry.mob.no_action as i32,
                            ));
                        }
                    }
                }
                (alive, health, info, joinable)
            };
            let other_dim: HashSet<u128> = {
                let mut out = HashSet::new();
                for (dim, state) in &self.dims {
                    if *dim == Dimension::Overworld {
                        continue;
                    }
                    for entry in state.sim.mobs.lock().unwrap().values() {
                        if entry.mob.alive() {
                            out.insert(entry.mob.uuid);
                        }
                    }
                }
                out
            };
            let players: Vec<(Uuid, [f64; 3], Dimension)> = self
                .live
                .lock()
                .unwrap()
                .iter()
                .map(|(uuid, l)| (*uuid, l.pos, l.dimension))
                .collect();
            // `Raider.aiStep`: раз в 20 тиков разбойник вне рейда с правом
            // вступить (`CanJoinRaid`, `noActionTime <= 2400`) присоединяется к
            // активному рейду в 96 блоках и попадает в текущую волну.
            let mut joined = Vec::new();
            {
                let mut raids = self.raids.lock().unwrap();
                for &(uuid, pos, health, tick_count, no_action) in &joinable {
                    if !raider_join_ready(true, false, tick_count, no_action) {
                        continue;
                    }
                    if let Some(raid) = raids.iter_mut().find(|r| {
                        r.celebration == 0
                            && r.groups > 0
                            && r.ticks < RAID_TIMEOUT_TICKS
                            && raid_join_in_range(r.center, pos)
                    }) && !raid.raiders.contains(&uuid)
                    {
                        raid.raiders.push(uuid);
                        raid.wave_health += health;
                        joined.push((uuid, raid.id, raid.groups));
                    }
                }
            }
            if !joined.is_empty() {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for (uuid, raid_id, wave) in joined {
                    if let Some(e) = mobs.values_mut().find(|e| e.mob.uuid == uuid) {
                        e.mob.raider_raid_id = Some(raid_id);
                        e.mob.raider_wave = wave;
                    }
                }
            }
            let mut spawn = Vec::new();
            let mut heroes = Vec::new();
            let mut packets: Vec<(Uuid, Vec<u8>)> = Vec::new();
            let mut cleared_raiders: Vec<u128> = Vec::new();
            // События рейдов уходят после замка.
            let mut notes: Vec<String> = Vec::new();
            let watched = self.event_listens(Event::Raid);
            let mut note = |what: &str, raid: &Raid| {
                if watched {
                    notes.push(format!("{what}\n{}", raid.line()));
                }
            };
            {
                let mut raids = self.raids.lock().unwrap();
                let mut i = 0;
                while i < raids.len() {
                    let raid = &mut raids[i];
                    raid.ticks += 1;
                    if raid.ticks >= RAID_TIMEOUT_TICKS {
                        note("STOP TIMEOUT", raid);
                        cleared_raiders.extend(raid.raiders.iter().copied());
                        for uuid in raid.bar_players.drain() {
                            packets.push((
                                uuid,
                                chunkwake_protocol::play::boss_event_remove(
                                    self.ids.boss_event,
                                    raid.bar,
                                ),
                            ));
                        }
                        raids.remove(i);
                        continue;
                    }
                    // `Raid.tick`: без деревни (`isVillage(center)`) после
                    // первой волны — поражение и 600 тиков праздника, до
                    // первой волны — рейд снимается.
                    if raid.celebration == 0
                        && !self.raid_bed_near(
                            [
                                raid.center[0].floor() as i32,
                                raid.center[1].floor() as i32,
                                raid.center[2].floor() as i32,
                            ],
                            32,
                        )
                    {
                        if raid.groups > 0 {
                            raid.loss = true;
                            raid.celebration = 1;
                            note("FINISH -", raid);
                            for uuid in &raid.bar_players {
                                packets.push((
                                    *uuid,
                                    chunkwake_protocol::play::boss_event_name(
                                        self.ids.boss_event,
                                        raid.bar,
                                        &serde_json::json!({
                                            "translate": "event.minecraft.raid.defeat.full"
                                        }),
                                    ),
                                ));
                                packets.push((
                                    *uuid,
                                    chunkwake_protocol::play::boss_event_progress(
                                        self.ids.boss_event,
                                        raid.bar,
                                        0.0,
                                    ),
                                ));
                            }
                            i += 1;
                            continue;
                        }
                        note("STOP NOT_IN_VILLAGE", raid);
                        cleared_raiders.extend(raid.raiders.iter().copied());
                        for uuid in raid.bar_players.drain() {
                            packets.push((
                                uuid,
                                chunkwake_protocol::play::boss_event_remove(
                                    self.ids.boss_event,
                                    raid.bar,
                                ),
                            ));
                        }
                        raids.remove(i);
                        continue;
                    }
                    // `Raid.updateRaiders`: разбойники дальше 112 блоков,
                    // в другом измерении, пропавшие после 600 тиков или
                    // потерявшие деревню на 30 тиков выбывают из рейда.
                    let mut remove_raiders = Vec::new();
                    for uuid in &raid.raiders {
                        let (pos, tick_count, no_action) = match raider_info.get(uuid) {
                            Some(&(pos, tick, no_action)) => (Some(pos), tick, no_action),
                            None => (None, raid.ticks as i32, 0),
                        };
                        let in_village = pos.is_some_and(|p| {
                            self.raid_bed_near(
                                [
                                    p[0].floor() as i32,
                                    p[1].floor() as i32,
                                    p[2].floor() as i32,
                                ],
                                32,
                            )
                        });
                        let outside = raid.ticks_outside.entry(*uuid).or_insert(0);
                        if raid_raider_should_remove(
                            raid.center,
                            pos,
                            other_dim.contains(uuid),
                            tick_count,
                            no_action,
                            in_village,
                            outside,
                        ) {
                            remove_raiders.push(*uuid);
                        }
                    }
                    for uuid in remove_raiders {
                        raid.raiders.retain(|u| *u != uuid);
                        raid.ticks_outside.remove(&uuid);
                        cleared_raiders.push(uuid);
                    }
                    let alive_health: f32 = raid
                        .raiders
                        .iter()
                        .filter_map(|u| raider_health.get(u).copied())
                        .sum();
                    let alive_count =
                        raid.raiders.iter().filter(|u| alive.contains(u)).count() as i32;

                    if raid.celebration > 0 {
                        // Бар «победа» ещё 600 тиков, затем снять.
                        raid.celebration += 1;
                        if raid.celebration >= MAX_CELEBRATION_TICKS {
                            note("STOP FINISHED", raid);
                            cleared_raiders.extend(raid.raiders.iter().copied());
                            for uuid in raid.bar_players.drain() {
                                packets.push((
                                    uuid,
                                    chunkwake_protocol::play::boss_event_remove(
                                        self.ids.boss_event,
                                        raid.bar,
                                    ),
                                ));
                            }
                            raids.remove(i);
                            continue;
                        }
                        Self::raid_bossbar(self, raid, &players, &mut packets);
                        if raid.celebration % 20 == 0 {
                            for uuid in &raid.bar_players {
                                packets.push((
                                    *uuid,
                                    chunkwake_protocol::play::boss_event_progress(
                                        self.ids.boss_event,
                                        raid.bar,
                                        0.0,
                                    ),
                                ));
                            }
                        }
                        i += 1;
                        continue;
                    }

                    // Пауза/зарядка бара: 300 тиков до первой волны и между.
                    if alive_count == 0 && raid.cooldown > 0 {
                        raid.cooldown -= 1;
                        raid.bar_progress = ((PRE_RAID_TICKS - raid.cooldown) as f32
                            / PRE_RAID_TICKS as f32)
                            .clamp(0.0, 1.0);
                    } else if alive_count == 0
                        && raid.cooldown == 0
                        && raid.groups > 0
                        && Self::raid_has_more_waves(raid)
                    {
                        // Волна зачищена — снова заряжаем бар.
                        raid.cooldown = PRE_RAID_TICKS;
                        raid.bar_progress = 0.0;
                        raid.bar_remaining = -1;
                        for uuid in &raid.bar_players {
                            packets.push((
                                *uuid,
                                chunkwake_protocol::play::boss_event_name(
                                    self.ids.boss_event,
                                    raid.bar,
                                    &serde_json::json!({"translate": "event.minecraft.raid"}),
                                ),
                            ));
                        }
                    } else {
                        raid.bar_progress = Self::raid_bar_progress(raid, alive_health);
                    }

                    // `shouldSpawnGroup`: пора выпускать следующую волну.
                    if raid.cooldown == 0
                        && alive_count == 0
                        && (raid.groups < raid.num_groups
                            || (raid.groups == raid.num_groups && raid.omen_level > 1))
                    {
                        let bonus_group = raid.groups >= raid.num_groups;
                        spawn.push((i, raid.id, raid.center, raid.groups + 1, bonus_group));
                    }

                    // Победа: финальная волна зачищена, 40 тиков паузы.
                    let final_group = if raid.omen_level > 1 {
                        raid.groups > raid.num_groups
                    } else {
                        raid.groups >= raid.num_groups
                    };
                    if final_group && alive_count == 0 {
                        if raid.post_raid < POST_RAID_TICK_LIMIT {
                            raid.post_raid += 1;
                        } else {
                            let level = raid.omen_level;
                            for hero in raid.heroes.clone() {
                                heroes.push((hero, level));
                            }
                            raid.bar_progress = 0.0;
                            raid.celebration = 1;
                            note("FINISH -", raid);
                            for uuid in &raid.bar_players {
                                packets.push((
                                    *uuid,
                                    chunkwake_protocol::play::boss_event_name(
                                        self.ids.boss_event,
                                        raid.bar,
                                        &serde_json::json!({
                                            "translate": "event.minecraft.raid.victory.full"
                                        }),
                                    ),
                                ));
                                packets.push((
                                    *uuid,
                                    chunkwake_protocol::play::boss_event_progress(
                                        self.ids.boss_event,
                                        raid.bar,
                                        0.0,
                                    ),
                                ));
                            }
                            i += 1;
                            continue;
                        }
                    }

                    // Имя бара при малом числе разбойников.
                    let remaining = if alive_count > 0 && alive_count <= 2 {
                        alive_count
                    } else {
                        -1
                    };
                    if remaining != raid.bar_remaining {
                        raid.bar_remaining = remaining;
                        let name = if remaining > 0 {
                            serde_json::json!({
                                "translate": "event.minecraft.raid",
                                "extra": [{
                                    "text": " - ",
                                }, {
                                    "translate": "event.minecraft.raid.raiders_remaining",
                                    "with": [{"text": remaining.to_string()}],
                                }],
                            })
                        } else {
                            serde_json::json!({"translate": "event.minecraft.raid"})
                        };
                        for uuid in &raid.bar_players {
                            packets.push((
                                *uuid,
                                chunkwake_protocol::play::boss_event_name(
                                    self.ids.boss_event,
                                    raid.bar,
                                    &name,
                                ),
                            ));
                        }
                    }

                    Self::raid_bossbar(self, raid, &players, &mut packets);
                    let progress = raid.bar_progress;
                    for uuid in &raid.bar_players {
                        packets.push((
                            *uuid,
                            chunkwake_protocol::play::boss_event_progress(
                                self.ids.boss_event,
                                raid.bar,
                                progress,
                            ),
                        ));
                    }
                    i += 1;
                }
            }
            if !cleared_raiders.is_empty() {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for e in mobs.values_mut() {
                    if cleared_raiders.contains(&e.mob.uuid) {
                        e.mob.raider_raid_id = None;
                        e.mob.raider_wave = 0;
                    }
                }
            }
            // `Raid.spawnGroup` — уже без удержания замка.
            let spawn: Vec<_> = spawn
                .into_iter()
                .filter(|(index, ..)| *index < self.raids.lock().unwrap().len())
                .collect();
            for (index, raid_id, center, group, bonus) in spawn {
                let (raiders, health) = self.raid_spawn_group(raid_id, center, group, bonus);
                if let Some(raid) = self.raids.lock().unwrap().get_mut(index) {
                    raid.groups = group;
                    raid.raiders = raiders;
                    raid.wave_health = health;
                    raid.bar_progress = 1.0;
                }
                if watched {
                    let line = self.raids.lock().unwrap().get(index).map(Raid::line);
                    notes.extend(line.map(|l| format!("WAVE -\n{l}")));
                }
                self.play_sound(
                    None,
                    "minecraft:event.raid.horn",
                    crate::sounds::NEUTRAL,
                    center,
                    64.0,
                    1.0,
                );
            }
            for (uuid, packet) in packets {
                self.send_to(uuid, packet);
            }
            for text in notes {
                self.notify_event(Event::Raid, Uuid::nil(), || text);
            }
            // 3) Победа: эффект, статистика и достижение героям рейда.
            for (uuid, level) in heroes {
                if let Some(&effect_id) = self.survival.effects.get("minecraft:hero_of_the_village")
                {
                    let mut effect = survival::Effect::plain(
                        effect_id,
                        (level - 1).clamp(0, 4) as u8,
                        HERO_OF_THE_VILLAGE_DURATION,
                    );
                    effect.particles = false;
                    self.push_control(
                        uuid,
                        Control::Effect {
                            effect,
                            force: false,
                            command: false,
                        },
                    );
                }
                self.award_stat(uuid, "minecraft:custom", "minecraft:raid_win", 1);
                self.advancement_hero_of_the_village(uuid);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Базовые количества волн совпадают с `Raid.RaiderType`.
    #[test]
    fn raid_wave_counts_match_vanilla() {
        let counts = |kind: RaiderKind, wave: usize| kind.wave_counts()[wave];
        // Easy (3 волны): 4 пиллера, 2 виндикатора + 3 пиллера, 3 пиллера + раввагер.
        assert_eq!(counts(RaiderKind::Pillager, 1), 4);
        assert_eq!(counts(RaiderKind::Vindicator, 2), 2);
        assert_eq!(counts(RaiderKind::Pillager, 3), 3);
        assert_eq!(counts(RaiderKind::Ravager, 3), 1);
        // Normal (5 волн): ведьмы на 4-й, эвокер на 5-й.
        assert_eq!(counts(RaiderKind::Witch, 4), 3);
        assert_eq!(counts(RaiderKind::Evoker, 5), 1);
        // Hard (7 волн): финальная волна 5 виндикаторов, 2 раввагера.
        assert_eq!(counts(RaiderKind::Vindicator, 7), 5);
        assert_eq!(counts(RaiderKind::Ravager, 7), 2);
        assert_eq!(counts(RaiderKind::Witch, 7), 1);
    }

    /// `Raid.getBannerComponentPatch`: восемь слоёв в ванильном порядке.
    #[test]
    fn ominous_banner_layers_match_vanilla() {
        let patterns: HashMap<String, i32> = [
            ("minecraft:rhombus", 0),
            ("minecraft:stripe_bottom", 1),
            ("minecraft:stripe_center", 2),
            ("minecraft:border", 3),
            ("minecraft:stripe_middle", 4),
            ("minecraft:half_horizontal", 5),
            ("minecraft:circle", 6),
        ]
        .into_iter()
        .map(|(name, id)| (name.to_owned(), id))
        .collect();
        assert_eq!(
            ominous_banner_layers(&patterns),
            vec![
                (0, 9),
                (1, 8),
                (2, 7),
                (3, 8),
                (4, 15),
                (5, 8),
                (6, 8),
                (3, 15),
            ]
        );
        // Неизвестные шаблоны (как `addIfRegistered`) выпадают.
        let only = HashMap::from([("minecraft:border".to_owned(), 3)]);
        assert_eq!(ominous_banner_layers(&only), vec![(3, 8), (3, 15)]);
    }

    /// `Raid.spawnGroup`: раввагеры получают наездников только на
    /// Normal-волне 5 и Hard-волнах 7+.
    #[test]
    fn ravager_riders_match_vanilla() {
        use crate::mobs::Species;
        assert_eq!(ravager_rider(4, 0), None);
        assert_eq!(ravager_rider(5, 0), Some(Species::Pillager));
        assert_eq!(ravager_rider(6, 0), None);
        assert_eq!(ravager_rider(7, 0), Some(Species::Evoker));
        assert_eq!(ravager_rider(7, 1), Some(Species::Vindicator));
    }

    /// Полоса рейда показывает долю живого здоровья текущей волны.
    #[test]
    fn raid_bar_progress_is_health_fraction() {
        let mut r = Raid {
            id: 1,
            dim: Dimension::Overworld,
            center: [0.0; 3],
            groups: 1,
            num_groups: 3,
            omen_level: 1,
            raiders: Vec::new(),
            ticks_outside: HashMap::new(),
            cooldown: 0,
            ticks: 0,
            post_raid: 0,
            celebration: 0,
            loss: false,
            heroes: HashSet::new(),
            bar: Uuid::nil(),
            bar_players: HashSet::new(),
            wave_health: 36.0,
            bar_progress: -1.0,
            bar_remaining: -1,
        };
        assert!((PlayPlan::raid_bar_progress(&r, 36.0) - 1.0).abs() < 1e-6);
        assert!((PlayPlan::raid_bar_progress(&r, 18.0) - 0.5).abs() < 1e-6);
        assert_eq!(PlayPlan::raid_bar_progress(&r, 0.0), 0.0);
        r.wave_health = 0.0;
        assert_eq!(PlayPlan::raid_bar_progress(&r, 10.0), 0.0);
    }

    #[test]
    fn siege_only_rolls_at_night() {
        assert!(!siege_night(0));
        assert!(!siege_night(12_999));
        assert!(siege_night(13_000));
        assert!(siege_night(22_999));
        assert!(!siege_night(23_000));
        assert!(!siege_night(24_000 + 100));
        assert!(siege_night(24_000 + 13_000));
    }

    #[test]
    fn patrol_spawner_timers_offsets_and_counts_match_vanilla() {
        assert_eq!(patrol_reschedule(0, 0), 12_000);
        assert_eq!(patrol_reschedule(0, 1199), 13_199);
        assert_eq!(patrol_reschedule(0, 1200), 12_000);
        assert_eq!(patrol_offset(0, false), 24);
        assert_eq!(patrol_offset(23, true), -47);
        assert_eq!(patrol_offset(24, false), 24);
        assert_eq!(patrol_member_count(1), 2);
        assert_eq!(patrol_member_count(2), 3);
        assert_eq!(patrol_member_count(3), 4);
        assert!(!patrol_time_ok(119_999));
        assert!(patrol_time_ok(120_000));
    }

    #[test]
    fn raider_join_existing_raid_conditions_match_vanilla() {
        assert!(raider_join_ready(true, false, 20, 0));
        assert!(raider_join_ready(true, false, 0, 2400));
        assert!(!raider_join_ready(false, false, 20, 0));
        assert!(!raider_join_ready(true, true, 20, 0));
        assert!(!raider_join_ready(true, false, 21, 0));
        assert!(!raider_join_ready(true, false, 20, 2401));
        let center = [0.0, 64.0, 0.0];
        assert!(raid_join_in_range(center, [95.9, 64.0, 0.0]));
        assert!(!raid_join_in_range(center, [96.0, 64.0, 0.0]));
    }

    #[test]
    fn raid_update_raiders_drops_far_other_dim_and_lost() {
        let center = [0.0, 64.0, 0.0];
        let mut outside = 0u16;
        // Граница `Raid.updateRaiders`: `distSqr >= 12544.0` (112 блоков) выбывает.
        assert!(!raid_raider_should_remove(
            center,
            Some([111.9, 64.0, 0.0]),
            false,
            700,
            0,
            false,
            &mut outside
        ));
        assert!(raid_raider_should_remove(
            center,
            Some([112.0, 64.0, 0.0]),
            false,
            700,
            0,
            false,
            &mut outside
        ));
        assert!(raid_raider_should_remove(
            center,
            Some([1.0, 64.0, 0.0]),
            true,
            10,
            0,
            false,
            &mut outside
        ));
        assert!(!raid_raider_should_remove(
            center,
            None,
            false,
            600,
            0,
            false,
            &mut outside
        ));
        assert!(raid_raider_should_remove(
            center,
            None,
            false,
            601,
            0,
            false,
            &mut outside
        ));
        let mut outside = 0u16;
        for _ in 0..29 {
            assert!(!raid_raider_should_remove(
                center,
                Some([10.0, 64.0, 10.0]),
                false,
                601,
                2401,
                false,
                &mut outside
            ));
        }
        assert!(raid_raider_should_remove(
            center,
            Some([10.0, 64.0, 10.0]),
            false,
            601,
            2401,
            false,
            &mut outside
        ));
        let mut in_village = 0u16;
        assert!(!raid_raider_should_remove(
            center,
            Some([10.0, 64.0, 10.0]),
            false,
            601,
            2401,
            true,
            &mut in_village
        ));
        assert_eq!(in_village, 0);
    }
}
