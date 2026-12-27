//! Правила без состояния мира: расписание, задержки, расстояния.

use super::*;

/// `WanderingTraderData`: задержка и шанс следующего спавна торговца.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub(super) struct WanderSave {
    #[serde(default)]
    pub(super) spawn_delay: i64,
    #[serde(default = "wander_default_chance")]
    pub(super) spawn_chance: i32,
}

pub(super) fn wander_default_chance() -> i32 {
    25
}

/// Состояние `WanderingTraderSpawner` (в ванили — `WanderingTraderData`).
pub(super) struct WanderState {
    pub(super) loaded: bool,
    pub(super) world: Option<std::path::PathBuf>,
    /// `WanderingTraderSpawner.tickDelay`: 1200-тиковый счётчик проверок.
    pub(super) tick_delay: i32,
    /// `WanderingTraderData.spawnDelay`: тики до следующей попытки.
    pub(super) spawn_delay: i64,
    /// `WanderingTraderData.spawnChance`: порог броска 0..99.
    pub(super) spawn_chance: i32,
}

#[chunkwake_units::own_unit]
impl WanderState {
    pub(super) const fn new() -> Self {
        Self {
            loaded: false,
            world: None,
            tick_delay: 1200,
            spawn_delay: 24000,
            spawn_chance: 25,
        }
    }
}

pub(super) static WANDER_SPAWN: std::sync::Mutex<WanderState> =
    std::sync::Mutex::new(WanderState::new());

/// `WanderingTraderSpawner.tick`: раз в 1200 тиков уменьшает `spawnDelay`;
/// при нуле возвращает старый `spawnChance` (порог броска) и увеличивает
/// сохранённый шанс на 25 до 75.
pub(super) fn wander_check(st: &mut WanderState) -> Option<i32> {
    if st.tick_delay > 0 {
        st.tick_delay -= 1;
    }
    if st.tick_delay > 0 {
        return None;
    }
    st.tick_delay = 1200;
    st.spawn_delay -= 1200;
    if st.spawn_delay > 0 {
        return None;
    }
    st.spawn_delay = 24000;
    let old = st.spawn_chance;
    st.spawn_chance = (st.spawn_chance + 25).clamp(25, 75);
    Some(old)
}

pub(super) fn save_wander(path: Option<&std::path::PathBuf>, delay: i64, chance: i32) {
    let Some(path) = path else {
        return;
    };
    let data = WanderSave {
        spawn_delay: delay,
        spawn_chance: chance,
    };
    if let Ok(json) = serde_json::to_vec(&data) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, json);
    }
}

/// `EnchantRandomlyFunction.enchantItem`: `2 + nextInt(5 + level*10) + 3*level`.
pub(super) fn random_enchant_cost(level: i32, roll: i32) -> i32 {
    2 + roll + 3 * level
}

/// `EnchantmentHelper.getAvailableEnchantmentResults`: наибольший уровень,
/// чей диапазон `[minCost, maxCost]` содержит стоимость.
pub(super) fn enchant_level_for_cost(
    def: &chunkwake_data::enchanting::EnchantDef,
    value: i32,
) -> Option<i32> {
    (1..=def.max_level.max(1))
        .rev()
        .find(|&level| value >= def.min_cost(level) && value <= def.max_cost(level))
}

/// `WeightedRandom.getRandomItem` по весу чара.
pub(super) fn weighted_enchant(
    pool: &[(usize, i32)],
    defs: &[chunkwake_data::enchanting::EnchantDef],
    rng: &mut impl Rng,
) -> Option<(usize, i32)> {
    let total: i32 = pool
        .iter()
        .map(|&(i, _)| defs.get(i).map_or(1, |d| d.weight.max(1)))
        .sum();
    let mut roll = rng.gen_range(0..total.max(1));
    for &(i, level) in pool {
        roll -= defs.get(i).map_or(1, |d| d.weight.max(1));
        if roll < 0 {
            return Some((i, level));
        }
    }
    pool.last().copied()
}

/// `EnchantmentHelper.enchantItem` (`selectEnchantment`) для
/// `enchant_with_levels`: стоимость с разбросом, уровни по диапазонам и
/// совместимость только с последними чарами.
pub(in crate::play) fn select_enchantments(
    defs: &[chunkwake_data::enchanting::EnchantDef],
    options: &[String],
    item: &str,
    enchantable: i32,
    level_cost: i32,
    rng: &mut impl Rng,
) -> Vec<(i32, i32)> {
    let mut results: Vec<(i32, i32)> = Vec::new();
    let mut cost = level_cost;
    cost += 1 + rng.gen_range(0..enchantable / 4 + 1) + rng.gen_range(0..enchantable / 4 + 1);
    let span = (rng.gen_range(0.0..1.0f32) + rng.gen_range(0.0..1.0f32) - 1.0) * 0.15;
    cost = ((cost as f32 + cost as f32 * span).round() as i32).max(1);
    let mut pool: Vec<(usize, i32)> = defs
        .iter()
        .enumerate()
        .filter(|(_, d)| options.is_empty() || options.iter().any(|n| n == &d.name))
        .filter(|(_, d)| item == "minecraft:book" || d.primary.contains(item))
        .filter_map(|(i, d)| enchant_level_for_cost(d, cost).map(|level| (i, level)))
        .collect();
    if pool.is_empty() {
        return results;
    }
    let mut last_index = None;
    if let Some((i, level)) = weighted_enchant(&pool, defs, rng)
        && let Some(d) = defs.get(i)
    {
        last_index = Some(i);
        results.push((d.id, level));
    }
    while rng.gen_range(0..50) <= cost {
        if let Some(i) = last_index
            && let Some(def) = defs.get(i)
        {
            pool.retain(|&(j, _)| defs.get(j).is_some_and(|d| def.compatible(d)));
        }
        if pool.is_empty() {
            break;
        }
        if let Some((i, level)) = weighted_enchant(&pool, defs, rng)
            && let Some(d) = defs.get(i)
        {
            last_index = Some(i);
            results.push((d.id, level));
        }
        cost /= 2;
    }
    results
}

/// Пороги уровней (`VillagerData.NEXT_LEVEL_XP_THRESHOLDS`).
pub const LEVEL_XP: [i32; 5] = [0, 10, 70, 150, 250];

/// Идёт ли другой житель через дверь (`areOtherMobsComingThroughDoor`):
/// его узел пути совпадает с дверью и он в 2 блоках от неё.
pub(super) fn other_villager_on_door(
    id: i32,
    door: [i32; 3],
    center: [f64; 3],
    paths: &[VillagerPath],
) -> bool {
    paths.iter().any(|(other, pos, from, to)| {
        *other != id
            && (*from == door || *to == door)
            && crate::mobs::dist2(*pos, center) <= 2.0 * 2.0
    })
}

/// `VillagerHostilesSensor.ACCEPTABLE_DISTANCE_FROM_HOSTILES`: угрозой
/// считается не каждый монстр, и дальность у типов своя (8/10/12/15).
pub(super) fn villager_hostile_range(species: crate::mobs::Species) -> Option<f64> {
    use crate::mobs::Species;
    Some(match species {
        Species::Zombie
        | Species::ZombieVillager
        | Species::Drowned
        | Species::Husk
        | Species::Frostbite
        | Species::Vex => 8.0,
        Species::Vindicator | Species::Zoglin => 10.0,
        Species::Evoker | Species::Illusioner | Species::Ravager => 12.0,
        Species::Pillager => 15.0,
        _ => return None,
    })
}

/// `VillagerHostilesSensor` (через `NearestVisibleLivingEntities.findClosest`):
/// ближайший видимый монстр из списка и в пределах своей дальности.
pub(super) fn nearest_hostile(
    pos: [f64; 3],
    threats: &[(crate::mobs::Species, [f64; 3])],
    visible: impl Fn([f64; 3]) -> bool,
) -> Option<[f64; 3]> {
    threats
        .iter()
        .filter(|(species, p)| {
            villager_hostile_range(*species)
                .is_some_and(|range| crate::mobs::dist2(pos, *p) <= range * range)
                && visible(*p)
        })
        .min_by(|a, b| crate::mobs::dist2(pos, a.1).total_cmp(&crate::mobs::dist2(pos, b.1)))
        .map(|(_, p)| *p)
}

