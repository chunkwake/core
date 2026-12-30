//! Рейды (`net.minecraft.world.entity.raid.Raid`, `Raids`).
//!
//! `bad_omen` в деревне становится `raid_omen`, а тот через 30 секунд
//! начинает рейд. Волны выходят на краю деревни по таблицам
//! `Raid.RaiderType`; после последней герои получают
//! `hero_of_the_village`, статистику `raid_win` и достижение.
//!
//! Тик рейда идёт по копии: появление мобов вызывает события плагинов, а
//! они сами спрашивают мир о рейдах, поэтому замок `raids` в это время
//! свободен.

use super::*;
use std::collections::{HashMap, HashSet};

mod bar;
mod patrol;
mod siege;
mod store;
#[cfg(test)]
mod tests;
mod village;

use bar::{Bar, BarName};
pub(super) use patrol::PatrolState;
pub(super) use siege::SiegeState;
pub(super) use village::Village;
use village::dist_sqr;

/// `Raid.RAID_TIMEOUT_TICKS`.
const RAID_TIMEOUT_TICKS: i64 = 48_000;
/// `Raid.DEFAULT_PRE_RAID_TICKS`: зарядка бара и пауза между волнами.
const PRE_RAID_TICKS: i32 = 300;
/// `Raid.POST_RAID_TICK_LIMIT`.
const POST_RAID_TICK_LIMIT: i32 = 40;
/// `Raid.MAX_CELEBRATION_TICKS` — бар «победа» висит 30 секунд.
const MAX_CELEBRATION_TICKS: i32 = 600;
/// `Raid.HERO_OF_THE_VILLAGE_DURATION`.
const HERO_OF_THE_VILLAGE_DURATION: i32 = 48_000;
/// `Raid.getMaxRaidOmenLevel`.
const MAX_OMEN_LEVEL: i32 = 5;
/// `Raid.VALID_RAID_RADIUS_SQR`: рейд действует в 96 блоках.
const VALID_RAID_RADIUS_SQR: i64 = 9_216;
/// `Raid.RAID_REMOVAL_THRESHOLD_SQR`: 112 блоков.
const RAID_REMOVAL_THRESHOLD_SQR: i64 = 12_544;
/// `Raid.MAX_NO_ACTION_TIME`.
const MAX_NO_ACTION_TIME: u32 = 2_400;
/// `Raid.OUTSIDE_RAID_BOUNDS_TIMEOUT`.
const OUTSIDE_RAID_BOUNDS_TIMEOUT: u16 = 30;
/// Восстановленный с диска рейд столько тиков ждёт жителей своих чанков.
const RESTORE_GRACE_TICKS: i32 = 100;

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

/// `Raid.RaidStatus`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Status {
    Ongoing,
    Victory,
    Loss,
    Stopped,
}

/// Состояние рейда глазами жителя.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum RaidStage {
    /// Первая волна не вышла или перерыв между волнами.
    Between,
    Wave,
    Won,
    Lost,
}

/// Разбойник рейда (`Raid.groupRaiderMap`).
#[derive(Clone, Debug)]
pub(super) struct Member {
    pub uuid: u128,
    /// Номер сущности; у выгруженного — прежний.
    id: i32,
    wave: i32,
    /// Здоровье на последнем тике, когда моб был в мире.
    health: f32,
    /// `Raider.ticksOutsideRaid`.
    outside: u16,
}

/// `Raids.nextId` и `Raids.tick` одного мира.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RaidClock {
    next_id: i32,
    tick: i32,
}

impl Default for RaidClock {
    fn default() -> Self {
        Self {
            next_id: 1,
            tick: 0,
        }
    }
}

/// Рейд мира.
#[derive(Clone, Debug)]
pub(super) struct Raid {
    /// `Raids.getId`: совпадает с NBT `RaidId` разбойников.
    pub id: i32,
    pub dim: Dimension,
    pub center: [i32; 3],
    started: bool,
    /// `Raid.active`: чанк центра загружен.
    active: bool,
    pub status: Status,
    /// `groupsSpawned`.
    pub groups: i32,
    /// `numGroups` (3/5/7 по сложности).
    pub num_groups: i32,
    pub omen_level: i32,
    pub raiders: Vec<Member>,
    /// `groupToLeaderMap`: волна → капитан.
    leaders: HashMap<i32, u128>,
    /// `raidCooldownTicks`: 300 до первой волны и между волнами.
    cooldown: i32,
    /// `ticksActive`.
    ticks: i64,
    post_raid: i32,
    celebration: i32,
    /// `totalHealth` текущей волны.
    total_health: f32,
    /// `heroesOfTheVillage`: игроки, убившие разбойника.
    heroes: HashSet<Uuid>,
    /// `waveSpawnPos`.
    wave_pos: Option<[i32; 3]>,
    bar: Bar,
    /// Прочитан с диска и ещё не видел свою деревню.
    restored: bool,
    grace: i32,
}

#[chunkwake_units::own_unit]
impl Raid {
    fn new(id: i32, dim: Dimension, center: [i32; 3], num_groups: i32, packet: i32) -> Self {
        Self {
            id,
            dim,
            center,
            started: false,
            active: true,
            status: Status::Ongoing,
            groups: 0,
            num_groups,
            omen_level: 0,
            raiders: Vec::new(),
            leaders: HashMap::new(),
            cooldown: PRE_RAID_TICKS,
            ticks: 0,
            post_raid: 0,
            celebration: 0,
            total_health: 0.0,
            heroes: HashSet::new(),
            wave_pos: None,
            bar: Bar::new(packet),
            restored: false,
            grace: 0,
        }
    }

