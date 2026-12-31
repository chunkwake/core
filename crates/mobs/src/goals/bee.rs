//! Пчела: улей, цветы, рост посевов и прогулки (`Bee.registerGoals`).

use super::*;

/// `Bee.TOO_FAR_DISTANCE`: дальше ни улей, ни цветок не помнят.
const TOO_FAR: i32 = 48;
/// `COOLDOWN_BEFORE_LOCATING_NEW_HIVE` и `..._NEW_FLOWER` после опыления.
const COOLDOWN: i32 = 200;
/// `MAX_TRAVELLING_TICKS`.
const TRAVEL: i32 = 2400;
/// `TICKS_WITHOUT_NECTAR_BEFORE_GOING_HOME`.
const TIRED: i32 = 3600;
/// `MAX_CROPS_GROWABLE`.
pub const MAX_CROPS: u8 = 10;

/// Улей пчелы, каким его видит сервер в начале тика.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HiveView {
    pub full: bool,
    /// `BeehiveBlockEntity.isFireNearby`.
    pub fire: bool,
}

/// Память пчелы, общая для её целей.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeeMind {
    /// `savedFlowerPos`.
    pub flower: Option<[i32; 3]>,
    /// `ticksWithoutNectarSinceExitingHive`.
    pub hungry: i32,
    /// `BeePollinateGoal.pollinating`: навигация в это время стоит.
    pub pollinating: bool,
    /// `isRolling`: злая пчела вплотную к цели.
    pub rolling: bool,
    /// Блок-сущность в `hive_pos`; `None` — улья нет.
    pub hive: Option<HiveView>,
    /// `BeeLocateHiveGoal`: сервер ищет ульи с местом, ближайшие первыми.
    pub ask_hives: bool,
    /// `BeeGrowCropGoal`: сервер растит посевы под пчелой.
    pub grow: bool,
    hive_cooldown: i32,
    flower_cooldown: i32,
    under_water: u32,
    /// `BeeGoToHiveGoal.blacklistedTargets`.
    shunned: Vec<[i32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BeeGoal {
    EnterHive,
    ValidateHive {
        cooldown: i64,
        last: i64,
    },
    ValidateFlower {
        cooldown: i64,
        last: i64,
    },
    Pollinate {
        good: i32,
        total: i32,
        last_sound: i32,
        hover: Option<[f64; 3]>,
        /// До какого тика не искать путь к этим цветам.
        unreachable: Vec<([i32; 3], i64)>,
    },
    LocateHive,
    GoToHive {
        ticks: i32,
        stuck: i32,
        last: Option<path::Path>,
    },
    GoToFlower {
        ticks: i32,
    },
    GrowCrop,
    Wander,
}

#[chunkwake_units::own_unit]
impl BeeGoal {
    pub fn validate_hive() -> Self {
        Self::ValidateHive {
            cooldown: 20 + i64::from(rand::random::<u32>() % 21),
            last: -1,
        }
    }

    pub fn validate_flower() -> Self {
        Self::ValidateFlower {
            cooldown: 20 + i64::from(rand::random::<u32>() % 21),
            last: -1,
        }
    }

    pub fn pollinate() -> Self {
        Self::Pollinate {
            good: 0,
            total: 0,
            last_sound: 0,
            hover: None,
            unreachable: Vec::new(),
        }
    }

    pub fn go_to_hive() -> Self {
        Self::GoToHive {
            ticks: 0,
            stuck: 0,
            last: None,
        }
    }

    pub(super) fn flags(&self) -> u8 {
        match self {
            BeeGoal::Pollinate { .. }
            | BeeGoal::GoToHive { .. }
            | BeeGoal::GoToFlower { .. }
            | BeeGoal::Wander => MOVE,
            _ => 0,
        }
    }

    pub(super) fn every_tick(&self) -> bool {
        matches!(self, BeeGoal::Pollinate { .. })
    }

    pub(super) fn key(&self) -> &'static str {
        match self {
            BeeGoal::EnterHive => "bee_enter_hive",
            BeeGoal::ValidateHive { .. } => "validate_hive",
            BeeGoal::ValidateFlower { .. } => "validate_flower",
            BeeGoal::Pollinate { .. } => "bee_pollinate",
            BeeGoal::LocateHive => "bee_locate_hive",
            BeeGoal::GoToHive { .. } => "bee_go_to_hive",
            BeeGoal::GoToFlower { .. } => "bee_go_to_known_flower",
            BeeGoal::GrowCrop => "bee_grow_crop",
            BeeGoal::Wander => "bee_wander",
        }
    }

    pub(super) fn can_use(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        let wants = match self {
            BeeGoal::EnterHive => {
                let Some(at) = m.hive_pos else { return false };
                if !wants_hive(m, c) || !closer_to_block(m.pos, at, 2.0) {
                    return false;
                }
                match hive(m) {
                    Some(h) if !h.full => true,
                    Some(_) => {
                        m.hive_pos = None;
                        false
                    }
                    None => false,
                }
            }
            BeeGoal::ValidateHive { cooldown, last }
            | BeeGoal::ValidateFlower { cooldown, last } => c.s.level.now > *last + *cooldown,
            BeeGoal::Pollinate { unreachable, .. } => {
                if m.bee.flower_cooldown > 0 || m.has_nectar || c.s.level.raining {
                    return false;
                }
                let Some(at) = find_flower(m, c, unreachable) else {
                    m.bee.flower_cooldown = 20 + c.next_int(41);
                    return false;
                };
                m.bee.flower = Some(at);
                let to = at.map(|v| f64::from(v) + 0.5);
                move_to(m, c, to, 1, f64::from(1.2f32));
                true
            }
            BeeGoal::LocateHive => {
                m.bee.hive_cooldown == 0 && m.hive_pos.is_none() && wants_hive(m, c)
            }
            BeeGoal::GoToHive { .. } => m.hive_pos.is_some_and(|at| {
                hive(m).is_some() && m.home.is_none() && wants_hive(m, c) && !at_hive(m, at)
            }),
            BeeGoal::GoToFlower { .. } => m
                .bee
                .flower
                .is_some_and(|at| m.home.is_none() && m.bee.hungry > 600 && !closer(m, at, 2)),
            BeeGoal::GrowCrop => {
                m.crops_grown < MAX_CROPS
                    && c.next_float() >= 0.3
                    && m.has_nectar
                    && hive(m).is_some()
            }
            // Единственная цель не от `BaseBeeGoal`: гуляет и злая.
            BeeGoal::Wander => return m.nav.is_done() && c.next_int(10) == 0,
        };
        wants && m.anger_time == 0
    }

    pub(super) fn can_continue(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            BeeGoal::EnterHive
            | BeeGoal::ValidateHive { .. }
            | BeeGoal::ValidateFlower { .. }
            | BeeGoal::LocateHive => false,
            BeeGoal::Pollinate { good, .. } => {
                m.bee.pollinating
                    && m.bee.flower.is_some()
                    && !c.s.level.raining
                    && (*good <= 400 || c.next_float() < 0.2)
                    && m.anger_time == 0
            }
            BeeGoal::GoToHive { .. } | BeeGoal::GoToFlower { .. } | BeeGoal::GrowCrop => {
                self.can_use(m, c)
            }
            BeeGoal::Wander => !m.nav.is_done(),
        }
    }

    pub(super) fn start(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            BeeGoal::EnterHive => m.enter_hive = m.hive_pos,
            BeeGoal::ValidateHive { last, .. } => {
                if m.hive_pos.is_some() && hive(m).is_none() {
                    drop_hive(m);
                }
                *last = c.s.level.now;
            }
            BeeGoal::ValidateFlower { last, .. } => {
                if m.bee.flower.is_some_and(|at| !is_flower(c, at)) {
                    drop_flower(m, c);
                }
                *last = c.s.level.now;
            }
            BeeGoal::Pollinate {
                good,
                total,
                last_sound,
                ..
            } => {
                (*good, *total, *last_sound) = (0, 0, 0);
                m.bee.pollinating = true;
                m.bee.hungry = 0;
            }
            BeeGoal::LocateHive => {
                m.bee.hive_cooldown = COOLDOWN;
                m.bee.ask_hives = true;
            }
            BeeGoal::GoToHive { ticks, stuck, .. } => (*ticks, *stuck) = (0, 0),
            BeeGoal::GoToFlower { ticks } => *ticks = 0,
            BeeGoal::GrowCrop => {}
            BeeGoal::Wander => {
                if let Some(to) = wander_pos(m, c) {
                    move_to(m, c, to, 1, 1.0);
                }
            }
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        match self {
            BeeGoal::Pollinate { good, .. } => {
                if *good > 400 {
                    m.has_nectar = true;
                    m.bee.hungry = 0;
                }
                m.bee.pollinating = false;
                m.nav.stop();
                m.bee.flower_cooldown = COOLDOWN;
            }
            BeeGoal::GoToHive { ticks, stuck, .. } => {
                (*ticks, *stuck) = (0, 0);
                m.nav.stop();
                m.nav.nodes = 1.0;
            }
            BeeGoal::GoToFlower { ticks } => {
                *ticks = 0;
                m.nav.stop();
                m.nav.nodes = 1.0;
            }
            _ => {}
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            BeeGoal::Pollinate {
                good,
                total,
                last_sound,
                hover,
                ..
            } => pollinate(good, total, last_sound, hover, m, c),
            BeeGoal::GoToHive { ticks, stuck, last } => {
                let Some(at) = m.hive_pos else { return };
                *ticks += 1;
                if *ticks > reduced(TRAVEL) {
                    shun_hive(m);
                } else if m.nav.is_done() {
                    if !closer(m, at, 16) {
                        if closer(m, at, TOO_FAR) {
                            fly_towards(m, c, at);
                        } else {
                            drop_hive(m);
                        }
                        return;
                    }
                    m.nav.nodes = 10.0;
                    let reach = if closer(m, at, 3) { 1 } else { 2 };
                    move_to(m, c, at.map(f64::from), reach, 1.0);
                    let Some(path) = m.nav.path.clone().filter(|p| p.reached) else {
                        shun_hive(m);
                        return;
                    };
                    if last.as_ref().is_some_and(|l| l.same_as(&path)) {
                        *stuck += 1;
                        if *stuck > 60 {
                            drop_hive(m);
                            *stuck = 0;
                        }
                    } else {
                        *last = Some(path);
                    }
                }
            }
            BeeGoal::GoToFlower { ticks } => {
                let Some(at) = m.bee.flower else { return };
                *ticks += 1;
                if *ticks > reduced(TRAVEL) {
                    drop_flower(m, c);
                } else if m.nav.is_done() {
                    if closer(m, at, TOO_FAR) {
                        fly_towards(m, c, at);
                    } else {
                        drop_flower(m, c);
                    }
                }
            }
            BeeGoal::GrowCrop => m.bee.grow |= c.next_int(reduced(30)) == 0,
            _ => {}
        }
    }
}