/// `VillagerPanicTrigger.canStillUse`: `HURT_BY` или `NEAREST_HOSTILE`.
pub(super) fn panic_trigger_active(hurt_by: bool, hostile: Option<[f64; 3]>) -> bool {
    hurt_by || hostile.is_some()
}

/// Где останавливаются ухаживающие. `stop_point` считает цель достигнутой за
/// полблока до неё, а ближе √5 — условие `VillagerMakeLove.tick`: с запасом 2
/// пара замирала в 2,4 блока и ребёнок не рождался.
pub(super) const COURT_STOP: f64 = 1.5;

/// Что шаг одного жителя делает с другими. Применяется после обхода: во время
/// шага замок жителей занят, и взять его снова — остановить мир навсегда.
pub(super) enum Later {
    /// `eatAndDigestFood` партнёру.
    Eat(i32),
    /// `VillagerMakeLove`: партнёру — ухаживающий рядом, вот здесь: подойти и
    /// смотреть на него.
    Come(i32, [f64; 3]),
    /// `RingBell`: колокол слышат все жители в 32 блоках.
    Bell([i32; 3]),
}

/// `VillagerCalmDown.feelScared`: свежий удар, враг на виду или обидчик не
/// дальше 6 блоков. Ушедший обидчик не пугает, даже если он жив.
pub(super) fn still_scared(
    pos: [f64; 3],
    hurt_by: bool,
    hostile: Option<[f64; 3]>,
    hurt_from: Option<[f64; 3]>,
) -> bool {
    panic_trigger_active(hurt_by, hostile)
        || hurt_from.is_some_and(|from| crate::mobs::dist2(pos, from) <= 36.0)
}

/// Panic-пакет: сначала `SetWalkTargetAwayFrom(NEAREST_HOSTILE)`, затем
/// `SetWalkTargetAwayFrom(HURT_BY_ENTITY)`.
pub(super) fn panic_threat(
    hostile: Option<[f64; 3]>,
    hurt_from: Option<[f64; 3]>,
) -> Option<[f64; 3]> {
    hostile.or(hurt_from)
}

/// `LivingEntity.getLastDamageSource`: `HURT_BY` виден, пока с удара прошло
/// не больше 40 тиков (проверка идёт на скане `HurtBySensor`).
pub(super) fn hurt_by_present(now: i64, last_hurt: Option<i64>) -> bool {
    last_hurt.is_some_and(|at| now - at <= 40)
}

/// Предел раскрытых узлов A* (`WalkNodeEvaluator` не ищет бесконечно).
pub(super) const NAV_MAX_NODES: usize = 4096;

/// Цена шага по прямой и по диагонали (в десятых долях блока).
pub(super) const NAV_STEP: i32 = 10;

pub(super) const NAV_DIAG: i32 = 14;

/// Максимальная разница по горизонтали, для которой строим путь.
pub(super) const NAV_MAX_DIST: i32 = 64;

/// `PathNavigation.followThePath`: узел пройден, когда по каждой оси до его
/// середины меньше `0.75 - ширина / 2`, а по высоте — меньше блока.
pub(super) fn node_reached(pos: [f64; 3], node: [i32; 3]) -> bool {
    const REACHED: f64 = 0.75 - 0.6 / 2.0;
    (f64::from(node[0]) + 0.5 - pos[0]).abs() < REACHED
        && (f64::from(node[2]) + 0.5 - pos[2]).abs() < REACHED
        && (pos[1] - f64::from(node[1])).abs() < 1.0
}

/// A* по клеткам ног (`WalkNodeEvaluator`/`PathFinder`): 8 направлений,
/// подъём/спуск на один блок, диагонали без срезания углов.
pub(super) fn find_path(
    start: [i32; 3],
    goal: [i32; 3],
    passable: impl Fn([i32; 3]) -> bool,
) -> Option<Vec<[i32; 3]>> {
    if start == goal {
        return Some(Vec::new());
    }
    if (goal[0] - start[0]).abs() > NAV_MAX_DIST || (goal[2] - start[2]).abs() > NAV_MAX_DIST {
        return None;
    }
    let heuristic = |p: [i32; 3]| {
        let dx = (p[0] - goal[0]).abs();
        let dz = (p[2] - goal[2]).abs();
        let diagonal = dx.min(dz);
        let straight = dx.max(dz) - diagonal;
        NAV_DIAG * diagonal + NAV_STEP * straight + NAV_STEP * (p[1] - goal[1]).abs()
    };
    let mut open = std::collections::BinaryHeap::new();
    let mut cost: std::collections::HashMap<[i32; 3], i32> = std::collections::HashMap::new();
    let mut came: std::collections::HashMap<[i32; 3], [i32; 3]> = std::collections::HashMap::new();
    cost.insert(start, 0);
    open.push((std::cmp::Reverse(heuristic(start)), 0, start));
    let dirs = [
        [1, 0],
        [-1, 0],
        [0, 1],
        [0, -1],
        [1, 1],
        [1, -1],
        [-1, 1],
        [-1, -1],
    ];
    let mut expanded = 0;
    while let Some((std::cmp::Reverse(_), g, at)) = open.pop() {
        if g > *cost.get(&at).unwrap_or(&i32::MAX) {
            continue;
        }
        if at == goal {
            let mut node = goal;
            let mut path = Vec::new();
            while node != start {
                path.push(node);
                node = *came.get(&node)?;
            }
            path.reverse();
            return Some(path);
        }
        expanded += 1;
        if expanded > NAV_MAX_NODES {
            break;
        }
        for [dx, dz] in dirs {
            for dy in [0, 1, -1] {
                let next = [at[0] + dx, at[1] + dy, at[2] + dz];
                if !passable(next) {
                    continue;
                }
                // Диагональ не проходит сквозь угол: обе соседние клетки
                // должны быть проходимы на текущей высоте.
                if dx != 0
                    && dz != 0
                    && (!passable([at[0] + dx, at[1], at[2]])
                        || !passable([at[0], at[1], at[2] + dz]))
                {
                    continue;
                }
                let step = if dx != 0 && dz != 0 {
                    NAV_DIAG
                } else {
                    NAV_STEP
                } + NAV_STEP * (next[1] - at[1]).abs();
                let next_cost = g + step;
                if next_cost >= *cost.get(&next).unwrap_or(&i32::MAX) {
                    continue;
                }
                cost.insert(next, next_cost);
                came.insert(next, at);
                open.push((
                    std::cmp::Reverse(next_cost + heuristic(next)),
                    next_cost,
                    next,
                ));
            }
        }
    }
    None
}

/// `SetWalkTargetFromBlockMemory`: `gameTime - CANT_REACH_SINCE >
/// maxTimeToReach` — память освобождается.
pub(super) fn cant_reach_expired(since: i64, now: i64, max_time: i64) -> bool {
    since > 0 && now.saturating_sub(since) > max_time
}

/// Параметры `SetWalkTargetFromBlockMemory` для точки интереса:
/// `maxDistance` (Манхэттен) и `maxTimeToReach`.
#[derive(Clone, Copy)]
pub(super) struct WalkTargetParams {
    pub(super) max_distance: i32,
    pub(super) max_time: i64,
}

/// Параметры памяти по цели из `VillagerGoalPackages`: JOB_SITE `(100, 1200)`,
/// HOME `(150, 1200)`, MEETING_POINT — Meet `(100, 200)`, pre-raid `(150, 200)`
/// (`closeEnough` применяется самими поведениями при постановке цели).
pub(super) fn poi_walk_params(
    job_site: Option<[i32; 3]>,
    home: Option<[i32; 3]>,
    meeting_point: Option<[i32; 3]>,
    cell: [i32; 3],
    activity: Activity,
) -> Option<WalkTargetParams> {
    let near = |p: [i32; 3]| {
        (p[0] - cell[0]).abs() <= 2 && (p[1] - cell[1]).abs() <= 2 && (p[2] - cell[2]).abs() <= 2
    };
    let params = |max_distance, max_time| WalkTargetParams {
        max_distance,
        max_time,
    };
    if job_site.is_some_and(near) {
        return Some(params(100, 1200));
    }
    if home.is_some_and(near) {
        return Some(params(150, 1200));
    }
    if meeting_point.is_some_and(near) {
        // Meet: `SetWalkTargetFromBlockMemory(MEETING_POINT, …, 6, 100, 200)`;
        // pre-raid: `…, 2, 150, 200`.
        let max_distance = if activity == Activity::Meet { 100 } else { 150 };
        return Some(params(max_distance, 200));
    }
    None
}