    /// `Raid.isOver`.
    pub(super) fn over(&self) -> bool {
        matches!(self.status, Status::Victory | Status::Loss)
    }

    /// `Raider.hasActiveRaid` и не `isOver`: рейд ещё идёт.
    pub(super) fn ongoing(&self) -> bool {
        self.active && self.status == Status::Ongoing
    }

    pub(super) fn active(&self) -> bool {
        self.active
    }

    /// Центр блока центра рейда.
    pub(super) fn middle(&self) -> [f64; 3] {
        self.center.map(f64::from)
    }

    /// `Raid.getLeader`.
    pub(super) fn has_leader(&self, wave: i32) -> bool {
        self.leaders.contains_key(&wave)
    }

    pub(super) fn leaders(&self) -> impl Iterator<Item = i32> + '_ {
        self.leaders.keys().copied()
    }

    /// Чем рейд занят для `SetRaidStatus`.
    fn stage(&self) -> RaidStage {
        match self.status {
            Status::Victory => RaidStage::Won,
            Status::Loss | Status::Stopped => RaidStage::Lost,
            Status::Ongoing
                if !self.started
                    || (self.groups > 0 && self.raiders.is_empty() && self.cooldown > 0) =>
            {
                RaidStage::Between
            }
            Status::Ongoing => RaidStage::Wave,
        }
    }

    fn has_bonus_wave(&self) -> bool {
        self.omen_level > 1
    }

    /// `Raid.hasMoreWaves`.
    fn has_more_waves(&self) -> bool {
        if self.has_bonus_wave() {
            self.groups <= self.num_groups
        } else {
            self.groups != self.num_groups
        }
    }

    /// `Raid.shouldSpawnBonusGroup`.
    fn bonus_due(&self) -> bool {
        self.groups == self.num_groups && self.raiders.is_empty() && self.has_bonus_wave()
    }

    /// `Raid.shouldSpawnGroup`.
    fn group_due(&self) -> bool {
        self.cooldown == 0
            && (self.groups < self.num_groups || self.bonus_due())
            && self.raiders.is_empty()
    }

    /// `Raid.getHealthOfLivingRaiders`.
    fn living_health(&self) -> f32 {
        self.raiders.iter().map(|m| m.health).sum()
    }

    /// `Raid.updateBossbar`.
    fn update_bar(&mut self) {
        let share = if self.total_health > 0.0 {
            self.living_health() / self.total_health
        } else {
            0.0
        };
        self.bar.set_progress(share);
    }

    /// `Raid.addWaveMob` без записи в самого разбойника.
    fn add_member(&mut self, uuid: u128, id: i32, wave: i32, health: f32, fresh: bool) {
        self.raiders.retain(|m| m.uuid != uuid);
        self.raiders.push(Member {
            uuid,
            id,
            wave,
            health,
            outside: 0,
        });
        if fresh {
            self.total_health += health;
        }
        self.update_bar();
    }

    /// `Raid.stop`.
    fn stop(&mut self) {
        self.active = false;
        self.bar.set_players(HashSet::new());
        self.status = Status::Stopped;
    }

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
        let status = match self.status {
            Status::Ongoing => "ONGOING",
            Status::Victory => "VICTORY",
            Status::Loss => "LOSS",
            Status::Stopped => "STOPPED",
        };
        let [x, y, z] = self.center;
        format!(
            "{} {x} {y} {z} {} {} {status} {} {} {} {} {}",
            self.id,
            self.omen_level,
            self.ticks,
            self.groups,
            self.num_groups,
            self.living_health(),
            list(self.heroes.iter().copied()),
            list(self.raiders.iter().map(|m| Uuid::from_u128(m.uuid))),
        )
    }
}

/// `Raid.getNumGroups`.
fn num_groups(difficulty: survival::Difficulty) -> i32 {
    match difficulty {
        survival::Difficulty::Easy => 3,
        survival::Difficulty::Normal => 5,
        survival::Difficulty::Hard => 7,
        survival::Difficulty::Peaceful => 0,
    }
}

/// `Raid.getPotentialBonusSpawns`: `next(n)` — `RandomSource.nextInt(n)`.
fn bonus_spawns(
    kind: RaiderKind,
    difficulty: survival::Difficulty,
    wave: i32,
    bonus: bool,
    next: &mut impl FnMut(i32) -> i32,
) -> i32 {
    let easy = difficulty == survival::Difficulty::Easy;
    let most = match kind {
        RaiderKind::Witch if easy || wave <= 2 || wave == 4 => return 0,
        RaiderKind::Witch => 1,
        RaiderKind::Vindicator | RaiderKind::Pillager => match difficulty {
            survival::Difficulty::Easy => next(2),
            survival::Difficulty::Normal => 1,
            _ => 2,
        },
        RaiderKind::Ravager => i32::from(!easy && bonus),
        RaiderKind::Evoker => return 0,
    };
    if most > 0 { next(most + 1) } else { 0 }
}

