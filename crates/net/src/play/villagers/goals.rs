//! Активности и выбор поведения.

use crate::play::raids::RaidStage;

/// `timeline/villager_schedule.json` 26.3 (взрослый житель).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Play,
    Work,
    Meet,
    Rest,
}

#[chunkwake_units::own_unit]
impl Activity {
    /// Ключевые кадры: 10 idle, 2000 work, 9000 meet, 11000 idle, 12000 rest.
    pub(super) fn at(day_time: i64) -> Self {
        match day_time.rem_euclid(24_000) {
            0..10 => Activity::Rest,
            10..2000 => Activity::Idle,
            2000..9000 => Activity::Work,
            9000..11000 => Activity::Meet,
            11000..12000 => Activity::Idle,
            _ => Activity::Rest,
        }
    }

    /// Детское расписание (`baby_villager_activity`): 10 idle, 3000 play,
    /// 6000 idle, 10000 play, 12000 rest.
    pub(super) fn at_baby(day_time: i64) -> Self {
        match day_time.rem_euclid(24_000) {
            0..10 => Activity::Rest,
            10..3000 => Activity::Idle,
            3000..6000 => Activity::Play,
            6000..10_000 => Activity::Idle,
            10_000..12_000 => Activity::Play,
            _ => Activity::Rest,
        }
    }
}

/// Цели `Brain` в порядке приоритета: сон важнее работы, работа — встречи,
/// встреча — прогулки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Goal {
    Idle,
    Meet,
    Work,
    Rest,
}

#[chunkwake_units::own_unit]
impl Goal {
    pub(super) fn priority(self) -> i32 {
        match self {
            Goal::Idle => 0,
            Goal::Meet => 1,
            Goal::Work => 2,
            Goal::Rest => 3,
        }
    }
}

/// `SetRaidStatus`/`Raid`: фаза рейда рядом с жителем.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidPhase {
    None,
    /// Первая волна не вышла или перерыв между волнами (`RingBell`).
    PreRaid,
    /// Волна идёт: житель прячется в доме (`LocateHidingPlace`).
    Raid,
    /// Рейд отбит: жители празднуют у колокола.
    Victory,
}

/// `SetRaidStatus`: проигранный рейд возвращает жителя к распорядку.
pub(super) fn raid_phase(raid: RaidStage) -> RaidPhase {
    match raid {
        RaidStage::Between => RaidPhase::PreRaid,
        RaidStage::Wave => RaidPhase::Raid,
        RaidStage::Won => RaidPhase::Victory,
        RaidStage::Lost => RaidPhase::None,
    }
}

/// Результат `ValidateNearbyPoi` для памяти точки интереса.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoiValidation {
    Keep,
    Erase,
    EraseAndRelease,
}

/// `ValidateNearbyPoi`: дальше 16 — не трогаем; точка исчезла — стираем
/// (без `release`, как в байткоде);
/// занятая кровать не спящим жителем — стираем (и освобождаем, если в ней
/// никто не спит).
pub(super) fn validate_poi(
    dist_sqr: f64,
    exists: bool,
    bed_occupied: bool,
    self_sleeping: bool,
    occupied_by_sleeper: bool,
) -> PoiValidation {
    // `closerToCenterThan(position, 16.0)` — строго меньше 16.
    if dist_sqr >= 16.0 * 16.0 {
        return PoiValidation::Keep;
    }
    if !exists {
        // Байткод: `memory.erase()` без `PoiManager.release`; claim снимается
        // при изменении блока (`note_poi`).
        return PoiValidation::Erase;
    }
    if bed_occupied && !self_sleeping {
        return if occupied_by_sleeper {
            PoiValidation::Erase
        } else {
            PoiValidation::EraseAndRelease
        };
    }
    PoiValidation::Keep
}

/// `RunOne` рабочего пакета (`getWorkPackage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkGoal {
    WorkAtPoi,
    StrollAroundPoi,
    StrollToPoi,
    StrollToPoiList,
    Harvest,
    UseBonemeal,
}

/// `TriggerGate.triggerOneShuffled` встречи у колокола.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetGoal {
    Stroll,
    Socialize,
}

/// `RunOne` rest-пакета при отсутствии `HOME`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestGoal {
    ClosestHome,
    Brownian,
    ClosestVillage,
    DoNothing,
}