/// `DefaultRandomPos.getPosTowards`: радиусы по поведению —
/// `SetWalkTargetFromBlockMemory` 15×7, `MoveToTargetSink.tryComputePath` 10×7.
pub(super) fn fallback_radius(poi: bool) -> (i32, i32) {
    if poi { (15, 7) } else { (10, 7) }
}

/// `DefaultRandomPos.getPosTowards`: до 1000 случайных точек в конусе
/// (±half_xz по XZ, ±half_y по Y) в направлении цели; берётся ближайшая к
/// цели проходимая точка, которая ближе текущей.
pub(super) fn fallback_towards(
    pos: [i32; 3],
    target: [i32; 3],
    passable: impl Fn([i32; 3]) -> bool,
    mut rng: impl FnMut() -> f64,
    half_xz: i32,
    half_y: i32,
) -> Option<[f64; 3]> {
    let (tx, tz) = (target[0] - pos[0], target[2] - pos[2]);
    let current = i64::from(tx) * i64::from(tx) + i64::from(tz) * i64::from(tz);
    let mut best: Option<([i32; 3], i64)> = None;
    for _ in 0..1000 {
        let ox = (rng() * f64::from(2 * half_xz + 1)) as i32 - half_xz;
        let oy = (rng() * f64::from(2 * half_y + 1)) as i32 - half_y;
        let oz = (rng() * f64::from(2 * half_xz + 1)) as i32 - half_xz;
        // Впереди цели, а не позади неё.
        if ox * tx + oz * tz < 0 {
            continue;
        }
        let p = [pos[0] + ox, pos[1] + oy, pos[2] + oz];
        if !passable(p) {
            continue;
        }
        let (dx, dz) = (target[0] - p[0], target[2] - p[2]);
        let d = i64::from(dx) * i64::from(dx) + i64::from(dz) * i64::from(dz);
        if d >= current {
            continue;
        }
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((p, d));
        }
    }
    best.map(|(p, _)| {
        [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]),
            f64::from(p[2]) + 0.5,
        ]
    })
}

/// `PoiCompetitorScan.selectWinner`: больше опыта побеждает; при равенстве
/// побеждает конкурент, как во втором аргументе `selectWinner`.
pub(super) fn poi_competitor_winner(id: i32, xp: i32, competitors: &[(i32, i32)]) -> i32 {
    let mut winner = (id, xp);
    for &(other, other_xp) in competitors {
        if other != id && other_xp >= winner.1 {
            winner = (other, other_xp);
        }
    }
    winner.0
}

/// `AcquirePoi`: следующий скан через 20..39 тиков (`JitteredLinearRetry`).
pub(super) fn next_poi_scan(now: i64, roll: u32) -> i64 {
    now + 20 + i64::from(roll % 20)
}

/// `AcquirePoi`: первый скан откладывается на 0..19 тиков (`lastCheck == 0`).
pub(super) fn first_poi_scan(now: i64, roll: u32) -> i64 {
    now + i64::from(roll % 20)
}

/// `AcquirePoi$JitteredLinearRetry`: задержка растёт на 40..79 (до 400),
/// запись живёт 400 тиков с последней попытки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobRetry {
    pub last: i64,
    pub next: i64,
    pub delay: i32,
}

#[chunkwake_units::own_unit]
impl JobRetry {
    pub(super) fn new(now: i64) -> Self {
        let mut retry = Self {
            last: 0,
            next: 0,
            delay: 0,
        };
        retry.mark_attempt(now);
        retry
    }

    pub(super) fn mark_attempt(&mut self, now: i64) {
        self.last = now;
        self.delay = (self.delay + 40 + i64::from(rand::random::<u32>() % 40) as i32).min(400);
        self.next = now + i64::from(self.delay);
    }

    pub(super) fn still_valid(&self, now: i64) -> bool {
        now.saturating_sub(self.last) < 400
    }

    pub(super) fn should_retry(&self, now: i64) -> bool {
        now >= self.next
    }
}

/// `SetClosestHomeAsWalkTarget`: `gameTime - lastScanTime >= 20`; время
/// следующего скана — `now + random.nextInt(20)`.
pub(super) fn home_scan_ready(last: i64, now: i64) -> bool {
    now.saturating_sub(last) >= 20
}

/// `SetClosestHomeAsWalkTarget`: следующая проверка через 20..40 тиков.
pub(super) fn next_home_scan(now: i64, roll: u32) -> i64 {
    now + i64::from(roll % 20)
}

/// `SleepInBed.start`: тело выполняется только при `gameTime > nextOkStartTime`
/// (`stop` ставит `nextOkStartTime = gameTime + 40`).
pub(super) fn sleep_start_ready(now: i64, cooldown: i64) -> bool {
    now > cooldown
}

/// `SleepInBed.checkExtraStartConditions`: в 100 тиков после пробуждения
/// (`LAST_WOKEN`) снова лечь нельзя.
pub(super) fn sleep_allowed(last_woken: i64, now: i64) -> bool {
    let since = now.saturating_sub(last_woken);
    !(last_woken != 0 && since > 0 && since < 100)
}

/// `Brain.isActive(REST)` в нашей модели: расписание REST и нет
/// вытесняющих активностей — `PANIC`, рейда и `HIDE` (`ReactToBell`).
pub(super) fn rest_active(activity: Activity, panicking: bool, raid: bool, hide: bool) -> bool {
    activity == Activity::Rest && !panicking && !raid && !hide
}

/// `SleepInBed.canStillUse`: активен REST, дом на месте, `y > bedY + 0.4`
/// и `bedPos.closerToCenterThan(position, 1.14)`.
pub(super) fn sleep_can_still_use(pos: [f64; 3], bed: [i32; 3], rest: bool, home: bool) -> bool {
    home && rest && pos[1] > f64::from(bed[1]) + 0.4 && closer_to_center_than(pos, bed, 1.14)
}

/// `OK_DISTANCE_SQR = 4`: ближайший дом ближе 2 блоков целью не считается.
pub(super) fn home_distance_ok(dist_sqr: i64) -> bool {
    dist_sqr > 4
}

/// `PoiType.maxTickets`: колокол принимает 32 жителей, кровати и рабочие
/// места — одного.
pub(super) fn poi_max_tickets(kind: &str) -> usize {
    if kind == "minecraft:meeting" { 32 } else { 1 }
}

/// `BlockPos.distSqr`: квадрат расстояния между блоками.
pub(super) fn block_dist_sqr(a: [i32; 3], b: [i32; 3]) -> i64 {
    let dx = i64::from(a[0]) - i64::from(b[0]);
    let dy = i64::from(a[1]) - i64::from(b[1]);
    let dz = i64::from(a[2]) - i64::from(b[2]);
    dx * dx + dy * dy + dz * dz
}