/// `BeePollinateGoal.tick`: висит у цветка и время от времени сдвигается.
fn pollinate(
    good: &mut i32,
    total: &mut i32,
    last_sound: &mut i32,
    hover: &mut Option<[f64; 3]>,
    m: &mut Mob,
    c: &mut Ctx,
) {
    let Some(at) = m.bee.flower else { return };
    *total += 1;
    if *total > 600 {
        drop_flower(m, c);
        m.bee.pollinating = false;
        m.bee.flower_cooldown = COOLDOWN;
        return;
    }
    let flower = [
        f64::from(at[0]) + 0.5,
        f64::from(at[1]) + f64::from(0.6f32),
        f64::from(at[2]) + 0.5,
    ];
    let speed = f64::from(0.35f32);
    if dist2(flower, m.pos) > 1.0 {
        *hover = Some(flower);
        m.move_ctl.set_wanted(flower, speed);
        return;
    }
    let mut to = *hover.get_or_insert(flower);
    let mut moves = true;
    if dist2(to, m.pos) <= 0.1 * 0.1 {
        if c.next_int(25) == 0 {
            let mut off = || f64::from((c.next_float() * 2.0 - 1.0) * 0.333_333_34);
            to = [flower[0] + off(), flower[1], flower[2] + off()];
            *hover = Some(to);
            m.nav.stop();
        } else {
            moves = false;
        }
        m.look_ctl.set(flower, 10.0, 40.0);
    }
    if moves {
        m.move_ctl.set_wanted(to, speed);
    }
    *good += 1;
    if c.next_float() < 0.05 && *good > *last_sound + 60 {
        *last_sound = *good;
        m.out
            .push(Out::Sound("minecraft:entity.bee.pollinate", 0.4));
    }
}