/// `Raid.getEnchantOdds`.
fn enchant_odds(omen_level: i32) -> f32 {
    match omen_level {
        2 => 0.1,
        3 => 0.25,
        4 => 0.5,
        5 => 0.75,
        _ => 0.0,
    }
}

/// `applyRaidBuffs`: оружие разбойника в волне и чары, если выпали.
fn raid_weapon(
    species: crate::mobs::Species,
    wave: i32,
    lucky: bool,
) -> Option<(&'static str, Option<(&'static str, i32)>)> {
    use crate::mobs::Species;
    match species {
        Species::Pillager if lucky && wave > 5 => {
            Some(("minecraft:crossbow", Some(("minecraft:quick_charge", 2))))
        }
        Species::Pillager if lucky && wave > 3 => {
            Some(("minecraft:crossbow", Some(("minecraft:quick_charge", 1))))
        }
        Species::Vindicator => Some((
            "minecraft:iron_axe",
            lucky.then_some(("minecraft:sharpness", if wave > 5 { 2 } else { 1 })),
        )),
        _ => None,
    }
}

/// `Raid.findRandomSpawnPos`: столбцы-кандидаты, `(x, z)` по порядку
/// попыток. Чем меньше осталось до волны, тем ближе к центру.
fn spawn_columns(
    center: [i32; 3],
    cooldown: i32,
    attempts: i32,
    angle: f32,
    next: &mut impl FnMut(i32) -> i32,
) -> Vec<[i32; 2]> {
    let reach = 0.22 * (cooldown / 20) as f32 - 0.24;
    let step = reach.floor() as i32;
    (0..attempts)
        .map(|i| {
            let a = angle + std::f32::consts::PI * i as f32 / 8.0;
            let along = |v: f32| (v * 32.0 * reach).floor() as i32;
            let x = center[0] + along(a.cos()) + next(3) * step;
            let z = center[2] + along(a.sin()) + next(3) * step;
            [x, z]
        })
        .collect()
}

fn below(n: i32) -> i32 {
    rand::random::<u32>().checked_rem(n as u32).unwrap_or(0) as i32
}

fn block_pos(pos: [f64; 3]) -> [i32; 3] {
    pos.map(|v| v.floor() as i32)
}

/// `Raids.getNearbyRaid`: ближайший идущий рейд в 96 блоках.
fn nearest<'a>(
    raids: impl Iterator<Item = &'a Raid>,
    dim: Dimension,
    pos: [i32; 3],
) -> Option<&'a Raid> {
    raids
        .filter(|r| r.dim == dim && r.active)
        .map(|r| (dist_sqr(r.center, pos), r))
        .filter(|(d, _)| *d < VALID_RAID_RADIUS_SQR)
        .min_by_key(|(d, _)| *d)
        .map(|(_, r)| r)
}

/// Что записать в разбойника после тика рейда.
type Seen = FastMap<u128, SeenRaider>;

struct SeenRaider {
    id: i32,
    pos: [f64; 3],
    health: f32,
    ticks: u32,
    no_action: u32,
    alive: bool,
}

#[own_unit]
impl PlayPlan {
    /// `ServerLevel.getRaidAt`: номер рейда.
    fn raid_at(&self, pos: [i32; 3]) -> Option<i32> {
        nearest(self.raids.lock().unwrap().iter(), self.active_dim(), pos).map(|r| r.id)
    }

    /// Рейд в точке глазами жителя.
    pub(super) fn raid_status(&self, pos: [i32; 3]) -> Option<RaidStage> {
        nearest(self.raids.lock().unwrap().iter(), self.active_dim(), pos).map(Raid::stage)
    }

    /// `RaiderType` плюс `getPotentialBonusSpawns`.
    fn raid_group_counts(&self, num: i32, wave: i32, bonus: bool) -> Vec<(RaiderKind, i32)> {
        let difficulty = self.difficulty();
        let index = if bonus { num } else { wave }.clamp(0, 7) as usize;
        RAIDER_KINDS
            .into_iter()
            .map(|kind| {
                let extra = bonus_spawns(kind, difficulty, wave, bonus, &mut below);
                (kind, kind.wave_counts()[index] + extra)
            })
            .collect()
    }

    /// `BadOmenMobEffect` и `RaidOmenMobEffect` за тик игрока. Возвращает
    /// эффекты: снять и добавить.
    pub(super) fn player_omens(
        &self,
        uuid: Uuid,
        spectator: bool,
        effects: &[survival::Effect],
    ) -> (Option<i32>, Option<survival::Effect>) {
        if effects.is_empty() || spectator {
            return (None, None);
        }
        let of = |name: &str| {
            let id = *self.survival.effects.get(name)?;
            effects.iter().find(|e| e.id == id).copied()
        };
        if let Some(omen) = of("minecraft:raid_omen")
            && omen.duration == 1
        {
            let spot = self.raid_omen_pos.lock().unwrap().remove(&uuid);
            if let Some(spot) = spot {
                self.raid_create_or_extend(uuid, spot, i32::from(omen.amplifier));
            }
        }
        let Some(bad) = of("minecraft:bad_omen") else {
            return (None, None);
        };
        let Some((pos, _, _)) = self.player_at(uuid) else {
            return (None, None);
        };
        let pos = block_pos(pos);
        if self.difficulty() == survival::Difficulty::Peaceful || !self.village().has(pos) {
            return (None, None);
        }
        let full = nearest(self.raids.lock().unwrap().iter(), self.active_dim(), pos)
            .is_some_and(|r| r.omen_level >= MAX_OMEN_LEVEL);
        let Some(&raid_omen) = self.survival.effects.get("minecraft:raid_omen") else {
            return (None, None);
        };
        if full {
            return (None, None);
        }
        self.raid_omen_pos.lock().unwrap().insert(uuid, pos);
        (
            Some(bad.id),
            Some(survival::Effect::plain(raid_omen, bad.amplifier, 600)),
        )
    }