/// `BlockPos.distManhattan`.
pub(super) fn block_manhattan(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

/// `WanderingTrader.AvoidEntityGoal`: цель в 8 блоках от угрозы.
pub(super) fn trader_flee_target(pos: [f64; 3], threat: [f64; 3]) -> [f64; 3] {
    let dx = pos[0] - threat[0];
    let dz = pos[2] - threat[2];
    let len = (dx * dx + dz * dz).sqrt().max(0.01);
    [pos[0] + dx / len * 8.0, pos[1], pos[2] + dz / len * 8.0]
}

/// `WanderingTrader.AvoidEntityGoal`: зомби и иллагеры (включая вексов).
pub(super) fn trader_avoids(species: crate::mobs::Species) -> bool {
    use crate::mobs::Species;
    matches!(
        species,
        Species::Zombie
            | Species::ZombieVillager
            | Species::Drowned
            | Species::Husk
            | Species::Frostbite
            | Species::Pillager
            | Species::Vindicator
            | Species::Evoker
            | Species::Illusioner
            | Species::Ravager
            | Species::Vex
    )
}

/// `SetWalkTargetFromBlockMemory(MEETING_POINT, …, close 6, maxDist 100)`:
/// 0 — уже близко, 1 — идти прямо, 2 — случайная точка в сторону колокола.
pub(super) fn meet_approach(distance: i32) -> i32 {
    if distance > 100 {
        2
    } else if distance > 6 {
        1
    } else {
        0
    }
}

/// `SetWalkTargetFromBlockMemory(HOME, …, close 1, maxDist 150)`:
/// 0 — у кровати, 1 — идти прямо, 2 — фолбэк-точка в сторону дома.
pub(super) fn home_approach(distance: i32) -> i32 {
    if distance > 150 {
        2
    } else if distance > 1 {
        1
    } else {
        0
    }
}

/// `SetClosestHomeAsWalkTarget` extraPredicate: не больше 4 новых домов за
/// скан; уже закэшированные пропускаются.
pub(super) fn home_cache_accepts(cached: bool, inspected: i32) -> bool {
    !cached && inspected < 4
}

/// `LookAndFollowTradingPlayerSink.checkExtraStartConditions`.
pub(super) fn trading_follow_allowed(dist_sqr: f64, in_water: bool, hurt_recently: bool) -> bool {
    dist_sqr <= 16.0 && !in_water && !hurt_recently
}

/// `LivingEntity.wasHurtRecently`: `hurtTime > 0` (10 тиков после удара).
pub(super) fn was_hurt_recently(now: i64, hurt_time: i64) -> bool {
    now < hurt_time
}

/// `ShowTradesToPlayer`/`GiveGiftToHero` входят только в work/meet/idle
/// пакеты (`VillagerGoalPackages`), в play/rest/raid их нет.
pub(super) fn trades_and_gifts_active(activity: Activity) -> bool {
    matches!(activity, Activity::Work | Activity::Meet | Activity::Idle)
}

/// `SetWalkTargetAwayFrom.entity(..., 6, false)`: уход включается только
/// когда `pos.closerThan(threat, 6.0)` — строго ближе 6 блоков.
pub(super) fn panic_away_ready(dist_sqr: f64) -> bool {
    dist_sqr < 6.0 * 6.0
}

/// `GoToPotentialJobSite.checkExtraStartConditions`:
/// `getActiveNonCoreActivity` пуст или `IDLE`/`WORK`/`PLAY`.
pub(super) fn potential_job_walk_allowed(activity: Activity) -> bool {
    matches!(activity, Activity::Idle | Activity::Work | Activity::Play)
}

/// Цель пути — клетка вплотную к рабочему блоку.
pub(super) fn beside_job(target: [f64; 3], site: [i32; 3]) -> bool {
    block_manhattan(target.map(|v| v.floor() as i32), site) <= 1
}

/// `GoToPotentialJobSite`: 1200 тиков на дорогу до потенциальной работы
/// (`Behavior.endTimestamp`; `since = 0` — ещё не стартовало). Таймаут по
/// `gameTime > endTimestamp`, то есть на 1201-м тике.
pub(super) fn potential_job_expired(since: i64, now: i64) -> bool {
    since > 0 && now.saturating_sub(since) > 1200
}

/// `MoveToTargetSink`: `endTimestamp = gameTime + 150 + random(101)`, после
/// чего `Behavior.timedOut` (`gameTime > endTimestamp`) останавливает сессию.
pub(super) fn walk_window_end(now: i64, roll: u32) -> i64 {
    now + 150 + i64::from(roll % 101)
}

/// `YieldJobSite.nearbyWantsJobsite`: получатель — без `POTENTIAL_JOB_SITE`,
/// его профессия принимает тип точки; если у него нет `JOB_SITE` — нужен
/// достижимый путь (`canReachPos`), иначе `JOB_SITE` должен совпадать.
pub(super) fn receiver_wants_jobsite(
    profession_accepts: bool,
    has_potential: bool,
    receiver_job_site: Option<[i32; 3]>,
    site: [i32; 3],
    reachable: bool,
) -> bool {
    !has_potential
        && profession_accepts
        && match receiver_job_site {
            None => reachable,
            Some(pos) => pos == site,
        }
}

/// `ComposterBlock.extractProduce`: костная мука выпадает на
/// `(x+0.5, y+1.01, z+0.5)` + `offsetRandomXZ(0.7)` (смещение ±0.35).
pub(super) fn composter_produce_origin(site: [i32; 3], roll_x: f64, roll_z: f64) -> [f64; 3] {
    [
        f64::from(site[0]) + 0.5 + (roll_x - 0.5) * 0.7,
        f64::from(site[1]) + 1.01,
        f64::from(site[2]) + 0.5 + (roll_z - 0.5) * 0.7,
    ]
}

/// `WorkAtComposter.makeBread`: до 3 хлебов из 3 пшеницы, если хлеба ≤ 36.
pub(super) fn bread_from_wheat(bread: i32, wheat: i32) -> i32 {
    if bread > 36 { 0 } else { (wheat / 3).min(3) }
}

/// `ItemTags.VILLAGER_PLANTABLE_SEEDS` → (предмет-семя, блок культуры).
pub(super) fn plantable_crop(item: &str) -> Option<(&'static str, &'static str)> {
    Some(match item {
        "minecraft:wheat_seeds" => ("minecraft:wheat_seeds", "minecraft:wheat"),
        "minecraft:carrot" => ("minecraft:carrot", "minecraft:carrots"),
        "minecraft:potato" => ("minecraft:potato", "minecraft:potatoes"),
        "minecraft:beetroot_seeds" => ("minecraft:beetroot_seeds", "minecraft:beetroots"),
        _ => return None,
    })
}

/// `WorkAtComposter.compostItems`: не больше избытка сверх 10 на тип и бюджета.
pub(super) fn compost_amount(seen: i32, count: i32, budget: i32) -> i32 {
    (seen + count - 10).min(budget).min(count)
}

/// `ComposterBlock.addLayer`/`ContextIntProviders.compostable`: на уровне 0
/// слой добавляется всегда (`COMPOSTABLE_ALWAYS_ADD_ONE`), иначе — с шансом
/// процента (`compostable/low` = 30%).
pub(super) fn composter_raises(level: i32, chance: f64, roll: f64) -> bool {
    level == 0 || roll < chance
}

/// `WorkAtComposter.COMPOSTABLE_ITEMS`: шанс слоя компостера.
pub(super) fn compost_chance(name: &str) -> Option<f64> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    Some(match short {
        "wheat_seeds" | "beetroot_seeds" | "melon_seeds" | "pumpkin_seeds"
        | "torchflower_seeds" | "pitcher_pod" | "short_grass" | "fern" | "kelp" | "dried_kelp"
        | "seagrass" | "leaf_litter" => 0.3,
        "wheat" | "carrot" | "potato" | "beetroot" | "apple" | "melon_slice" | "sweet_berries"
        | "glow_berries" | "cactus" | "sugar_cane" | "vine" | "lily_pad" | "brown_mushroom"
        | "red_mushroom" | "nether_wart" => 0.5,
        "bread" | "baked_potato" | "cookie" | "hay_block" | "pumpkin" | "melon" => 0.65,
        "cake" | "pumpkin_pie" => 0.85,
        _ => return None,
    })
}

/// `AssignProfessionFromJobSite`: профессия выдаётся только безработному.
pub(super) fn should_assign_profession(profession: &str) -> bool {
    profession == "minecraft:none"
}

/// `ResetProfession`: без `JOB_SITE` профессия сбрасывается, если это не
/// `none`/`nitwit` и опыт/уровень ещё начальные.
pub(super) fn should_reset_profession(profession: &str, xp: i32, level: i32) -> bool {
    !matches!(profession, "minecraft:none" | "minecraft:nitwit") && xp == 0 && level <= 1
}

/// `StrollAroundPoi`/`StrollToPoi`/`StrollToPoiList`: точка POI строго ближе
/// `max_sqr` от центра блока, повтор — только при `gameTime > lastStroll`.
pub(super) fn poi_stroll_ready(dist_sqr: f64, max_sqr: f64, cooldown: i64, now: i64) -> bool {
    dist_sqr < max_sqr && now > cooldown
}