/// `Bee.closerThan`: расстояние между клетками.
fn closer(m: &Mob, at: [i32; 3], range: i32) -> bool {
    let b = m.pos.map(|v| v.floor() as i32);
    let d2: i64 = (0..3).map(|i| i64::from(at[i] - b[i]).pow(2)).sum();
    d2 < i64::from(range).pow(2)
}

/// `Bee.getBeehiveBlockEntity`.
fn hive(m: &Mob) -> Option<HiveView> {
    m.hive_pos
        .filter(|&at| closer(m, at, TOO_FAR))
        .and(m.bee.hive)
}

/// `Bee.wantsToEnterHive`.
fn wants_hive(m: &Mob, c: &Ctx) -> bool {
    m.hive_wait == 0
        && !m.bee.pollinating
        && !m.has_stung
        && m.target.is_none()
        && (m.has_nectar || m.bee.hungry > TIRED || c.s.level.bees_stay_in)
        && !hive(m).is_some_and(|h| h.fire)
}

/// Злится и ещё с жалом.
pub(super) fn stings(m: &Mob) -> bool {
    m.anger_time > 0 && !m.has_stung
}

/// `BeeGoToHiveGoal.hasReachedTarget`.
fn at_hive(m: &Mob, at: [i32; 3]) -> bool {
    closer(m, at, 2)
        || m.nav
            .path
            .as_ref()
            .is_some_and(|p| p.target == at && p.reached && p.is_done())
}