    /// `Raids.createOrExtendRaid`.
    fn raid_create_or_extend(&self, player: Uuid, spot: [i32; 3], amplifier: i32) {
        let dim = self.active_dim();
        if !self.rule_flag("raids") || dim == Dimension::Nether {
            return;
        }
        let near: Vec<[i32; 3]> = self
            .village_points()
            .into_iter()
            .filter(|&p| dist_sqr(p, spot) <= 64 * 64)
            .collect();
        let center = if near.is_empty() {
            spot
        } else {
            let share = 1.0 / near.len() as f64;
            std::array::from_fn(|i| {
                (near.iter().map(|p| f64::from(p[i])).sum::<f64>() * share).floor() as i32
            })
        };
        let known = nearest(self.raids.lock().unwrap().iter(), dim, center).cloned();
        let raid = known.clone().unwrap_or_else(|| {
            Raid::new(
                0,
                dim,
                center,
                num_groups(self.difficulty()),
                self.ids.boss_event,
            )
        });
        // Paper: оконченный рейд зловещее знамение не усиливает.
        if raid.started && (raid.over() || raid.omen_level >= MAX_OMEN_LEVEL) {
            return;
        }
        if self.veto(Event::RaidTrigger, player, || raid.line()) {
            return;
        }
        let absorb = |raid: &mut Raid| {
            raid.omen_level = (raid.omen_level + amplifier + 1).clamp(0, MAX_OMEN_LEVEL);
            raid.groups == 0
        };
        let fresh = {
            let mut raids = self.raids.lock().unwrap();
            // Пока плагин думал, рейд мог начаться у другого игрока.
            let known = nearest(raids.iter(), dim, center).map(|r| r.id);
            if let Some(raid) = raids
                .iter_mut()
                .find(|r| r.dim == dim && Some(r.id) == known)
            {
                absorb(raid)
            } else {
                let mut raid = raid;
                let mut clocks = self.raid_clocks.lock().unwrap();
                let clock = clocks.entry(dim).or_default();
                clock.next_id += 1;
                raid.id = clock.next_id;
                let fresh = absorb(&mut raid);
                raids.push(raid);
                fresh
            }
        };
        // `absorbRaidOmen`: статистика и достижение — до первой волны.
        if fresh {
            self.award_stat(player, "minecraft:custom", "minecraft:raid_trigger", 1);
            self.advancement_raid_omen(player);
        }
        self.mark_work();
    }

    /// `Raider.readAdditionalSaveData`: `RaidId` без такого рейда забывается.
    pub(super) fn keep_known_raid(&self, m: &mut crate::mobs::Mob) {
        if let Some(id) = m.raider_raid_id {
            let dim = self.active_dim();
            let raids = self.raids.lock().unwrap();
            if !raids.iter().any(|r| r.dim == dim && r.id == id) {
                m.raider_raid_id = None;
            }
        }
    }

    /// `Raider.hasRaid` у погибшего: свой рейд он уже покинул, но рядом
    /// может идти другой.
    pub(super) fn raid_near(&self, pos: [f64; 3]) -> bool {
        self.raid_at(block_pos(pos)).is_some()
    }