/// `VillageBoundRandomStroll`/`DefaultRandomPos.getPosTowards`: 10 точек
/// в 10×7, ближе к центру деревни.
pub(super) fn stroll_towards(
    pos: [i32; 3],
    target: [i32; 3],
    max_xz: i32,
    max_y: i32,
    passable: impl Fn([i32; 3]) -> bool,
    mut rng: impl FnMut() -> f64,
) -> Option<[f64; 3]> {
    let (tx, tz) = (target[0] - pos[0], target[2] - pos[2]);
    let current = i64::from(tx) * i64::from(tx) + i64::from(tz) * i64::from(tz);
    let span = f64::from(max_xz * 2 + 1);
    let span_y = f64::from(max_y * 2 + 1);
    let mut best: Option<([i32; 3], i64)> = None;
    for _ in 0..10 {
        let ox = (rng() * span) as i32 - max_xz;
        let oy = (rng() * span_y) as i32 - max_y;
        let oz = (rng() * span) as i32 - max_xz;
        let p = [pos[0] + ox, pos[1] + oy, pos[2] + oz];
        if !passable(p) {
            continue;
        }
        let (dx, dz) = (target[0] - p[0], target[2] - p[2]);
        let d = i64::from(dx) * i64::from(dx) + i64::from(dz) * i64::from(dz);
        if d >= current {
            continue;
        }
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((p, d));
        }
    }
    best.map(|(p, _)| {
        [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]),
            f64::from(p[2]) + 0.5,
        ]
    })
}

/// `GoToClosestVillage`: до 5 случайных точек в 15×7; строго ближе —
/// сразу, иначе запоминается точка на том же расстоянии.
pub(super) fn village_towards(
    pos: [i32; 3],
    target: [i32; 3],
    passable: impl Fn([i32; 3]) -> bool,
    mut rng: impl FnMut() -> f64,
) -> Option<[f64; 3]> {
    let (tx, tz) = (target[0] - pos[0], target[2] - pos[2]);
    let current = i64::from(tx) * i64::from(tx) + i64::from(tz) * i64::from(tz);
    let point = |p: [i32; 3]| {
        [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]),
            f64::from(p[2]) + 0.5,
        ]
    };
    let mut equal: Option<[i32; 3]> = None;
    for _ in 0..5 {
        let ox = (rng() * 31.0) as i32 - 15;
        let oy = (rng() * 15.0) as i32 - 7;
        let oz = (rng() * 31.0) as i32 - 15;
        let p = [pos[0] + ox, pos[1] + oy, pos[2] + oz];
        if !passable(p) {
            continue;
        }
        let (dx, dz) = (target[0] - p[0], target[2] - p[2]);
        let d = i64::from(dx) * i64::from(dx) + i64::from(dz) * i64::from(dz);
        if d > current {
            continue;
        }
        if d < current {
            return Some(point(p));
        }
        // `d == current`: запоминаем и продолжаем искать ближе.
        equal = Some(p);
    }
    equal.map(point)
}

/// `SetWalkTargetAwayFrom`: точка считается уходом от угрозы, только если
/// она дальше текущей позиции.
pub(super) fn away_from_target(candidate: [f64; 3], pos: [f64; 3], threat: [f64; 3]) -> bool {
    crate::mobs::dist2(candidate, threat) > crate::mobs::dist2(pos, threat)
}

/// `Villager.wantsToPickUp`: `#minecraft:villager_picks_up` (сажаемые семена,
/// хлеб, пшеница, свёкла) или `VillagerProfession.requestedItems` (у фермера —
/// пшеница, семена и костная мука). Предметы с `villager_food` (свёкла, хлеб,
/// морковь, картофель) входят в этот тег.
pub(super) fn villager_wants_item(name: &str, profession: &str) -> bool {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        short,
        "wheat_seeds"
            | "potato"
            | "carrot"
            | "beetroot_seeds"
            | "torchflower_seeds"
            | "pitcher_pod"
            | "bread"
            | "wheat"
            | "beetroot"
    ) || PlayPlan::requested_items(profession).contains(&name)
}

/// `Mob.getPickupReach = (1, 0, 1)`: хитбокс жителя 0.6×1.95 расширяется и
/// пересекается с `ItemEntity` 0.25×0.25.
pub(super) fn villager_in_reach(v: [f64; 3], item: [f64; 3]) -> bool {
    crate::items::in_reach_with(v, 0.6, 1.95, [1.0, 0.0, 1.0], item)
}

/// `NearestItemSensor`: бокс `boundingBox.inflate(32, 16, 32)` и
/// `item.closerThan(mob, 32)`, только видимые предметы.
pub(super) fn villager_sees_item(v: [f64; 3], item: [f64; 3]) -> bool {
    (v[0] - item[0]).abs() <= 32.0
        && (v[1] - item[1]).abs() <= 16.0
        && (v[2] - item[2]).abs() <= 32.0
        && crate::mobs::dist2(v, item) <= 32.0 * 32.0
}

/// `WorkAtPoi.checkExtraStartConditions`: `gameTime - lastCheck >= 300`,
/// затем `nextInt(2) == 0`.
pub(super) fn work_start_ready(now: i64, last_check: i64, roll: u32) -> bool {
    now.saturating_sub(last_check) >= 300 && roll.is_multiple_of(2)
}

/// `Behavior.timedOut`: `WorkAtPoi` идёт 60 тиков (`DEFAULT_DURATION`).
pub(super) fn work_shift_over(now: i64, started: i64) -> bool {
    now > started + 60
}

/// `WorkAtPoi.start`: `LAST_WORKED_AT_POI` = текущий тик.
pub(super) fn work_started_at(now: i64) -> i64 {
    now
}

/// `Villager.shouldRestock`: сброс бюджета при `now > lastRestock + 12000`
/// или при смене дня (`lastRestockCheckDay > 0 && day > it`).
pub(super) fn restock_reset(now: i64, last_restock: i64, last_check_day: i64, day: i64) -> bool {
    now > last_restock + 12_000 || (last_check_day > 0 && day > last_check_day)
}

/// `Villager.catchUpDemand`: `2 - numberOfRestocksToday` пропущенных пополнений.
pub(super) fn catch_up_passes(restocks_today: i32) -> i32 {
    (2 - restocks_today).max(0)
}

/// `MerchantOffer.updateDemand`: `demand + uses - (maxUses - uses)`
/// (Paper `preventNegativeVillagerDemand` — не ниже 0).
pub(super) fn restock_demand(demand: i32, uses: i32, max_uses: i32) -> i32 {
    (demand + uses - (max_uses - uses)).max(0)
}

/// Аргумент `VillagerReplenishTradeEvent` (см. `live::Event::VillagerReplenish`).
#[allow(clippy::too_many_arguments)]
pub(super) fn replenish_event_arg<'a>(
    dim: &str,
    id: i32,
    uuid: Uuid,
    kind: &str,
    pos: [f64; 3],
    yaw: f32,
    o: &Offer,
    item_name: impl Fn(i32) -> &'a str,
) -> String {
    let buy_a = format!("{} {}", item_name(o.buy.0), o.buy.1);
    let buy_b = o.buy_b.map_or_else(
        || "-".to_owned(),
        |(item, count)| format!("{} {count}", item_name(item)),
    );
    let sell = crate::stack_nbt::to_line(o.sell, item_name(o.sell.item));
    format!(
        "{dim}\n{id} {uuid} {kind} {:.6} {:.6} {:.6} {:.4}\n\
         {} {} {} {} {} {} {} {}\n{buy_a}\n{buy_b}\n{sell}",
        pos[0],
        pos[1],
        pos[2],
        yaw,
        o.uses,
        o.max_uses,
        o.xp,
        o.price_mul,
        o.demand,
        o.special_price,
        u8::from(o.reward_exp),
        u8::from(o.ignore_discounts),
    )
}

/// `Villager.shouldRestock` + `catchUpDemand` + `restock`: порядок как в
/// `Villager.class` 26.3, с отменой сброса `uses` событием на каждую сделку.
pub(super) fn restock_trades(
    v: &mut Villager,
    now: i64,
    cancelled: &mut dyn FnMut(&Villager, &Offer) -> bool,
    update_prices: &mut dyn FnMut(&mut Villager),
) {
    let day = now.div_euclid(24_000);
    let reset = restock_reset(now, v.last_restock, v.last_restock_check_day, day);
    v.last_restock_check_day = day;
    if reset {
        let passes = catch_up_passes(v.restocks_today);
        if passes > 0 {
            // `catchUpDemand`: сначала событие и сброс `uses`, затем
            // `updateDemand` `passes` раз (уже с новыми `uses`).
            for idx in 0..v.offers.len() {
                if !cancelled(v, &v.offers[idx]) {
                    v.offers[idx].uses = 0;
                }
            }
            for _ in 0..passes {
                for o in &mut v.offers {
                    o.demand = restock_demand(o.demand, o.uses, o.max_uses);
                }
            }
            update_prices(v);
        }
        v.last_restock = now;
        v.restocks_today = 0;
    }
    // `allowedToRestock && needsToRestock`.
    let allowed = v.restocks_today == 0 || (v.restocks_today < 2 && now > v.last_restock + 2_400);
    if allowed && v.offers.iter().any(|o| o.uses > 0) {
        // `restock`: `updateDemand` до сброса `uses`, затем событие на сделку.
        for o in &mut v.offers {
            o.demand = restock_demand(o.demand, o.uses, o.max_uses);
        }
        for idx in 0..v.offers.len() {
            if !cancelled(v, &v.offers[idx]) {
                v.offers[idx].uses = 0;
            }
        }
        update_prices(v);
        v.last_restock = now;
        v.restocks_today += 1;
    }
}