fn drop_hive(m: &mut Mob) {
    m.hive_pos = None;
    m.bee.hive_cooldown = COOLDOWN;
}

/// `dropAndBlacklistHive`: помнит три последних.
fn shun_hive(m: &mut Mob) {
    if let Some(at) = m.hive_pos {
        m.bee.shunned.push(at);
        if m.bee.shunned.len() > 3 {
            m.bee.shunned.remove(0);
        }
    }
    drop_hive(m);
}

fn drop_flower(m: &mut Mob, c: &mut Ctx) {
    m.bee.flower = None;
    m.bee.flower_cooldown = 20 + c.next_int(41);
}

fn is_flower(c: &Ctx, at: [i32; 3]) -> bool {
    path::cell(c.w, at).has(path::Cell::FLOWER)
}

/// `findNearbyFlower`: ближайший по сумме осей цветок, до которого есть путь.
fn find_flower(
    m: &mut Mob,
    c: &mut Ctx,
    unreachable: &mut Vec<([i32; 3], i64)>,
) -> Option<[i32; 3]> {
    let old = std::mem::take(unreachable);
    let walk = crate::walker(m, c.w, c.s.difficulty, crate::in_water(m, c.w));
    let b = m.pos.map(|v| v.floor() as i32);
    for at in by_manhattan(b, 5) {
        if !is_flower(c, at) {
            continue;
        }
        if let Some(&(_, until)) = old.iter().find(|(p, _)| *p == at)
            && c.s.level.now < until
        {
            unreachable.push((at, until));
            continue;
        }
        let range = m.follow_range();
        let found = m.nav.create_path(c.w, &walk, at, 1, range);
        if found.is_some_and(|p| p.reached) {
            return Some(at);
        }
        unreachable.push((at, c.s.level.now + 600));
    }
    None
}

/// `BlockPos.withinManhattan`: клетки куба по росту суммы осей.
fn by_manhattan(b: [i32; 3], r: i32) -> impl Iterator<Item = [i32; 3]> {
    (0..=3 * r).flat_map(move |depth| {
        let side = r.min(depth);
        (-side..=side).flat_map(move |x| {
            let tall = r.min(depth - x.abs());
            (-tall..=tall).flat_map(move |y| {
                let z = depth - x.abs() - y.abs();
                let twin = (z != 0).then_some(-z);
                std::iter::once(z)
                    .chain(twin)
                    .filter(move |_| z <= r)
                    .map(move |z| [b[0] + x, b[1] + y, b[2] + z])
            })
        })
    })
}

/// `Bee.pathfindRandomlyTowards`.
fn fly_towards(m: &mut Mob, c: &mut Ctx, at: [i32; 3]) {
    let b = m.pos.map(|v| v.floor() as i32);
    let lift = match at[1] - b[1] {
        3.. => 4,
        ..=-3 => -4,
        _ => 0,
    };
    let far: i32 = (0..3).map(|i| (at[i] - b[i]).abs()).sum();
    let (h, v) = if far < 15 { (far / 2, far / 2) } else { (6, 8) };
    let dir = [
        f64::from(at[0]) + 0.5 - m.pos[0],
        f64::from(at[2]) + 0.5 - m.pos[2],
    ];
    let spot = crate::ghast::AirSpot {
        h,
        v,
        lift,
        dir,
        spread: f64::from(std::f32::consts::PI / 10.0),
        dry: true,
    };
    if let Some(to) = crate::ghast::air_spot(m, c, &spot) {
        m.nav.nodes = 0.5;
        move_to(m, c, to, 1, 1.0);
    }
}