/// `RunOne` idle/play пакетов (`getIdlePackage`/`getPlayPackage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleGoal {
    InteractVillager,
    Breed,
    Cat,
    Stroll,
    Look,
    JumpBed,
    DoNothing,
}

/// `WeightedRandom.getRandomItem`: вес выбирается из суммы.
pub(super) fn weighted_pick<T: Copy>(items: &[(T, u32)], roll: u32) -> Option<T> {
    let total: u32 = items.iter().map(|(_, w)| *w).sum();
    if total == 0 {
        return None;
    }
    let mut r = roll % total;
    for &(item, weight) in items {
        if r < weight {
            return Some(item);
        }
        r -= weight;
    }
    items.last().map(|(item, _)| *item)
}

/// Веса `getWorkPackage`: `HarvestFarmland` 2/5 и `UseBonemeal` 4/7
/// (фермер/остальные), остальные — одинаковые.
pub(super) fn work_weights(profession: &str) -> Vec<(WorkGoal, u32)> {
    let farmer = profession == "minecraft:farmer";
    vec![
        (WorkGoal::WorkAtPoi, 7),
        (WorkGoal::StrollAroundPoi, 2),
        (WorkGoal::StrollToPoi, 5),
        (WorkGoal::StrollToPoiList, 5),
        (WorkGoal::Harvest, if farmer { 2 } else { 5 }),
        (WorkGoal::UseBonemeal, if farmer { 4 } else { 7 }),
    ]
}

/// Веса `getMeetPackage` TriggerGate: прогулка 2, социализация 2.
pub(super) fn meet_weights() -> Vec<(MeetGoal, u32)> {
    vec![(MeetGoal::Stroll, 2), (MeetGoal::Socialize, 2)]
}

/// `DoNothing(min, max)`: idle 30..60, play/rest 20..40.
pub(super) fn do_nothing_ticks(activity: Activity, roll: u32) -> i32 {
    match activity {
        Activity::Idle => 30 + i32::try_from(roll % 31).unwrap_or(0),
        _ => 20 + i32::try_from(roll % 21).unwrap_or(0),
    }
}

/// Веса `getRestPackage` RunOne без `HOME`: 1/4/2/2.
pub(super) fn rest_weights() -> Vec<(RestGoal, u32)> {
    vec![
        (RestGoal::ClosestHome, 1),
        (RestGoal::Brownian, 4),
        (RestGoal::ClosestVillage, 2),
        (RestGoal::DoNothing, 2),
    ]
}

/// Веса `getIdlePackage` (RunOne): взаимодействие 2, остальное по 1.
pub(super) fn idle_weights() -> Vec<(IdleGoal, u32)> {
    vec![
        (IdleGoal::InteractVillager, 2),
        (IdleGoal::Breed, 1),
        (IdleGoal::Cat, 1),
        (IdleGoal::Stroll, 1),
        (IdleGoal::Look, 1),
        (IdleGoal::JumpBed, 1),
        (IdleGoal::DoNothing, 1),
    ]
}

/// Веса `getPlayPackage` RunOne (когда рядом нет других малышей).
pub(super) fn play_weights() -> Vec<(IdleGoal, u32)> {
    vec![
        (IdleGoal::InteractVillager, 2),
        (IdleGoal::Cat, 1),
        (IdleGoal::Stroll, 1),
        (IdleGoal::Look, 1),
        (IdleGoal::JumpBed, 2),
        (IdleGoal::DoNothing, 2),
    ]
}

/// Стек целей: первая доступная цель по приоритету, `Idle` — всегда
/// запасной вариант (в ванили нижние поведения срабатывают, если верхние
/// не могут стартовать).
pub(super) fn goals_for(
    activity: Activity,
    has_home: bool,
    has_job: bool,
    has_meeting: bool,
) -> Vec<Goal> {
    let mut out = Vec::new();
    match activity {
        Activity::Rest if has_home => out.push(Goal::Rest),
        Activity::Work if has_job => out.push(Goal::Work),
        Activity::Meet if has_meeting => out.push(Goal::Meet),
        _ => {}
    }
    out.push(Goal::Idle);
    out.sort_by_key(|g| -g.priority());
    out
}