/// `UseBonemeal.start/stop`: держит костную муку в руке, пока идёт сессия
/// (`timeWorkedSoFar < 80`, т.е. пока `canStillUse` истинно).
pub(super) fn bonemeal_should_hold(
    work_goal: WorkGoal,
    activity: Activity,
    session_active: bool,
) -> bool {
    work_goal == WorkGoal::UseBonemeal && activity == Activity::Work && session_active
}

/// `HarvestFarmland`/`UseBonemeal`: `nextOkStartTime = gameTime + 20/40`
/// после удачного действия.
pub(super) fn farm_action_delay(goal: WorkGoal) -> i64 {
    if goal == WorkGoal::UseBonemeal {
        40
    } else {
        20
    }
}

/// `HarvestFarmland`/`UseBonemeal.timeWorkedSoFar`: сессия 200/80 тиков.
pub(super) fn farm_session_ticks(goal: WorkGoal) -> i64 {
    if goal == WorkGoal::UseBonemeal {
        80
    } else {
        200
    }
}

/// `HarvestFarmland.tick`: `gameTime > nextOkStartTime` (строго);
/// `UseBonemeal.tick`: `gameTime >= nextWorkCycleTime`.
pub(super) fn farm_work_ready(now: i64, next: i64, goal: WorkGoal) -> bool {
    if goal == WorkGoal::UseBonemeal {
        now >= next
    } else {
        now > next
    }
}

/// `getValidFarmland`/`pickNextTarget`: равномерно случайная цель.
pub(super) fn random_target(targets: &[[i32; 3]]) -> Option<[i32; 3]> {
    if targets.is_empty() {
        return None;
    }
    Some(targets[rand::random::<usize>() % targets.len()])
}

/// `validFarmlandAroundVillager.remove(aboveFarmlandPos)`.
pub(super) fn drop_farm_target(valid: &mut Vec<[i32; 3]>, current: [i32; 3]) {
    valid.retain(|p| *p != current);
}

/// Итог одного тика `HarvestFarmland`/`UseBonemeal.tick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FarmAct {
    /// `destroyBlock` спелой культуры (посадка — следующим тиком).
    Harvested,
    /// Семена посажены в воздух над грядкой.
    Planted,
    /// Костная мука применена (`growCrop`).
    Bonemealed,
    /// Текущая цель — недозрелая культура (`HarvestFarmland` меняет цель).
    Immature,
    /// Действие не удалось (нет муки/семян/цели).
    Nothing,
}

/// `Villager.digestFood(12)`: `foodLevel -= 12` (может уйти в минус).
pub(super) fn digest_food(food_level: i32) -> i32 {
    food_level - 12
}

/// `VillagerType.BY_BIOME`: вид жителя по имени биома; прочие — равнинные.
pub(in crate::play) fn villager_type_for_biome(biome: &str) -> &'static str {
    match biome.strip_prefix("minecraft:").unwrap_or(biome) {
        "badlands" | "desert" | "eroded_badlands" | "wooded_badlands" => "minecraft:desert",
        "bamboo_jungle" | "jungle" | "sparse_jungle" => "minecraft:jungle",
        "savanna_plateau" | "savanna" | "windswept_savanna" => "minecraft:savanna",
        "deep_frozen_ocean" | "frozen_ocean" | "frozen_river" | "ice_spikes" | "snowy_beach"
        | "snowy_taiga" | "snowy_plains" | "grove" | "snowy_slopes" | "frozen_peaks"
        | "jagged_peaks" | "ice_caves" => "minecraft:snow",
        "swamp" | "mangrove_swamp" => "minecraft:swamp",
        "old_growth_spruce_taiga"
        | "old_growth_pine_taiga"
        | "windswept_gravelly_hills"
        | "windswept_hills"
        | "taiga"
        | "windswept_forest" => "minecraft:taiga",
        _ => "minecraft:plains",
    }
}

/// `Villager.getBreedOffspring`: тип ребёнка — 50% биом (`< 0.5`),
/// 25% тип родителя (`< 0.75`), иначе тип партнёра.
pub(super) fn offspring_kind(roll: f64, biome_kind: &str, parent: &str, partner: &str) -> String {
    if roll < 0.5 {
        biome_kind.to_owned()
    } else if roll < 0.75 {
        parent.to_owned()
    } else {
        partner.to_owned()
    }
}

/// `UseBonemeal.checkExtraStartConditions`: `tickCount % 10 == 0` и не чаще
/// 160 тиков между сессиями (`lastBonemealingSession = villager.tickCount`).
pub(super) fn bonemeal_ready(tick_count: i64, last_session: i64) -> bool {
    tick_count % 10 == 0 && (last_session == 0 || last_session + 160 <= tick_count)
}

/// Ближе этого по горизонтали обычная ходьба считает цель достигнутой.
pub(super) const ARRIVED: f64 = 0.8;

/// Множитель скорости `WalkTarget`: у поведения свой, иначе обычная прогулка.
pub(super) fn walk_modifier(move_speed: f64, trader: TraderKind) -> f64 {
    if move_speed > 0.0 {
        move_speed
    } else if trader == TraderKind::Wandering {
        // `WanderToPositionGoal`, `WaterAvoidingRandomStrollGoal`.
        0.35
    } else {
        0.5
    }
}

/// Блоков за тик при множителе поведения.
///
/// `MoveControl` ставит и скорость, и ввод `zza` равными `атрибут × множитель`,
/// поэтому ускорение — их произведение с `INPUT_FRICTION` 0.98; на земле с
/// трением 0.6 от хода остаётся `0.6 × 0.91`.
pub(super) fn walk_blocks(trader: TraderKind, modifier: f64) -> f64 {
    // `MOVEMENT_SPEED`: у жителя 0.5, у странствующего торговца — 0.7 по умолчанию.
    let attribute = if trader == TraderKind::Wandering {
        0.7
    } else {
        0.5
    };
    let speed = attribute * modifier;
    speed * speed * 0.98 / (1.0 - 0.6 * 0.91)
}

/// `Mob.setSpeed`, при которой установившийся шаг — `blocks` за тик
/// (обратное к [`walk_blocks`]).
pub(super) fn drive_speed(blocks: f64) -> f64 {
    (blocks * (1.0 - 0.6 * 0.91) / 0.98).sqrt()
}

/// `MoveToTargetSink.reachedTarget`: `distManhattan <= closeEnoughDist`.
pub(super) fn walk_target_reached(distance: i32, close: i32) -> bool {
    distance <= close.max(0)
}

/// `MoveToTargetSink.canStillUse`: смена блока цели (относительно
/// `lastTargetPos`) останавливает текущую сессию.
pub(super) fn walk_target_changed(last: Option<[i32; 3]>, cell: [i32; 3]) -> bool {
    last.is_some_and(|last| last != cell)
}

/// `MoveToTargetSink.stop`: застряв, `remainingCooldown = random.nextInt(40)`.
pub(super) fn stuck_path_cooldown(roll: u32) -> i64 {
    i64::from(roll % 40)
}

/// `Villager.rewardTradeXp`: опыт `3 + nextInt(4)` и +5 при повышении уровня.
pub(super) fn trade_xp_orb(roll: i32, leveled: bool) -> i32 {
    3 + roll.rem_euclid(4) + if leveled { 5 } else { 0 }
}

/// `Merchant.getNotifyTradeSound`: житель — `villager.yes`, странствующий
/// торговец — собственный звук.
pub(super) fn notify_trade_sound(wandering: bool) -> &'static str {
    if wandering {
        "minecraft:entity.wandering_trader.yes"
    } else {
        "minecraft:entity.villager.yes"
    }
}