/// `BeeWanderGoal.findPos`: издалека — в сторону улья, иначе куда смотрит.
fn wander_pos(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let near = if m.hive_pos.is_none() && m.bee.flower.is_none() {
        TOO_FAR - 16
    } else {
        TOO_FAR - 24
    };
    let dir = match m.hive_pos {
        Some(at) if hive(m).is_some() && !closer(m, at, near) => [
            f64::from(at[0]) + 0.5 - m.pos[0],
            f64::from(at[2]) + 0.5 - m.pos[2],
        ],
        _ => {
            let view = -m.head_yaw.to_radians();
            [f64::from(view.sin()), f64::from(view.cos())]
        }
    };
    fly_along(m, c, dir)
}

#[chunkwake_units::own_unit]
impl Mob {
    /// `BeeLocateHiveGoal.start`: ответ сервера — ульи с местом по удалению.
    pub fn choose_hive(&mut self, hives: &[[i32; 3]]) {
        let Some(&first) = hives.first() else { return };
        let fresh = hives.iter().find(|h| !self.bee.shunned.contains(h));
        if fresh.is_none() {
            self.bee.shunned.clear();
        }
        self.hive_pos = Some(*fresh.unwrap_or(&first));
        self.bee.hive = Some(HiveView::default());
    }

    /// Удар прошёл (`Bee.doHurtTarget`): жало осталось в жертве.
    pub fn lose_sting(&mut self) {
        self.has_stung = true;
        self.stop_being_angry();
    }

    /// `Bee.dropOffNectar`.
    pub fn drop_off_nectar(&mut self) {
        self.has_nectar = false;
        self.crops_grown = 0;
    }
}

/// `Bee.customServerAiStep` без злости.
pub(crate) fn bee_step(m: &mut Mob, c: &mut Ctx) {
    if crate::in_water(m, c.w) {
        m.bee.under_water += 1;
    } else {
        m.bee.under_water = 0;
    }
    if m.bee.under_water > 20 {
        let src = crate::Source {
            kind: "minecraft:drown",
            ..crate::Source::default()
        };
        crate::hurt(m, 1.0, src, 0.0);
    }
    if m.has_stung {
        m.time_since_sting = m.time_since_sting.saturating_add(1);
        let bound = (1200 - i64::from(m.time_since_sting)).clamp(1, 1200) as i32;
        if m.time_since_sting.is_multiple_of(5) && c.next_int(bound) == 0 {
            crate::hurt(m, m.health, crate::Source::default(), 0.0);
        }
    }
    if !m.has_nectar {
        m.bee.hungry = m.bee.hungry.saturating_add(1);
    }
}