    /// Разбойники вступают в рейд (`Raid.joinRaid`, `exists = true`).
    fn raid_join(&self, raid_id: i32, joining: &[i32]) {
        let dim = self.active_dim();
        let Some(wave) = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.dim == dim && r.id == raid_id)
            .map(|r| r.groups)
        else {
            return;
        };
        let mut members = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for id in joining {
                if let Some(e) = mobs.get_mut(id) {
                    e.mob.raider_raid_id = Some(raid_id);
                    e.mob.raider_wave = wave;
                    e.mob.raider_can_join = true;
                    members.push((e.mob.uuid, *id, e.mob.health));
                }
            }
        }
        if let Some(raid) = self
            .raids
            .lock()
            .unwrap()
            .iter_mut()
            .find(|r| r.dim == dim && r.id == raid_id)
        {
            for (uuid, id, health) in members {
                raid.add_member(uuid, id, wave, health, true);
            }
        }
    }

    /// `PathfindToRaidGoal.recruitNearby`: разбойники в 16 блоках без
    /// идущего рейда вступают в рейд зовущего.
    pub(super) fn raid_recruit(&self, id: i32) {
        let dim = self.active_dim();
        let active: FastSet<i32> = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.dim == dim && r.active)
            .map(|r| r.id)
            .collect();
        let (raid_id, joining) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(m) = mobs.get(&id).map(|e| &e.mob) else {
                return;
            };
            let Some(raid_id) = m.raider_raid_id.filter(|r| active.contains(r)) else {
                return;
            };
            let (pos, (w, h)) = (m.pos, m.size());
            let joining: Vec<i32> = mobs
                .iter()
                .filter(|(_, e)| {
                    let m = &e.mob;
                    let (mw, mh) = m.size();
                    raider_can_join(m)
                        && m.raider_raid_id.is_none_or(|r| !active.contains(&r))
                        && (m.pos[0] - pos[0]).abs() < 16.0 + (w + mw) / 2.0
                        && (m.pos[2] - pos[2]).abs() < 16.0 + (w + mw) / 2.0
                        && m.pos[1] < pos[1] + h + 16.0
                        && m.pos[1] + mh > pos[1] - 16.0
                })
                .map(|(&id, _)| id)
                .collect();
            (raid_id, joining)
        };
        if !joining.is_empty() {
            self.raid_join(raid_id, &joining);
        }
    }

    /// `Raider.aiStep`: раз в 20 тиков мира разбойник без рейда вступает в
    /// идущий рядом. Зовётся после тика мобов.
    pub(super) fn raid_joins(&self) {
        let dim = self.active_dim();
        // Ваниль прибавляет игровое время в начале тика, мы — в конце.
        if (self.game_time() + 1) % 20 != 0
            || !self
                .raids
                .lock()
                .unwrap()
                .iter()
                .any(|r| r.dim == dim && r.active)
        {
            return;
        }
        let free: Vec<(i32, [i32; 3])> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| raider_can_join(&e.mob) && e.mob.raider_raid_id.is_none())
            .map(|(&id, e)| (id, block_pos(e.mob.pos)))
            .collect();
        for (id, pos) in free {
            if let Some(raid) = self.raid_at(pos) {
                self.raid_join(raid, &[id]);
            }
        }
    }

    /// `Raider.die`: капитан и герой рейда, затем `removeFromRaid`.
    pub(super) fn raid_death(&self, id: i32, mob: &crate::mobs::Mob, killer: Option<Uuid>) {
        let Some(raid_id) = mob.raider_raid_id else {
            return;
        };
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.raider_raid_id = None;
        }
        let dim = self.active_dim();
        if let Some(raid) = self
            .raids
            .lock()
            .unwrap()
            .iter_mut()
            .find(|r| r.dim == dim && r.id == raid_id)
        {
            if mob.patrol_leader {
                raid.leaders.remove(&mob.raider_wave);
            }
            raid.heroes.extend(killer);
            raid.raiders.retain(|m| m.uuid != mob.uuid);
            raid.update_bar();
        }
    }

    /// `Raid.setLeader` для разбойника, поднявшего знамя.
    pub(super) fn raid_set_leader(&self, raid_id: i32, wave: i32, uuid: u128) {
        let dim = self.active_dim();
        if let Some(raid) = self
            .raids
            .lock()
            .unwrap()
            .iter_mut()
            .find(|r| r.dim == dim && r.id == raid_id)
        {
            raid.leaders.insert(wave, uuid);
        }
    }

    /// `Raid.findRandomSpawnPos`.
    fn raid_spawn_pos(&self, raid: &Raid, village: &Village, attempts: i32) -> Option<[i32; 3]> {
        let angle = rand::random::<f32>() * std::f32::consts::TAU;
        let ticking = self.simulated_set();
        spawn_columns(raid.center, raid.cooldown, attempts, angle, &mut below)
            .into_iter()
            .find_map(|[x, z]| {
                if !self.chunks_around(x, z) {
                    return None;
                }
                let y = self.with_world(|w| self.surface_y(w, x, z))? + 1;
                let pos = [x, y, z];
                if (y - raid.center[1]).abs() > 96
                    || (raid.cooldown / 20 > 7 && village.has(pos))
                    || !ticking.contains(&(x >> 4, z >> 4))
                {
                    return None;
                }
                let snow = || {
                    self.block([x, y - 1, z])
                        .is_some_and(|s| self.state_name(s) == "minecraft:snow")
                        && self.block(pos).is_some_and(|s| {
                            chunkwake_world::has_flag(s, chunkwake_world::flags::AIR)
                        })
                };
                (self.place_fits(crate::mobs::Species::Ravager, pos) || snow()).then_some(pos)
            })
    }

    /// Чанк загружен (`hasChunkAt`): вокруг тикающих чанков ваниль держит
    /// загруженными ещё два ряда.
    fn raid_chunk_loaded(&self, cx: i32, cz: i32) -> bool {
        let ticking = self.simulated_set();
        (-2..=2).any(|dx| (-2..=2).any(|dz| ticking.contains(&(cx + dx, cz + dz))))
    }

    /// `hasChunksAt` в 10 блоках вокруг столбца.
    fn chunks_around(&self, x: i32, z: i32) -> bool {
        (((x - 10) >> 4)..=((x + 10) >> 4))
            .all(|cx| (((z - 10) >> 4)..=((z + 10) >> 4)).all(|cz| self.raid_chunk_loaded(cx, cz)))
    }

    /// `Raid.spawnGroup`.
    fn raid_spawn_group(&self, raid: &mut Raid, at: [i32; 3]) {
        use crate::mobs::Species;
        let wave = raid.groups + 1;
        let bonus = raid.bonus_due();
        raid.total_health = 0.0;
        let mut led = false;
        for (kind, count) in self.raid_group_counts(raid.num_groups, wave, bonus) {
            for n in 0..count {
                let species = kind.species();
                let leader = !led && crate::mobs::can_be_patrol_leader(species);
                led |= leader;
                let Some(id) = self.raid_spawn_raider(raid, species, at, wave, leader) else {
                    continue;
                };
                if species != Species::Ravager {
                    continue;
                }
                let Some(rider) = ravager_rider(wave, n)
                    .and_then(|rider| self.raid_spawn_raider(raid, rider, at, wave, false))
                else {
                    continue;
                };
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&rider) {
                    e.set_vehicle(Some(id));
                }
                self.hub.send_about(
                    id,
                    play::set_passengers(self.ids.set_passengers, id, &[rider]),
                );
            }
        }
        raid.wave_pos = None;
        raid.groups += 1;
        raid.update_bar();
    }

    /// Новый разбойник волны: `Raid.joinRaid` с `exists = false`.
    fn raid_spawn_raider(
        &self,
        raid: &mut Raid,
        species: crate::mobs::Species,
        at: [i32; 3],
        wave: i32,
        leader: bool,
    ) -> Option<i32> {
        let raid_id = raid.id;
        let pos = [
            f64::from(at[0]) + 0.5,
            f64::from(at[1]) + 1.0,
            f64::from(at[2]) + 0.5,
        ];
        let banner = leader.then(|| self.ominous_banner()).flatten();
        let id = self.spawn_mob_with(species, pos, 0.0, false, Some("RAID"), |m| {
            m.raider_wave = wave;
            m.raider_can_join = true;
            m.raider_raid_id = Some(raid_id);
            m.patrol_leader = leader;
            m.on_ground = true;
        })?;
        // `applyRaidBuffs` идёт после `finalizeSpawn`.
        let lucky = rand::random::<f32>() <= enchant_odds(raid.omen_level);
        let weapon = raid_weapon(species, wave, lucky).and_then(|(item, charm)| {
            let mut stack = Stack::new(self.item_id(item)?, 1);
            if let Some((name, level)) = charm
                && let Some(charm) = self.enchant_id(name)
            {
                stack.extra =
                    chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
                        enchantments: vec![(charm, level)],
                        ..Default::default()
                    });
            }
            Some(stack)
        });
        let mut shown = Vec::new();
        let (uuid, health) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get_mut(&id)?;
            if weapon.is_some() {
                e.mob.set_item(0, weapon);
                shown.push((0, weapon));
            }
            if banner.is_some() {
                e.mob.equipment[5] = banner;
                e.mob.drop_chances[5] = 2.0;
                shown.push((4, banner));
            }
            (e.mob.uuid, e.mob.health)
        };
        if !shown.is_empty() {
            self.hub
                .send_about(id, play::set_equipment(self.ids.set_equipment, id, &shown));
        }
        if leader {
            raid.leaders.insert(wave, uuid);
        }
        raid.add_member(uuid, id, wave, health, true);
        Some(id)
    }

    /// `Raid.playSound`: рог слышен в 13 блоках от игрока в сторону волны.
    fn raid_horn(&self, raid: &Raid, at: [i32; 3]) {
        let Some(&sound) = self.survival.sounds.get("minecraft:event.raid.horn") else {
            return;
        };
        let seed = rand::random();
        let middle = at.map(|v| f64::from(v) + 0.5);
        let players: Vec<(Uuid, [f64; 3])> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, l)| l.dimension == raid.dim)
            .map(|(&uuid, l)| (uuid, l.pos))
            .collect();
        for (uuid, p) in players {
            let (dx, dz) = (middle[0] - p[0], middle[2] - p[2]);
            let far = dx.hypot(dz);
            if far > 64.0 && !raid.bar.players.contains(&uuid) {
                continue;
            }
            let near = if far > 0.0 { 13.0 / far } else { 0.0 };
            self.send_to(
                uuid,
                play::sound(
                    self.ids.sound,
                    sound,
                    crate::sounds::NEUTRAL,
                    [p[0] + near * dx, p[1], p[2] + near * dz],
                    64.0,
                    1.0,
                    seed,
                ),
            );
        }
    }

    /// `Raid.updatePlayers`: живые игроки, для которых этот рейд ближайший.
    fn raid_update_players(&self, raid: &mut Raid, all: &[Raid]) {
        let near: HashSet<Uuid> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, l)| l.dimension == raid.dim && l.health > 0.0)
            .filter(|(_, l)| {
                let pos = block_pos(l.pos);
                let d = dist_sqr(raid.center, pos);
                d < VALID_RAID_RADIUS_SQR
                    && all
                        .iter()
                        .all(|r| r.id == raid.id || !r.active || dist_sqr(r.center, pos) >= d)
            })
            .map(|(&uuid, _)| uuid)
            .collect();
        raid.bar.set_players(near);
    }

    /// `Raid.updateRaiders`: кто выбыл. Возвращает номера сущностей.
    fn raid_update_raiders(&self, raid: &mut Raid, seen: &Seen, village: &Village) -> Vec<i32> {
        let center = raid.center;
        let mut gone = Vec::new();
        raid.raiders.retain_mut(|m| {
            let keep = raider_stays(seen.get(&m.uuid), center, village, &mut m.outside);
            if !keep {
                gone.push(m.clone());
            }
            keep
        });
        for m in &gone {
            raid.total_health -= m.health;
            if raid.leaders.get(&m.wave) == Some(&m.uuid) {
                raid.leaders.remove(&m.wave);
            }
        }
        if !gone.is_empty() {
            raid.update_bar();
        }
        gone.into_iter().map(|m| m.id).collect()
    }

    /// `Raids.tick` текущего мира.
    pub(super) fn raid_tick(&self) {
        let dim = self.active_dim();
        if let Some(clock) = self.raid_clocks.lock().unwrap().get_mut(&dim) {
            clock.tick = clock.tick.wrapping_add(1);
        }
        let all: Vec<Raid> = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.dim == dim)
            .cloned()
            .collect();
        if all.is_empty() {
            return;
        }
        let mut seen = Seen::default();
        let mut claims: Vec<(i32, u128, i32, i32, bool)> = Vec::new();
        for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
            let m = &e.mob;
            let Some(raid) = m.raider_raid_id else {
                continue;
            };
            seen.insert(
                m.uuid,
                SeenRaider {
                    id,
                    pos: m.pos,
                    health: m.health,
                    ticks: m.tick_count,
                    no_action: m.no_action,
                    alive: m.alive(),
                },
            );
            claims.push((raid, m.uuid, id, m.raider_wave, m.patrol_leader));
        }
        let village = self.village();
        let allowed = self.rule_flag("raids");
        for mut raid in all.iter().cloned() {
            if !allowed {
                raid.stop();
                for (player, packet) in raid.bar.drain() {
                    self.send_to(player, packet);
                }
            }
            // Остановленный рейд виден плагинам до следующего тика.
            if raid.status == Status::Stopped {
                self.raids
                    .lock()
                    .unwrap()
                    .retain(|r| r.dim != dim || r.id != raid.id);
                continue;
            }
            // Моб с диска или из `/summon` с `RaidId` возвращается в свою
            // волну (`Raider.readAdditionalSaveData`).
            for &(raid_id, uuid, id, wave, leader) in &claims {
                let there = &seen[&uuid];
                if raid_id == raid.id && there.alive && raid.raiders.iter().all(|m| m.uuid != uuid)
                {
                    raid.add_member(uuid, id, wave, there.health, false);
                    if leader {
                        raid.leaders.insert(wave, uuid);
                    }
                }
            }
            // Убитый командой между тиками выходит сразу (`Raider.die`), герой
            // запишется с добычей.
            for &(raid_id, uuid, _, wave, leader) in &claims {
                if raid_id == raid.id && !seen[&uuid].alive {
                    raid.raiders.retain(|m| m.uuid != uuid);
                    if leader {
                        raid.leaders.remove(&wave);
                    }
                }
            }
            for m in &mut raid.raiders {
                if let Some(there) = seen.get(&m.uuid) {
                    m.id = there.id;
                    m.health = there.health;
                }
            }
            let mut notes = Vec::new();
            let mut gone = Vec::new();
            let mut won = false;
            self.raid_advance(
                &mut raid, &all, &seen, &village, &mut gone, &mut notes, &mut won,
            );
            for (player, packet) in raid.bar.drain() {
                self.send_to(player, packet);
            }
            if !gone.is_empty() {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for id in gone {
                    if let Some(e) = mobs.get_mut(&id) {
                        e.mob.raider_raid_id = None;
                    }
                }
            }
            let (heroes, level) = (raid.heroes.clone(), raid.omen_level);
            {
                let mut raids = self.raids.lock().unwrap();
                if let Some(at) = raids.iter().position(|r| r.dim == dim && r.id == raid.id) {
                    // Игрок и плагин меняют эти поля и посреди тика.
                    raid.omen_level = raids[at].omen_level;
                    raid.num_groups = raids[at].num_groups;
                    raid.heroes.extend(raids[at].heroes.iter().copied());
                    raids[at] = raid;
                }
            }
            for text in notes {
                self.notify_event(Event::Raid, Uuid::nil(), || text);
            }
            if won {
                self.raid_reward(heroes, level);
            }
        }
    }

    /// `Raid.tick`.
    #[allow(clippy::too_many_arguments)]
    fn raid_advance(
        &self,
        raid: &mut Raid,
        all: &[Raid],
        seen: &Seen,
        village: &Village,
        gone: &mut Vec<i32>,
        notes: &mut Vec<String>,
        won: &mut bool,
    ) {
        let watched = self.event_listens(Event::Raid);
        let mut note = |what: &str, raid: &Raid| {
            if watched {
                notes.push(format!("{what}\n{}", raid.line()));
            }
        };
        if raid.over() {
            raid.celebration += 1;
            if raid.celebration >= MAX_CELEBRATION_TICKS {
                note("STOP FINISHED", raid);
                raid.stop();
            } else if raid.celebration % 20 == 0 {
                self.raid_update_players(raid, all);
                raid.bar.set_visible(true);
                if raid.status == Status::Victory {
                    raid.bar.set_progress(0.0);
                    raid.bar.set_name(BarName::Victory);
                } else {
                    raid.bar.set_name(BarName::Defeat);
                }
            }
            return;
        }
        let was = raid.active;
        raid.active = self.raid_chunk_loaded(raid.center[0] >> 4, raid.center[2] >> 4);
        if self.difficulty() == survival::Difficulty::Peaceful {
            note("STOP PEACE", raid);
            raid.stop();
            return;
        }
        if was != raid.active {
            raid.bar.set_visible(raid.active);
        }
        if !raid.active {
            return;
        }
        if !village.has(raid.center)
            && let Some(center) = village.nearest_center(raid.center)
        {
            raid.center = center;
        }
        if village.has(raid.center) {
            raid.restored = false;
        } else if raid.restored
            && raid.grace < RESTORE_GRACE_TICKS
            && self.village_unclaimed(raid.center)
        {
            // Точки деревни занимают жители, а они читаются с диска позже.
            raid.grace += 1;
            return;
        } else if raid.groups > 0 {
            raid.status = Status::Loss;
            note("FINISH -", raid);
        } else {
            note("STOP NOT_IN_VILLAGE", raid);
            raid.stop();
        }
        raid.ticks += 1;
        if raid.ticks >= RAID_TIMEOUT_TICKS {
            note("STOP TIMEOUT", raid);
            raid.stop();
            return;
        }
        let alive = raid.raiders.len() as i32;
        if alive == 0 && raid.has_more_waves() {
            if raid.cooldown > 0 {
                let look = match raid.wave_pos {
                    None => raid.cooldown % 5 == 0,
                    Some([x, _, z]) => !self.simulated_set().contains(&(x >> 4, z >> 4)),
                };
                if look {
                    raid.wave_pos = self.raid_spawn_pos(raid, village, 8);
                }
                if raid.cooldown == PRE_RAID_TICKS || raid.cooldown % 20 == 0 {
                    self.raid_update_players(raid, all);
                }
                raid.cooldown -= 1;
                raid.bar
                    .set_progress((PRE_RAID_TICKS - raid.cooldown) as f32 / PRE_RAID_TICKS as f32);
            } else if raid.groups > 0 {
                raid.cooldown = PRE_RAID_TICKS;
                raid.bar.set_name(BarName::Raid);
                return;
            }
        }
        if raid.ticks % 20 == 0 {
            self.raid_update_players(raid, all);
            gone.extend(self.raid_update_raiders(raid, seen, village));
            raid.bar.set_name(if (1..=2).contains(&alive) {
                BarName::Remaining(alive)
            } else {
                BarName::Raid
            });
        }
        if !raid.raiders.is_empty() {
            raid.update_bar();
        }
        let mut horn = false;
        let mut misses = 0;
        while raid.group_due() {
            let at = raid
                .wave_pos
                .or_else(|| self.raid_spawn_pos(raid, village, 20));
            if let Some(at) = at {
                raid.started = true;
                self.raid_spawn_group(raid, at);
                note("WAVE -", raid);
                if !horn {
                    self.raid_horn(raid, at);
                    horn = true;
                }
            } else {
                misses += 1;
            }
            if misses > 5 {
                note("STOP UNSPAWNABLE", raid);
                raid.stop();
                break;
            }
        }
        if raid.started && !raid.has_more_waves() && alive == 0 {
            if raid.post_raid < POST_RAID_TICK_LIMIT {
                raid.post_raid += 1;
            } else {
                raid.status = Status::Victory;
                note("FINISH -", raid);
                *won = true;
            }
        }
    }

    /// Награда героям (`Raid.tick`, `VICTORY`).
    fn raid_reward(&self, heroes: HashSet<Uuid>, level: i32) {
        let effect = self
            .survival
            .effects
            .get("minecraft:hero_of_the_village")
            .copied();
        for uuid in heroes {
            // Герой в другом мире или вне игры не находится: `getEntity`.
            let here = self
                .live
                .lock()
                .unwrap()
                .get(&uuid)
                .is_some_and(|l| l.dimension == self.active_dim() && l.game_mode != 3);
            if !here {
                continue;
            }
            if let Some(id) = effect {
                let mut effect = survival::Effect::plain(
                    id,
                    (level - 1).clamp(0, 255) as u8,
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
    }

    /// `Raid.getOminousBannerInstance`: белое знамя с восемью узорами.
    pub(super) fn ominous_banner(&self) -> Option<Stack> {
        let item = self.item_id("minecraft:white_banner")?;
        let extra = chunkwake_protocol::components::Extra {
            item_name: Some(r#"{"translate":"block.minecraft.ominous_banner"}"#.to_owned()),
            rarity: Some(1),
            hidden_components: chunkwake_protocol::components::component_type_id(
                "minecraft:banner_patterns",
            )
            .into_iter()
            .collect(),
            banner_patterns: ominous_banner_layers(&self.survival.banner_patterns),
            ..Default::default()
        };
        Some(Stack {
            extra: chunkwake_protocol::components::intern(extra),
            ..Stack::new(item, 1)
        })
    }
}

/// `Raids.canJoinRaid`.
fn raider_can_join(m: &crate::mobs::Mob) -> bool {
    m.species.is_raider() && m.alive() && m.raider_can_join && m.no_action <= MAX_NO_ACTION_TIME
}

/// `Raid.updateRaiders`: остаётся ли разбойник в рейде. `None` — его нет в
/// этом мире.
fn raider_stays(
    there: Option<&SeenRaider>,
    center: [i32; 3],
    village: &Village,
    outside: &mut u16,
) -> bool {
    let Some(there) = there else { return false };
    let pos = block_pos(there.pos);
    if dist_sqr(pos, center) >= RAID_REMOVAL_THRESHOLD_SQR {
        return false;
    }
    if there.ticks <= 600 {
        return true;
    }
    if !village.has(pos) && there.no_action > MAX_NO_ACTION_TIME {
        *outside += 1;
    }
    *outside < OUTSIDE_RAID_BOUNDS_TIMEOUT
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