/// `AbstractVillager.getTradeUpdatedSound(valid)`.
pub(super) fn trade_updated_sound(wandering: bool, valid: bool) -> &'static str {
    match (wandering, valid) {
        (true, true) => "minecraft:entity.wandering_trader.yes",
        (true, false) => "minecraft:entity.wandering_trader.no",
        (false, true) => "minecraft:entity.villager.yes",
        (false, false) => "minecraft:entity.villager.no",
    }
}

/// `AcquirePoi.checkExtraStartConditions`: `requiresFreeTicket && isBaby`
/// — младенец не занимает точку с билетом (работа/встреча).
pub(super) fn acquire_poi_allowed(requires_free_ticket: bool, is_baby: bool) -> bool {
    !(requires_free_ticket && is_baby)
}

/// `MoveToSkySeeingSpot.hasNoBlocksAbove`: небо видно и высота
/// `MOTION_BLOCKING` не выше ног жителя (`entity.getY()`).
pub(super) fn sky_spot_ok(can_see_sky: bool, heightmap_y: i32, entity_y: f64) -> bool {
    can_see_sky && f64::from(heightmap_y) <= entity_y
}

/// `ValidateNearbyPoi.bedIsOccupiedByVillager`: `getEntitiesOfClass(Villager,
/// new AABB(BlockPos))` — AABB жителя (0.6 × 1.95) пересекает единичный куб.
pub(super) fn villager_touches_block(pos: [f64; 3], block: [i32; 3]) -> bool {
    let (bx, by, bz) = (
        f64::from(block[0]),
        f64::from(block[1]),
        f64::from(block[2]),
    );
    pos[0] - 0.3 < bx + 1.0
        && pos[0] + 0.3 > bx
        && pos[1] < by + 1.0
        && pos[1] + 1.95 > by
        && pos[2] - 0.3 < bz + 1.0
        && pos[2] + 0.3 > bz
}

/// `NearestLivingEntitySensor`: бокс `boundingBox.inflate(FOLLOW_RANGE)`;
/// у жителя `FOLLOW_RANGE = 16`, значит ±16 по всем осям.
pub(super) fn sensor_near(a: [f64; 3], b: [f64; 3]) -> bool {
    (a[0] - b[0]).abs() <= 16.0 && (a[1] - b[1]).abs() <= 16.0 && (a[2] - b[2]).abs() <= 16.0
}

/// `BehaviorUtils.targetIsValid`: цель в `NEAREST_VISIBLE_LIVING_ENTITIES`
/// (бокс 16) и видима (`entityIsVisible`).
pub(super) fn trade_target_visible(from: [f64; 3], to: [f64; 3], visible: bool) -> bool {
    sensor_near(from, to) && visible
}

/// `InteractWith.of(VILLAGER, 8, ...)`: `is(VILLAGER)` и
/// `distanceToSqr <= 64` (+ видимость сенсора).
pub(super) fn interact_with_villager_ok(dist2: f64, visible: bool) -> bool {
    dist2 <= 64.0 && visible
}

/// `SetRaidStatus`/`ResetRaidStatus`: `getRandom().nextInt(20) == 0`.
pub(super) fn brain_roll_20(roll: u32) -> bool {
    roll.is_multiple_of(20)
}

/// `ResetRaidStatus`: при отсутствии рейда (или `isStopped`/`isLoss`)
/// вернуть `IDLE` и расписание, очистив raid-память.
pub(super) fn reset_raid_status(roll: u32, no_raid: bool) -> bool {
    brain_roll_20(roll) && no_raid
}

/// `SetHiddenState.create(15, 3)`: HIDE длится 15 секунд (300 тиков),
/// укрытие считается достигнутым ближе 3 блоков.
pub(super) const HIDDEN_STATE_TICKS: i64 = 300;

pub(super) const HIDDEN_STATE_CLOSE_ENOUGH: f64 = 3.0;

/// `SetHiddenState`: `HEARD_BELL_TIME + 300 <= gameTime`.
pub(super) fn bell_hide_until(now: i64) -> i64 {
    now + HIDDEN_STATE_TICKS
}

/// `SetHiddenState`: после окна HIDE память `HIDING_PLACE`/`HEARD_BELL_TIME`
/// очищается и активность возвращается расписанию.
pub(super) fn hidden_state_expired(until: i64, now: i64) -> bool {
    until != 0 && now >= until
}

/// `SetHiddenState`: `counter > 300 || HEARD_BELL_TIME + 300 <= now` —
/// счётчик растёт только рядом с укрытием, поэтому выход по времени.
pub(super) fn hidden_state_should_end(counter: i32, until: i64, now: i64) -> bool {
    i64::from(counter) > HIDDEN_STATE_TICKS || hidden_state_expired(until, now)
}

/// `LocateHidingPlace`: `PoiManager.find(…, closeEnough + 1, …)`.
pub(super) fn hiding_search_radius(close_enough: i32) -> i32 {
    close_enough + 1
}

/// `CelebrateVillagersSurvivedRaid(600, 600)`: поведение идёт 600 тиков.
pub(super) fn celebrate_window(now: i64) -> i64 {
    now + 600
}

/// `TriggerGate.triggerOneShuffled` пакета RAID: первый в перестановке —
/// `MoveToSkySeeingSpot` (вес 5), иначе `VillageBoundRandomStroll` (вес 2).
pub(super) fn victory_first_goal(roll: u32) -> bool {
    roll % 7 < 5
}

/// `LocateHidingPlace`: ближайший дом принимается, только если он ближе
/// `closeEnough` от жителя; иначе берётся случайный дом в радиусе.
pub(super) fn hiding_near_enough(pos: [f64; 3], place: [i32; 3], close_enough: f64) -> bool {
    closer_to_center_than(pos, place, close_enough)
}

/// `ReactToBell`: звон слышен в 32 блоках от центра колокола
/// (`BellBlockEntity.updateEntities` → `closerToCenterThan(position, 32.0)`).
pub(super) fn bell_alert_range(pos: [f64; 3], bell: [f64; 3]) -> bool {
    crate::mobs::dist2(pos, bell) < 32.0 * 32.0
}