/// `Bee.aiStep` после ИИ.
pub(crate) fn bee_after(m: &mut Mob, s: &Senses) {
    m.hive_wait = m.hive_wait.saturating_sub(1);
    m.bee.hive_cooldown = (m.bee.hive_cooldown - 1).max(0);
    m.bee.flower_cooldown = (m.bee.flower_cooldown - 1).max(0);
    m.bee.rolling = m.anger_time > 0
        && !m.has_stung
        && m.target
            .and_then(|t| s.victim(t))
            .is_some_and(|p| dist2(p.pos, m.pos) < 4.0);
    if m.tick_count.is_multiple_of(20) && hive(m).is_none() {
        m.hive_pos = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LevelView, tick};

    /// Ровный пол на 63, цветок и улей — твёрдые клетки по желанию.
    fn run(m: &mut Mob, level: &LevelView, flower: Option<[i32; 3]>, ticks: usize) {
        let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let cell = move |p: [i32; 3]| {
            if p[1] < 64 {
                path::Cell {
                    kind: path::PathType::Blocked,
                    flags: path::Cell::SOLID | path::Cell::RENDERS,
                }
            } else if flower == Some(p) {
                path::Cell {
                    kind: path::PathType::Open,
                    flags: path::Cell::LAND | path::Cell::FLOWER,
                }
            } else {
                path::Cell::AIR_CELL
            }
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            surface: None,
            min_y: -64,
        };
        let mut level = level.clone();
        let mut rnd = rand::random::<f64>;
        for _ in 0..ticks {
            level.now += 1;
            let mut s = Senses {
                nautilus_targets: &[],
                level: &level,
                team: None,
                players: &[],
                untouchable: &[],
                grudges: &[],
                crowd: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin: &[],
                sight: &|_, _| true,
                difficulty: 2,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
                items: &[],
                trusted_hurts: &[],
            };
            tick(m, &w, &mut s);
            if m.enter_hive.is_some() {
                return;
            }
        }
    }

    #[test]
    fn cells_go_by_manhattan_distance() {
        let all: Vec<_> = by_manhattan([0; 3], 5).collect();
        assert_eq!(all.len(), 11 * 11 * 11);
        assert_eq!(all[0], [0; 3]);
        assert_eq!(&all[1..3], [[-1, 0, 0], [0, -1, 0]]);
        assert!(all.is_sorted_by_key(|p| p.iter().map(|v| v.abs()).sum::<i32>()));
    }

    #[test]
    fn nectar_takes_more_than_four_hundred_ticks_at_the_flower() {
        let mut m = Mob::new(Species::Bee, [2.5, 65.0, 0.5], 1);
        let level = LevelView::default();
        run(&mut m, &level, Some([0, 64, 0]), 350);
        assert!(!m.has_nectar, "{:?}", m.bee);
        assert_eq!(m.bee.flower, Some([0, 64, 0]));
        assert!(m.bee.pollinating);
        run(&mut m, &level, Some([0, 64, 0]), 400);
        assert!(m.has_nectar, "{:?}", m.bee);
    }

    #[test]
    fn rain_keeps_bees_off_the_flowers() {
        let mut m = Mob::new(Species::Bee, [2.5, 65.0, 0.5], 1);
        let level = LevelView {
            raining: true,
            ..LevelView::default()
        };
        run(&mut m, &level, Some([0, 64, 0]), 200);
        assert_eq!(m.bee.flower, None);
    }

    #[test]
    fn full_bee_flies_home_and_enters() {
        let mut m = Mob::new(Species::Bee, [9.5, 65.0, 0.5], 1);
        m.has_nectar = true;
        m.hive_pos = Some([0, 65, 0]);
        m.bee.hive = Some(HiveView::default());
        run(&mut m, &LevelView::default(), None, 400);
        assert_eq!(m.enter_hive, Some([0, 65, 0]), "{:?}", m.pos);
    }

    #[test]
    fn stays_out_of_a_burning_or_full_hive() {
        for hive in [
            HiveView {
                full: false,
                fire: true,
            },
            HiveView {
                full: true,
                fire: false,
            },
        ] {
            let mut m = Mob::new(Species::Bee, [1.5, 65.0, 0.5], 1);
            m.has_nectar = true;
            m.hive_pos = Some([0, 65, 0]);
            m.bee.hive = Some(hive);
            run(&mut m, &LevelView::default(), None, 40);
            assert_eq!(m.enter_hive, None);
            // Полный улей пчела забывает, а горящий обходит.
            assert_eq!(m.hive_pos.is_none(), hive.full);
        }
    }

    #[test]
    fn night_sends_an_empty_bee_looking_for_a_hive() {
        let mut m = Mob::new(Species::Bee, [1.5, 65.0, 0.5], 1);
        let level = LevelView {
            bees_stay_in: true,
            ..LevelView::default()
        };
        run(&mut m, &level, None, 4);
        assert!(std::mem::take(&mut m.bee.ask_hives));
        m.bee.shunned = vec![[1; 3]];
        m.choose_hive(&[[1; 3], [2; 3]]);
        assert_eq!(m.hive_pos, Some([2; 3]));
        m.bee.shunned = vec![[1; 3], [2; 3]];
        m.choose_hive(&[[1; 3], [2; 3]]);
        assert_eq!(m.hive_pos, Some([1; 3]));
        assert!(m.bee.shunned.is_empty());
    }

    #[test]
    fn idle_bee_wanders() {
        let mut m = Mob::new(Species::Bee, [0.5, 66.0, 0.5], 1);
        run(&mut m, &LevelView::default(), None, 200);
        assert!(dist2(m.pos, [0.5, 66.0, 0.5]) > 1.0, "{:?}", m.pos);
    }
}