/// `BlockPos.closerThan(Vec3i, d)`: расстояние между блок-координатами
/// строго меньше `d` (без центра блока).
pub(super) fn block_closer_than(a: [i32; 3], b: [i32; 3], d: f64) -> bool {
    let dx = f64::from(a[0] - b[0]);
    let dy = f64::from(a[1] - b[1]);
    let dz = f64::from(a[2] - b[2]);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `BlockPos.closerToCenterThan(Position, d)`: расстояние от центра блока
/// `(x + 0.5, y + 0.5, z + 0.5)` строго меньше `d`.
pub(super) fn closer_to_center_than(pos: [f64; 3], block: [i32; 3], d: f64) -> bool {
    let dx = pos[0] - (f64::from(block[0]) + 0.5);
    let dy = pos[1] - (f64::from(block[1]) + 0.5);
    let dz = pos[2] - (f64::from(block[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `RingBell`: `nextFloat() > 0.95` — примерно 5% за тик.
pub(super) fn ring_bell_roll(roll: f32) -> bool {
    roll > 0.95
}

/// `RingBell.RING_BELL_FROM_DISTANCE`.
pub(super) const RING_BELL_FROM_DISTANCE: f64 = 3.0;

/// `SetWalkTargetFromBlockMemory(MEETING_POINT, speed, 2, 150, 200)`.
pub(super) const PRE_RAID_CLOSE: i32 = 2;

pub(super) const PRE_RAID_MAX_DISTANCE: i32 = 150;

pub(super) const PRE_RAID_MAX_TIME: i64 = 200;

/// `Heightmap.Types.MOTION_BLOCKING.isOpaque`: `blocksMotion()` (флаг
/// `SOLID`) или непустая жидкость (включая waterlogged-блоки). Растения,
/// факелы и прочие блоки без коллизии столбец не перекрывают.
pub(super) fn motion_blocking_state(solid: bool, name: &str, waterlogged: bool) -> bool {
    solid
        || waterlogged
        || matches!(
            name,
            "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
        )
}

/// `LivingEntity.getFluidJumpThreshold`: `eyeHeight < 0.4 ? 0 : 0.4`;
/// у жителя рост глаз 1.62, значит порог 0.4.
pub(super) const FLUID_JUMP_THRESHOLD: f64 = 0.4;

/// `Swim.create(0.8f)` в core-пакете жителей.
pub(super) const SWIM_JUMP_CHANCE: f32 = 0.8;

/// `Swim.checkExtraStartConditions`: жидкость глубже 0.4 блока или лава.
pub(super) fn swim_gate(fluid_height: f64, in_lava: bool) -> bool {
    in_lava || fluid_height > FLUID_JUMP_THRESHOLD
}

/// `Swim.tick`: `random.nextFloat() < 0.8` — `JumpControl.jump()`.
pub(super) fn swim_should_jump(roll: f32) -> bool {
    roll < SWIM_JUMP_CHANCE
}

/// `Behavior.start` для `ShowTradesToPlayer(400, 1600)`:
/// `endTimestamp = now + 400 + nextInt(1600 + 1 − 400)`.
pub(super) fn show_trades_end(now: i64, roll: u32) -> i64 {
    now + 400 + i64::from(roll % 1201)
}

/// `SetLookAndInteract.create(PLAYER, 4)`: `distanceToSqr <= 4 * 4`
/// (в пределах 4 блоков) и цель видна (`NEAREST_VISIBLE_LIVING_ENTITIES`).
pub(super) fn look_and_interact_near(dist2: f64, visible: bool) -> bool {
    dist2 <= 4.0 * 4.0 && visible
}

/// `JumpOnBed`: `remainingJumps = 3 + nextInt(4)`, 100 тиков на дорогу,
/// кулдаун между прыжками 5.
pub(super) const JUMP_ON_BED_MIN: i32 = 3;

pub(super) const JUMP_ON_BED_ROLL: u32 = 4;

pub(super) const JUMP_ON_BED_REACH: i32 = 100;

pub(super) const JUMP_ON_BED_COOLDOWN: i32 = 5;

/// `JumpOnBed.start`: `3 + nextInt(4)`.
pub(super) fn initial_bed_jumps(roll: u32) -> i32 {
    JUMP_ON_BED_MIN + i32::try_from(roll % JUMP_ON_BED_ROLL).unwrap_or(0)
}

/// `JumpOnBed.canStillUse`: `tiredOfWalking || tiredOfJumping`.
pub(super) fn jump_on_bed_tired(on_bed: bool, reach: i32, jumps: i32) -> bool {
    (!on_bed && reach <= 0) || (on_bed && jumps <= 0)
}

/// `JumpOnBed`: `JumpControl.jump()` ставит `setDeltaMovement(0, 0.42, 0)`,
/// затем `LivingEntity.travel` каждый тик делает `y += vy; vy = (vy − 0.08) ·
/// 0.98` — высота прыжка через `ticks` тиков.
pub(super) fn bed_jump_offset(ticks: i32) -> f64 {
    let mut vel = crate::mobs::JUMP;
    let mut y = 0.0;
    for _ in 0..ticks {
        y += vel;
        vel = (vel - crate::mobs::GRAVITY) * crate::mobs::AIR_DRAG;
    }
    y
}

/// Первый тик после прыжка, на котором смещение снова `<= 0` (приземление).
pub(super) fn bed_jump_land_tick() -> i32 {
    for ticks in 1..=40 {
        if bed_jump_offset(ticks) <= 0.0 {
            return ticks;
        }
    }
    40
}

/// `Villager.die`: шанс заражения зомби по сложности (0 мирная/лёгкая,
/// 0.5 обычная, 1 сложная).
pub(super) fn zombie_infection_chance(difficulty: u8) -> f64 {
    match difficulty {
        2 => 0.5,
        3 => 1.0,
        _ => 0.0,
    }
}

/// `Mth.atan2`-подобный yaw взгляда из `from` в `to`.
/// Точка остановки в `close` блоках от цели (`WalkTarget.closeEnoughDist`).
pub(super) fn stop_point(from: [f64; 3], target: [f64; 3], close: f64) -> Option<[f64; 3]> {
    let dx = from[0] - target[0];
    let dz = from[2] - target[2];
    let d = (dx * dx + dz * dz).sqrt();
    if d <= close + 0.5 {
        return None;
    }
    let s = (d - close) / d;
    Some([target[0] + dx * s, from[1], target[2] + dz * s])
}

/// `getFullLookBehavior`: вес категории цели взгляда (кошка 8, житель/игрок 2,
/// остальные существа/монстры 1, пусто 2).
pub(super) fn look_category_weight(category: crate::mobs::Category) -> u32 {
    match category {
        crate::mobs::Category::Creature
        | crate::mobs::Category::WaterCreature
        | crate::mobs::Category::Axolotls
        | crate::mobs::Category::UndergroundWaterCreature
        | crate::mobs::Category::WaterAmbient
        | crate::mobs::Category::Monster => 1,
        crate::mobs::Category::Ambient => 0,
    }
}

/// `Mob.getVoicePitch`: малыши звучат выше (1.5), взрослые (1.0),
/// в обоих случаях ±0.2 случайного разброса.
pub(super) fn villager_voice_pitch(v: &Villager) -> f32 {
    voice_pitch(v.age < 0)
}

/// `Villager.golemSpawnConditionsMet`: `LAST_SLEPT` не старше
/// 24000 тиков.
pub(super) fn golem_spawn_conditions_met(last_slept: i64, now: i64) -> bool {
    last_slept != 0 && now - last_slept < 24_000
}

pub(super) fn voice_pitch(baby: bool) -> f32 {
    let r = rand::random::<f32>() - rand::random::<f32>();
    r * 0.2 + if baby { 1.5 } else { 1.0 }
}

pub(super) fn look_yaw(from: [f64; 3], to: [f64; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    (-dx).atan2(dz).to_degrees() as f32
}

/// Рабочий блок профессии (`VillagerProfession.workstation`).
pub(super) fn workstation(profession: &str) -> Option<&'static str> {
    Some(match profession {
        "minecraft:farmer" => "minecraft:composter",
        "minecraft:librarian" => "minecraft:lectern",
        "minecraft:fisherman" => "minecraft:barrel",
        "minecraft:fletcher" => "minecraft:fletching_table",
        "minecraft:cleric" => "minecraft:brewing_stand",
        "minecraft:armorer" => "minecraft:blast_furnace",
        "minecraft:weaponsmith" => "minecraft:grindstone",
        "minecraft:toolsmith" => "minecraft:smithing_table",
        "minecraft:butcher" => "minecraft:smoker",
        "minecraft:leatherworker" => "minecraft:cauldron",
        "minecraft:cartographer" => "minecraft:cartography_table",
        "minecraft:mason" => "minecraft:stonecutter",
        "minecraft:shepherd" => "minecraft:loom",
        _ => return None,
    })
}

/// Звук работы (`VillagerProfession.workSound`).
pub(super) fn work_sound(profession: &str) -> Option<String> {
    let short = profession.strip_prefix("minecraft:")?;
    workstation(profession)?;
    Some(format!("minecraft:entity.villager.work_{short}"))
}

/// `BehaviorUtils.throwItem`: `ItemEntity` появляется на `getEyeY() - 0.3`
/// (рост глаз взрослого жителя 1.62).
pub(super) fn thrown_item_origin(pos: [f64; 3]) -> [f64; 3] {
    [pos[0], pos[1] + 1.62 - 0.3, pos[2]]
}

/// `BehaviorUtils.throwItem`: `normalize(target - thrower.position()) * 0.3`.
pub(super) fn throw_item_velocity(from: [f64; 3], target: [f64; 3]) -> [f64; 3] {
    let d = [
        target[0] - from[0],
        target[1] - from[1],
        target[2] - from[2],
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-4);
    [d[0] / len * 0.3, d[1] / len * 0.3, d[2] / len * 0.3]
}

/// `GiveGiftToHero.getLootTableToThrow`: подарок малышу, безработному или
/// по профессии.
pub(super) fn gift_table(profession: &str, baby: bool) -> String {
    if baby {
        return "minecraft:gameplay/hero_of_the_village/baby_gift".to_owned();
    }
    let short = profession.strip_prefix("minecraft:").unwrap_or(profession);
    if short == "none" {
        "minecraft:gameplay/hero_of_the_village/unemployed_gift".to_owned()
    } else {
        format!("minecraft:gameplay/hero_of_the_village/{short}_gift")
    }
}
