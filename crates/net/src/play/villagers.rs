//! Жители и торговля (`Villager`, `MerchantMenu`, `MerchantOffer`).
//!
//! Житель — сущность `minecraft:villager` со своей профессией, уровнем,
//! опытом и списком сделок. ПКМ без приседа открывает `merchant`: слоты 0-1
//! под покупку, 2 — результат, 3-38 — инвентарь. `select_trade` выбирает
//! сделку, `container_click` по слоту 2 проводит обмен: забирает цену,
//! кладёт товар в курсор и увеличивает `uses`/`Xp` жителя; при достижении
//! порога (10/70/150/250 опыта) растёт уровень 1-5.

use super::*;
use rand::Rng;
use std::collections::BTreeMap;

/// `WanderingTraderData`: задержка и шанс следующего спавна торговца.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
struct WanderSave {
    #[serde(default)]
    spawn_delay: i64,
    #[serde(default = "wander_default_chance")]
    spawn_chance: i32,
}

fn wander_default_chance() -> i32 {
    25
}

/// Состояние `WanderingTraderSpawner` (в ванили — `WanderingTraderData`).
struct WanderState {
    loaded: bool,
    world: Option<std::path::PathBuf>,
    /// `WanderingTraderSpawner.tickDelay`: 1200-тиковый счётчик проверок.
    tick_delay: i32,
    /// `WanderingTraderData.spawnDelay`: тики до следующей попытки.
    spawn_delay: i64,
    /// `WanderingTraderData.spawnChance`: порог броска 0..99.
    spawn_chance: i32,
}

impl WanderState {
    const fn new() -> Self {
        Self {
            loaded: false,
            world: None,
            tick_delay: 1200,
            spawn_delay: 24000,
            spawn_chance: 25,
        }
    }
}

static WANDER_SPAWN: std::sync::Mutex<WanderState> = std::sync::Mutex::new(WanderState::new());

/// `WanderingTraderSpawner.tick`: раз в 1200 тиков уменьшает `spawnDelay`;
/// при нуле возвращает старый `spawnChance` (порог броска) и увеличивает
/// сохранённый шанс на 25 до 75.
fn wander_check(st: &mut WanderState) -> Option<i32> {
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

fn save_wander(path: Option<&std::path::PathBuf>, delay: i64, chance: i32) {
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
fn random_enchant_cost(level: i32, roll: i32) -> i32 {
    2 + roll + 3 * level
}

/// `EnchantmentHelper.getAvailableEnchantmentResults`: наибольший уровень,
/// чей диапазон `[minCost, maxCost]` содержит стоимость.
fn enchant_level_for_cost(def: &chunkwake_data::enchanting::EnchantDef, value: i32) -> Option<i32> {
    (1..=def.max_level.max(1))
        .rev()
        .find(|&level| value >= def.min_cost(level) && value <= def.max_cost(level))
}

/// `WeightedRandom.getRandomItem` по весу чара.
fn weighted_enchant(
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
pub(super) fn select_enchantments(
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
fn other_villager_on_door(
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
fn villager_hostile_range(species: crate::mobs::Species) -> Option<f64> {
    use crate::mobs::Species;
    Some(match species {
        Species::Zombie
        | Species::ZombieVillager
        | Species::Drowned
        | Species::Husk
        | Species::Vex => 8.0,
        Species::Vindicator | Species::Zoglin => 10.0,
        Species::Evoker | Species::Illusioner | Species::Ravager => 12.0,
        Species::Pillager => 15.0,
        _ => return None,
    })
}

/// `VillagerHostilesSensor` (через `NearestVisibleLivingEntities.findClosest`):
/// ближайший видимый монстр из списка и в пределах своей дальности.
fn nearest_hostile(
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
fn panic_trigger_active(hurt_by: bool, hostile: Option<[f64; 3]>) -> bool {
    hurt_by || hostile.is_some()
}

/// Где останавливаются ухаживающие. `stop_point` считает цель достигнутой за
/// полблока до неё, а ближе √5 — условие `VillagerMakeLove.tick`: с запасом 2
/// пара замирала в 2,4 блока и ребёнок не рождался.
const COURT_STOP: f64 = 1.5;

/// Что шаг одного жителя делает с другими. Применяется после обхода: во время
/// шага замок жителей занят, и взять его снова — остановить мир навсегда.
enum Later {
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
fn still_scared(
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
fn panic_threat(hostile: Option<[f64; 3]>, hurt_from: Option<[f64; 3]>) -> Option<[f64; 3]> {
    hostile.or(hurt_from)
}

/// `LivingEntity.getLastDamageSource`: `HURT_BY` виден, пока с удара прошло
/// не больше 40 тиков (проверка идёт на скане `HurtBySensor`).
fn hurt_by_present(now: i64, last_hurt: Option<i64>) -> bool {
    last_hurt.is_some_and(|at| now - at <= 40)
}

/// Предел раскрытых узлов A* (`WalkNodeEvaluator` не ищет бесконечно).
const NAV_MAX_NODES: usize = 4096;
/// Цена шага по прямой и по диагонали (в десятых долях блока).
const NAV_STEP: i32 = 10;
const NAV_DIAG: i32 = 14;
/// Максимальная разница по горизонтали, для которой строим путь.
const NAV_MAX_DIST: i32 = 64;

/// A* по клеткам ног (`WalkNodeEvaluator`/`PathFinder`): 8 направлений,
/// подъём/спуск на один блок, диагонали без срезания углов.
fn find_path(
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
fn cant_reach_expired(since: i64, now: i64, max_time: i64) -> bool {
    since > 0 && now.saturating_sub(since) > max_time
}

/// Параметры `SetWalkTargetFromBlockMemory` для точки интереса:
/// `maxDistance` (Манхэттен) и `maxTimeToReach`.
#[derive(Clone, Copy)]
struct WalkTargetParams {
    max_distance: i32,
    max_time: i64,
}

/// Параметры памяти по цели из `VillagerGoalPackages`: JOB_SITE `(100, 1200)`,
/// HOME `(150, 1200)`, MEETING_POINT — Meet `(100, 200)`, pre-raid `(150, 200)`
/// (`closeEnough` применяется самими поведениями при постановке цели).
fn poi_walk_params(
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
fn fallback_radius(poi: bool) -> (i32, i32) {
    if poi { (15, 7) } else { (10, 7) }
}

/// `DefaultRandomPos.getPosTowards`: до 1000 случайных точек в конусе
/// (±half_xz по XZ, ±half_y по Y) в направлении цели; берётся ближайшая к
/// цели проходимая точка, которая ближе текущей.
fn fallback_towards(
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
fn poi_competitor_winner(id: i32, xp: i32, competitors: &[(i32, i32)]) -> i32 {
    let mut winner = (id, xp);
    for &(other, other_xp) in competitors {
        if other != id && other_xp >= winner.1 {
            winner = (other, other_xp);
        }
    }
    winner.0
}

/// `AcquirePoi`: следующий скан через 20..39 тиков (`JitteredLinearRetry`).
fn next_poi_scan(now: i64, roll: u32) -> i64 {
    now + 20 + i64::from(roll % 20)
}

/// `AcquirePoi`: первый скан откладывается на 0..19 тиков (`lastCheck == 0`).
fn first_poi_scan(now: i64, roll: u32) -> i64 {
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

impl JobRetry {
    fn new(now: i64) -> Self {
        let mut retry = Self {
            last: 0,
            next: 0,
            delay: 0,
        };
        retry.mark_attempt(now);
        retry
    }

    fn mark_attempt(&mut self, now: i64) {
        self.last = now;
        self.delay = (self.delay + 40 + i64::from(rand::random::<u32>() % 40) as i32).min(400);
        self.next = now + i64::from(self.delay);
    }

    fn still_valid(&self, now: i64) -> bool {
        now.saturating_sub(self.last) < 400
    }

    fn should_retry(&self, now: i64) -> bool {
        now >= self.next
    }
}

/// `SetClosestHomeAsWalkTarget`: `gameTime - lastScanTime >= 20`; время
/// следующего скана — `now + random.nextInt(20)`.
fn home_scan_ready(last: i64, now: i64) -> bool {
    now.saturating_sub(last) >= 20
}

/// `SetClosestHomeAsWalkTarget`: следующая проверка через 20..40 тиков.
fn next_home_scan(now: i64, roll: u32) -> i64 {
    now + i64::from(roll % 20)
}

/// `SleepInBed.start`: тело выполняется только при `gameTime > nextOkStartTime`
/// (`stop` ставит `nextOkStartTime = gameTime + 40`).
fn sleep_start_ready(now: i64, cooldown: i64) -> bool {
    now > cooldown
}

/// `SleepInBed.checkExtraStartConditions`: в 100 тиков после пробуждения
/// (`LAST_WOKEN`) снова лечь нельзя.
fn sleep_allowed(last_woken: i64, now: i64) -> bool {
    let since = now.saturating_sub(last_woken);
    !(last_woken != 0 && since > 0 && since < 100)
}

/// `Brain.isActive(REST)` в нашей модели: расписание REST и нет
/// вытесняющих активностей — `PANIC`, рейда и `HIDE` (`ReactToBell`).
fn rest_active(activity: Activity, panicking: bool, raid: bool, hide: bool) -> bool {
    activity == Activity::Rest && !panicking && !raid && !hide
}

/// `SleepInBed.canStillUse`: активен REST, дом на месте, `y > bedY + 0.4`
/// и `bedPos.closerToCenterThan(position, 1.14)`.
fn sleep_can_still_use(pos: [f64; 3], bed: [i32; 3], rest: bool, home: bool) -> bool {
    home && rest && pos[1] > f64::from(bed[1]) + 0.4 && closer_to_center_than(pos, bed, 1.14)
}

/// `OK_DISTANCE_SQR = 4`: ближайший дом ближе 2 блоков целью не считается.
fn home_distance_ok(dist_sqr: i64) -> bool {
    dist_sqr > 4
}

/// `PoiType.maxTickets`: колокол принимает 32 жителей, кровати и рабочие
/// места — одного.
fn poi_max_tickets(kind: &str) -> usize {
    if kind == "minecraft:meeting" { 32 } else { 1 }
}

/// `BlockPos.distSqr`: квадрат расстояния между блоками.
fn block_dist_sqr(a: [i32; 3], b: [i32; 3]) -> i64 {
    let dx = i64::from(a[0]) - i64::from(b[0]);
    let dy = i64::from(a[1]) - i64::from(b[1]);
    let dz = i64::from(a[2]) - i64::from(b[2]);
    dx * dx + dy * dy + dz * dz
}

/// `BlockPos.distManhattan`.
fn block_manhattan(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

/// `WanderingTrader.AvoidEntityGoal`: цель в 8 блоках от угрозы.
fn trader_flee_target(pos: [f64; 3], threat: [f64; 3]) -> [f64; 3] {
    let dx = pos[0] - threat[0];
    let dz = pos[2] - threat[2];
    let len = (dx * dx + dz * dz).sqrt().max(0.01);
    [pos[0] + dx / len * 8.0, pos[1], pos[2] + dz / len * 8.0]
}

/// `WanderingTrader.AvoidEntityGoal`: зомби и иллагеры (включая вексов).
fn trader_avoids(species: crate::mobs::Species) -> bool {
    use crate::mobs::Species;
    matches!(
        species,
        Species::Zombie
            | Species::ZombieVillager
            | Species::Drowned
            | Species::Husk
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
fn meet_approach(distance: i32) -> i32 {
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
fn home_approach(distance: i32) -> i32 {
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
fn home_cache_accepts(cached: bool, inspected: i32) -> bool {
    !cached && inspected < 4
}

/// `LookAndFollowTradingPlayerSink.checkExtraStartConditions`.
fn trading_follow_allowed(dist_sqr: f64, in_water: bool, hurt_recently: bool) -> bool {
    dist_sqr <= 16.0 && !in_water && !hurt_recently
}

/// `LivingEntity.wasHurtRecently`: `hurtTime > 0` (10 тиков после удара).
fn was_hurt_recently(now: i64, hurt_time: i64) -> bool {
    now < hurt_time
}

/// `ShowTradesToPlayer`/`GiveGiftToHero` входят только в work/meet/idle
/// пакеты (`VillagerGoalPackages`), в play/rest/raid их нет.
fn trades_and_gifts_active(activity: Activity) -> bool {
    matches!(activity, Activity::Work | Activity::Meet | Activity::Idle)
}

/// `SetWalkTargetAwayFrom.entity(..., 6, false)`: уход включается только
/// когда `pos.closerThan(threat, 6.0)` — строго ближе 6 блоков.
fn panic_away_ready(dist_sqr: f64) -> bool {
    dist_sqr < 6.0 * 6.0
}

/// `GoToPotentialJobSite.checkExtraStartConditions`:
/// `getActiveNonCoreActivity` пуст или `IDLE`/`WORK`/`PLAY`.
fn potential_job_walk_allowed(activity: Activity) -> bool {
    matches!(activity, Activity::Idle | Activity::Work | Activity::Play)
}

/// Цель пути — клетка вплотную к рабочему блоку.
fn beside_job(target: [f64; 3], site: [i32; 3]) -> bool {
    block_manhattan(target.map(|v| v.floor() as i32), site) <= 1
}

/// `GoToPotentialJobSite`: 1200 тиков на дорогу до потенциальной работы
/// (`Behavior.endTimestamp`; `since = 0` — ещё не стартовало). Таймаут по
/// `gameTime > endTimestamp`, то есть на 1201-м тике.
fn potential_job_expired(since: i64, now: i64) -> bool {
    since > 0 && now.saturating_sub(since) > 1200
}

/// `MoveToTargetSink`: `endTimestamp = gameTime + 150 + random(101)`, после
/// чего `Behavior.timedOut` (`gameTime > endTimestamp`) останавливает сессию.
fn walk_window_end(now: i64, roll: u32) -> i64 {
    now + 150 + i64::from(roll % 101)
}

/// `YieldJobSite.nearbyWantsJobsite`: получатель — без `POTENTIAL_JOB_SITE`,
/// его профессия принимает тип точки; если у него нет `JOB_SITE` — нужен
/// достижимый путь (`canReachPos`), иначе `JOB_SITE` должен совпадать.
fn receiver_wants_jobsite(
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
fn composter_produce_origin(site: [i32; 3], roll_x: f64, roll_z: f64) -> [f64; 3] {
    [
        f64::from(site[0]) + 0.5 + (roll_x - 0.5) * 0.7,
        f64::from(site[1]) + 1.01,
        f64::from(site[2]) + 0.5 + (roll_z - 0.5) * 0.7,
    ]
}

/// `WorkAtComposter.makeBread`: до 3 хлебов из 3 пшеницы, если хлеба ≤ 36.
fn bread_from_wheat(bread: i32, wheat: i32) -> i32 {
    if bread > 36 { 0 } else { (wheat / 3).min(3) }
}

/// `ItemTags.VILLAGER_PLANTABLE_SEEDS` → (предмет-семя, блок культуры).
fn plantable_crop(item: &str) -> Option<(&'static str, &'static str)> {
    Some(match item {
        "minecraft:wheat_seeds" => ("minecraft:wheat_seeds", "minecraft:wheat"),
        "minecraft:carrot" => ("minecraft:carrot", "minecraft:carrots"),
        "minecraft:potato" => ("minecraft:potato", "minecraft:potatoes"),
        "minecraft:beetroot_seeds" => ("minecraft:beetroot_seeds", "minecraft:beetroots"),
        _ => return None,
    })
}

/// `WorkAtComposter.compostItems`: не больше избытка сверх 10 на тип и бюджета.
fn compost_amount(seen: i32, count: i32, budget: i32) -> i32 {
    (seen + count - 10).min(budget).min(count)
}

/// `ComposterBlock.addLayer`/`ContextIntProviders.compostable`: на уровне 0
/// слой добавляется всегда (`COMPOSTABLE_ALWAYS_ADD_ONE`), иначе — с шансом
/// процента (`compostable/low` = 30%).
fn composter_raises(level: i32, chance: f64, roll: f64) -> bool {
    level == 0 || roll < chance
}

/// `WorkAtComposter.COMPOSTABLE_ITEMS`: шанс слоя компостера.
fn compost_chance(name: &str) -> Option<f64> {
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
fn should_assign_profession(profession: &str) -> bool {
    profession == "minecraft:none"
}

/// `ResetProfession`: без `JOB_SITE` профессия сбрасывается, если это не
/// `none`/`nitwit` и опыт/уровень ещё начальные.
fn should_reset_profession(profession: &str, xp: i32, level: i32) -> bool {
    !matches!(profession, "minecraft:none" | "minecraft:nitwit") && xp == 0 && level <= 1
}

/// `StrollAroundPoi`/`StrollToPoi`/`StrollToPoiList`: точка POI строго ближе
/// `max_sqr` от центра блока, повтор — только при `gameTime > lastStroll`.
fn poi_stroll_ready(dist_sqr: f64, max_sqr: f64, cooldown: i64, now: i64) -> bool {
    dist_sqr < max_sqr && now > cooldown
}

/// `VillageBoundRandomStroll`/`DefaultRandomPos.getPosTowards`: 10 точек
/// в 10×7, ближе к центру деревни.
fn stroll_towards(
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
fn village_towards(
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
fn away_from_target(candidate: [f64; 3], pos: [f64; 3], threat: [f64; 3]) -> bool {
    crate::mobs::dist2(candidate, threat) > crate::mobs::dist2(pos, threat)
}

/// `Villager.wantsToPickUp`: `#minecraft:villager_picks_up` (сажаемые семена,
/// хлеб, пшеница, свёкла) или `VillagerProfession.requestedItems` (у фермера —
/// пшеница, семена и костная мука). Предметы с `villager_food` (свёкла, хлеб,
/// морковь, картофель) входят в этот тег.
fn villager_wants_item(name: &str, profession: &str) -> bool {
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
fn villager_in_reach(v: [f64; 3], item: [f64; 3]) -> bool {
    crate::items::in_reach_with(v, 0.6, 1.95, [1.0, 0.0, 1.0], item)
}

/// `NearestItemSensor`: бокс `boundingBox.inflate(32, 16, 32)` и
/// `item.closerThan(mob, 32)`, только видимые предметы.
fn villager_sees_item(v: [f64; 3], item: [f64; 3]) -> bool {
    (v[0] - item[0]).abs() <= 32.0
        && (v[1] - item[1]).abs() <= 16.0
        && (v[2] - item[2]).abs() <= 32.0
        && crate::mobs::dist2(v, item) <= 32.0 * 32.0
}

/// `WorkAtPoi.checkExtraStartConditions`: `gameTime - lastCheck >= 300`,
/// затем `nextInt(2) == 0`.
fn work_start_ready(now: i64, last_check: i64, roll: u32) -> bool {
    now.saturating_sub(last_check) >= 300 && roll.is_multiple_of(2)
}

/// `Behavior.timedOut`: `WorkAtPoi` идёт 60 тиков (`DEFAULT_DURATION`).
fn work_shift_over(now: i64, started: i64) -> bool {
    now > started + 60
}

/// `WorkAtPoi.start`: `LAST_WORKED_AT_POI` = текущий тик.
fn work_started_at(now: i64) -> i64 {
    now
}

/// `Villager.shouldRestock`: сброс бюджета при `now > lastRestock + 12000`
/// или при смене дня (`lastRestockCheckDay > 0 && day > it`).
fn restock_reset(now: i64, last_restock: i64, last_check_day: i64, day: i64) -> bool {
    now > last_restock + 12_000 || (last_check_day > 0 && day > last_check_day)
}

/// `Villager.catchUpDemand`: `2 - numberOfRestocksToday` пропущенных пополнений.
fn catch_up_passes(restocks_today: i32) -> i32 {
    (2 - restocks_today).max(0)
}

/// `MerchantOffer.updateDemand`: `demand + uses - (maxUses - uses)`
/// (Paper `preventNegativeVillagerDemand` — не ниже 0).
fn restock_demand(demand: i32, uses: i32, max_uses: i32) -> i32 {
    (demand + uses - (max_uses - uses)).max(0)
}

/// Аргумент `VillagerReplenishTradeEvent` (см. `live::Event::VillagerReplenish`).
#[allow(clippy::too_many_arguments)]
fn replenish_event_arg<'a>(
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
fn restock_trades(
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
fn bonemeal_should_hold(work_goal: WorkGoal, activity: Activity, session_active: bool) -> bool {
    work_goal == WorkGoal::UseBonemeal && activity == Activity::Work && session_active
}

/// `HarvestFarmland`/`UseBonemeal`: `nextOkStartTime = gameTime + 20/40`
/// после удачного действия.
fn farm_action_delay(goal: WorkGoal) -> i64 {
    if goal == WorkGoal::UseBonemeal {
        40
    } else {
        20
    }
}

/// `HarvestFarmland`/`UseBonemeal.timeWorkedSoFar`: сессия 200/80 тиков.
fn farm_session_ticks(goal: WorkGoal) -> i64 {
    if goal == WorkGoal::UseBonemeal {
        80
    } else {
        200
    }
}

/// `HarvestFarmland.tick`: `gameTime > nextOkStartTime` (строго);
/// `UseBonemeal.tick`: `gameTime >= nextWorkCycleTime`.
fn farm_work_ready(now: i64, next: i64, goal: WorkGoal) -> bool {
    if goal == WorkGoal::UseBonemeal {
        now >= next
    } else {
        now > next
    }
}

/// `getValidFarmland`/`pickNextTarget`: равномерно случайная цель.
fn random_target(targets: &[[i32; 3]]) -> Option<[i32; 3]> {
    if targets.is_empty() {
        return None;
    }
    Some(targets[rand::random::<usize>() % targets.len()])
}

/// `validFarmlandAroundVillager.remove(aboveFarmlandPos)`.
fn drop_farm_target(valid: &mut Vec<[i32; 3]>, current: [i32; 3]) {
    valid.retain(|p| *p != current);
}

/// Итог одного тика `HarvestFarmland`/`UseBonemeal.tick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FarmAct {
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
fn digest_food(food_level: i32) -> i32 {
    food_level - 12
}

/// `Villager.getBreedOffspring`: тип ребёнка — 50% биом (`< 0.5`),
/// 25% тип родителя (`< 0.75`), иначе тип партнёра.
fn offspring_kind(roll: f64, biome_kind: &str, parent: &str, partner: &str) -> String {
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
fn bonemeal_ready(tick_count: i64, last_session: i64) -> bool {
    tick_count % 10 == 0 && (last_session == 0 || last_session + 160 <= tick_count)
}

/// Итог [`PlayPlan::fall_step`].
#[derive(Default)]
struct Fell {
    moved: bool,
    damage: Option<f32>,
}

/// Ближе этого по горизонтали обычная ходьба считает цель достигнутой.
const ARRIVED: f64 = 0.8;

/// Множитель скорости `WalkTarget`: у поведения свой, иначе обычная прогулка.
fn walk_modifier(move_speed: f64, trader: TraderKind) -> f64 {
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
fn walk_blocks(trader: TraderKind, modifier: f64) -> f64 {
    // `MOVEMENT_SPEED`: у жителя 0.5, у странствующего торговца — 0.7 по умолчанию.
    let attribute = if trader == TraderKind::Wandering {
        0.7
    } else {
        0.5
    };
    let speed = attribute * modifier;
    speed * speed * 0.98 / (1.0 - 0.6 * 0.91)
}

/// `MoveToTargetSink.reachedTarget`: `distManhattan <= closeEnoughDist`.
fn walk_target_reached(distance: i32, close: i32) -> bool {
    distance <= close.max(0)
}

/// `MoveToTargetSink.canStillUse`: смена блока цели (относительно
/// `lastTargetPos`) останавливает текущую сессию.
fn walk_target_changed(last: Option<[i32; 3]>, cell: [i32; 3]) -> bool {
    last.is_some_and(|last| last != cell)
}

/// `MoveToTargetSink.stop`: застряв, `remainingCooldown = random.nextInt(40)`.
fn stuck_path_cooldown(roll: u32) -> i64 {
    i64::from(roll % 40)
}

/// `Villager.rewardTradeXp`: опыт `3 + nextInt(4)` и +5 при повышении уровня.
fn trade_xp_orb(roll: i32, leveled: bool) -> i32 {
    3 + roll.rem_euclid(4) + if leveled { 5 } else { 0 }
}

/// `Merchant.getNotifyTradeSound`: житель — `villager.yes`, странствующий
/// торговец — собственный звук.
fn notify_trade_sound(wandering: bool) -> &'static str {
    if wandering {
        "minecraft:entity.wandering_trader.yes"
    } else {
        "minecraft:entity.villager.yes"
    }
}

/// `AbstractVillager.getTradeUpdatedSound(valid)`.
fn trade_updated_sound(wandering: bool, valid: bool) -> &'static str {
    match (wandering, valid) {
        (true, true) => "minecraft:entity.wandering_trader.yes",
        (true, false) => "minecraft:entity.wandering_trader.no",
        (false, true) => "minecraft:entity.villager.yes",
        (false, false) => "minecraft:entity.villager.no",
    }
}

/// `AcquirePoi.checkExtraStartConditions`: `requiresFreeTicket && isBaby`
/// — младенец не занимает точку с билетом (работа/встреча).
fn acquire_poi_allowed(requires_free_ticket: bool, is_baby: bool) -> bool {
    !(requires_free_ticket && is_baby)
}

/// `MoveToSkySeeingSpot.hasNoBlocksAbove`: небо видно и высота
/// `MOTION_BLOCKING` не выше ног жителя (`entity.getY()`).
fn sky_spot_ok(can_see_sky: bool, heightmap_y: i32, entity_y: f64) -> bool {
    can_see_sky && f64::from(heightmap_y) <= entity_y
}

/// `ValidateNearbyPoi.bedIsOccupiedByVillager`: `getEntitiesOfClass(Villager,
/// new AABB(BlockPos))` — AABB жителя (0.6 × 1.95) пересекает единичный куб.
fn villager_touches_block(pos: [f64; 3], block: [i32; 3]) -> bool {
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
fn sensor_near(a: [f64; 3], b: [f64; 3]) -> bool {
    (a[0] - b[0]).abs() <= 16.0 && (a[1] - b[1]).abs() <= 16.0 && (a[2] - b[2]).abs() <= 16.0
}

/// `BehaviorUtils.targetIsValid`: цель в `NEAREST_VISIBLE_LIVING_ENTITIES`
/// (бокс 16) и видима (`entityIsVisible`).
fn trade_target_visible(from: [f64; 3], to: [f64; 3], visible: bool) -> bool {
    sensor_near(from, to) && visible
}

/// `InteractWith.of(VILLAGER, 8, ...)`: `is(VILLAGER)` и
/// `distanceToSqr <= 64` (+ видимость сенсора).
fn interact_with_villager_ok(dist2: f64, visible: bool) -> bool {
    dist2 <= 64.0 && visible
}

/// `SetRaidStatus`/`ResetRaidStatus`: `getRandom().nextInt(20) == 0`.
fn brain_roll_20(roll: u32) -> bool {
    roll.is_multiple_of(20)
}

/// `ResetRaidStatus`: при отсутствии рейда (или `isStopped`/`isLoss`)
/// вернуть `IDLE` и расписание, очистив raid-память.
fn reset_raid_status(roll: u32, no_raid: bool) -> bool {
    brain_roll_20(roll) && no_raid
}

/// `SetHiddenState.create(15, 3)`: HIDE длится 15 секунд (300 тиков),
/// укрытие считается достигнутым ближе 3 блоков.
const HIDDEN_STATE_TICKS: i64 = 300;
const HIDDEN_STATE_CLOSE_ENOUGH: f64 = 3.0;

/// `SetHiddenState`: `HEARD_BELL_TIME + 300 <= gameTime`.
fn bell_hide_until(now: i64) -> i64 {
    now + HIDDEN_STATE_TICKS
}

/// `SetHiddenState`: после окна HIDE память `HIDING_PLACE`/`HEARD_BELL_TIME`
/// очищается и активность возвращается расписанию.
fn hidden_state_expired(until: i64, now: i64) -> bool {
    until != 0 && now >= until
}

/// `SetHiddenState`: `counter > 300 || HEARD_BELL_TIME + 300 <= now` —
/// счётчик растёт только рядом с укрытием, поэтому выход по времени.
fn hidden_state_should_end(counter: i32, until: i64, now: i64) -> bool {
    i64::from(counter) > HIDDEN_STATE_TICKS || hidden_state_expired(until, now)
}

/// `LocateHidingPlace`: `PoiManager.find(…, closeEnough + 1, …)`.
fn hiding_search_radius(close_enough: i32) -> i32 {
    close_enough + 1
}

/// `CelebrateVillagersSurvivedRaid(600, 600)`: поведение идёт 600 тиков.
fn celebrate_window(now: i64) -> i64 {
    now + 600
}

/// `TriggerGate.triggerOneShuffled` пакета RAID: первый в перестановке —
/// `MoveToSkySeeingSpot` (вес 5), иначе `VillageBoundRandomStroll` (вес 2).
fn victory_first_goal(roll: u32) -> bool {
    roll % 7 < 5
}

/// `LocateHidingPlace`: ближайший дом принимается, только если он ближе
/// `closeEnough` от жителя; иначе берётся случайный дом в радиусе.
fn hiding_near_enough(pos: [f64; 3], place: [i32; 3], close_enough: f64) -> bool {
    closer_to_center_than(pos, place, close_enough)
}

/// `ReactToBell`: звон слышен в 32 блоках от центра колокола
/// (`BellBlockEntity.updateEntities` → `closerToCenterThan(position, 32.0)`).
fn bell_alert_range(pos: [f64; 3], bell: [f64; 3]) -> bool {
    crate::mobs::dist2(pos, bell) < 32.0 * 32.0
}

/// `BlockPos.closerThan(Vec3i, d)`: расстояние между блок-координатами
/// строго меньше `d` (без центра блока).
fn block_closer_than(a: [i32; 3], b: [i32; 3], d: f64) -> bool {
    let dx = f64::from(a[0] - b[0]);
    let dy = f64::from(a[1] - b[1]);
    let dz = f64::from(a[2] - b[2]);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `BlockPos.closerToCenterThan(Position, d)`: расстояние от центра блока
/// `(x + 0.5, y + 0.5, z + 0.5)` строго меньше `d`.
fn closer_to_center_than(pos: [f64; 3], block: [i32; 3], d: f64) -> bool {
    let dx = pos[0] - (f64::from(block[0]) + 0.5);
    let dy = pos[1] - (f64::from(block[1]) + 0.5);
    let dz = pos[2] - (f64::from(block[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `RingBell`: `nextFloat() > 0.95` — примерно 5% за тик.
fn ring_bell_roll(roll: f32) -> bool {
    roll > 0.95
}

/// `RingBell.RING_BELL_FROM_DISTANCE`.
const RING_BELL_FROM_DISTANCE: f64 = 3.0;

/// `SetWalkTargetFromBlockMemory(MEETING_POINT, speed, 2, 150, 200)`.
const PRE_RAID_CLOSE: i32 = 2;
const PRE_RAID_MAX_DISTANCE: i32 = 150;
const PRE_RAID_MAX_TIME: i64 = 200;

/// `Heightmap.Types.MOTION_BLOCKING.isOpaque`: `blocksMotion()` (флаг
/// `SOLID`) или непустая жидкость (включая waterlogged-блоки). Растения,
/// факелы и прочие блоки без коллизии столбец не перекрывают.
fn motion_blocking_state(solid: bool, name: &str, waterlogged: bool) -> bool {
    solid
        || waterlogged
        || matches!(
            name,
            "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
        )
}

/// `LivingEntity.getFluidJumpThreshold`: `eyeHeight < 0.4 ? 0 : 0.4`;
/// у жителя рост глаз 1.62, значит порог 0.4.
const FLUID_JUMP_THRESHOLD: f64 = 0.4;

/// `Swim.create(0.8f)` в core-пакете жителей.
const SWIM_JUMP_CHANCE: f32 = 0.8;

/// `LivingEntity.jumpInLiquid`: `setDeltaMovement(y + 0.04)`.
const JUMP_IN_LIQUID: f64 = 0.04;

/// `Swim.checkExtraStartConditions`: жидкость глубже 0.4 блока или лава.
fn swim_gate(fluid_height: f64, in_lava: bool) -> bool {
    in_lava || fluid_height > FLUID_JUMP_THRESHOLD
}

/// `Swim.tick`: `random.nextFloat() < 0.8` — `JumpControl.jump()`.
fn swim_should_jump(roll: f32) -> bool {
    roll < SWIM_JUMP_CHANCE
}

/// Импульс `jumpInLiquid` за тик, но не выше поверхности жидкости.
fn swim_impulse(y: f64, surface: f64) -> f64 {
    (y + JUMP_IN_LIQUID).min(surface.max(y))
}

/// `Behavior.start` для `ShowTradesToPlayer(400, 1600)`:
/// `endTimestamp = now + 400 + nextInt(1600 + 1 − 400)`.
fn show_trades_end(now: i64, roll: u32) -> i64 {
    now + 400 + i64::from(roll % 1201)
}

/// `SetLookAndInteract.create(PLAYER, 4)`: `distanceToSqr <= 4 * 4`
/// (в пределах 4 блоков) и цель видна (`NEAREST_VISIBLE_LIVING_ENTITIES`).
fn look_and_interact_near(dist2: f64, visible: bool) -> bool {
    dist2 <= 4.0 * 4.0 && visible
}

/// `JumpOnBed`: `remainingJumps = 3 + nextInt(4)`, 100 тиков на дорогу,
/// кулдаун между прыжками 5.
const JUMP_ON_BED_MIN: i32 = 3;
const JUMP_ON_BED_ROLL: u32 = 4;
const JUMP_ON_BED_REACH: i32 = 100;
const JUMP_ON_BED_COOLDOWN: i32 = 5;

/// `JumpOnBed.start`: `3 + nextInt(4)`.
fn initial_bed_jumps(roll: u32) -> i32 {
    JUMP_ON_BED_MIN + i32::try_from(roll % JUMP_ON_BED_ROLL).unwrap_or(0)
}

/// `JumpOnBed.canStillUse`: `tiredOfWalking || tiredOfJumping`.
fn jump_on_bed_tired(on_bed: bool, reach: i32, jumps: i32) -> bool {
    (!on_bed && reach <= 0) || (on_bed && jumps <= 0)
}

/// `JumpOnBed`: `JumpControl.jump()` ставит `setDeltaMovement(0, 0.42, 0)`,
/// затем `LivingEntity.travel` каждый тик делает `y += vy; vy = (vy − 0.08) ·
/// 0.98` — высота прыжка через `ticks` тиков.
fn bed_jump_offset(ticks: i32) -> f64 {
    let mut vel = crate::mobs::JUMP;
    let mut y = 0.0;
    for _ in 0..ticks {
        y += vel;
        vel = (vel - crate::mobs::GRAVITY) * crate::mobs::AIR_DRAG;
    }
    y
}

/// Первый тик после прыжка, на котором смещение снова `<= 0` (приземление).
fn bed_jump_land_tick() -> i32 {
    for ticks in 1..=40 {
        if bed_jump_offset(ticks) <= 0.0 {
            return ticks;
        }
    }
    40
}

/// `Villager.die`: шанс заражения зомби по сложности (0 мирная/лёгкая,
/// 0.5 обычная, 1 сложная).
fn zombie_infection_chance(difficulty: u8) -> f64 {
    match difficulty {
        2 => 0.5,
        3 => 1.0,
        _ => 0.0,
    }
}

/// `Mth.atan2`-подобный yaw взгляда из `from` в `to`.
/// Точка остановки в `close` блоках от цели (`WalkTarget.closeEnoughDist`).
fn stop_point(from: [f64; 3], target: [f64; 3], close: f64) -> Option<[f64; 3]> {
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
fn look_category_weight(category: crate::mobs::Category) -> u32 {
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
fn villager_voice_pitch(v: &Villager) -> f32 {
    voice_pitch(v.age < 0)
}

/// `Villager.golemSpawnConditionsMet`: `LAST_SLEPT` не старше
/// 24000 тиков.
fn golem_spawn_conditions_met(last_slept: i64, now: i64) -> bool {
    last_slept != 0 && now - last_slept < 24_000
}

fn voice_pitch(baby: bool) -> f32 {
    let r = rand::random::<f32>() - rand::random::<f32>();
    r * 0.2 + if baby { 1.5 } else { 1.0 }
}

fn look_yaw(from: [f64; 3], to: [f64; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    (-dx).atan2(dz).to_degrees() as f32
}

/// Снимок жителя для сенсоров: id, UUID и позиция.
type VillagerRef = (i32, u128, [f64; 3]);
/// Узлы пути жителя: id, позиция, `from`, `to`.
type VillagerPath = (i32, [f64; 3], [i32; 3], [i32; 3]);
/// Профессия и голод жителя для `TradeWithVillager`.
type VillagerProfile = (i32, String, bool);

/// Отправка движения жителя: id, позиция, yaw, прошлая позиция, on_ground.
type VillagerMove = (i32, [f64; 3], f32, [i64; 3], bool);

/// Отложенное рождение (`VillagerMakeLove.tryToGiveBirth`): нельзя спавнить
/// ребёнка под блокировкой жителей, поэтому запрос выполняется после цикла.
struct Birth {
    parent: i32,
    partner: Option<i32>,
    pos: [f64; 3],
    kind: String,
    bed: [i32; 3],
}

/// `timeline/villager_schedule.json` 26.3 (взрослый житель).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Play,
    Work,
    Meet,
    Rest,
}

impl Activity {
    /// Ключевые кадры: 10 idle, 2000 work, 9000 meet, 11000 idle, 12000 rest.
    fn at(day_time: i64) -> Self {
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
    fn at_baby(day_time: i64) -> Self {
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

impl Goal {
    fn priority(self) -> i32 {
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

/// `SetRaidStatus`: фаза по состоянию рейда.
fn raid_phase(groups: i32, alive: i32, cooldown: i64, celebration: i32) -> RaidPhase {
    if celebration > 0 {
        return RaidPhase::Victory;
    }
    if groups == 0 || (alive == 0 && cooldown > 0) {
        RaidPhase::PreRaid
    } else {
        RaidPhase::Raid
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
fn validate_poi(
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
fn weighted_pick<T: Copy>(items: &[(T, u32)], roll: u32) -> Option<T> {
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
fn work_weights(profession: &str) -> Vec<(WorkGoal, u32)> {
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
fn meet_weights() -> Vec<(MeetGoal, u32)> {
    vec![(MeetGoal::Stroll, 2), (MeetGoal::Socialize, 2)]
}

/// `DoNothing(min, max)`: idle 30..60, play/rest 20..40.
fn do_nothing_ticks(activity: Activity, roll: u32) -> i32 {
    match activity {
        Activity::Idle => 30 + i32::try_from(roll % 31).unwrap_or(0),
        _ => 20 + i32::try_from(roll % 21).unwrap_or(0),
    }
}

/// Веса `getRestPackage` RunOne без `HOME`: 1/4/2/2.
fn rest_weights() -> Vec<(RestGoal, u32)> {
    vec![
        (RestGoal::ClosestHome, 1),
        (RestGoal::Brownian, 4),
        (RestGoal::ClosestVillage, 2),
        (RestGoal::DoNothing, 2),
    ]
}

/// Веса `getIdlePackage` (RunOne): взаимодействие 2, остальное по 1.
fn idle_weights() -> Vec<(IdleGoal, u32)> {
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
fn play_weights() -> Vec<(IdleGoal, u32)> {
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
fn goals_for(activity: Activity, has_home: bool, has_job: bool, has_meeting: bool) -> Vec<Goal> {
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

/// Вид торговца: обычный житель или странствующий торговец.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraderKind {
    Villager,
    Wandering,
}

impl TraderKind {
    pub fn entity_name(self) -> &'static str {
        match self {
            TraderKind::Villager => "minecraft:villager",
            TraderKind::Wandering => "minecraft:wandering_trader",
        }
    }
}

/// Рабочий блок профессии (`VillagerProfession.workstation`).
fn workstation(profession: &str) -> Option<&'static str> {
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
fn work_sound(profession: &str) -> Option<String> {
    let short = profession.strip_prefix("minecraft:")?;
    workstation(profession)?;
    Some(format!("minecraft:entity.villager.work_{short}"))
}

/// `SecondaryJobSiteSensor`: ближайшая грядка в радиусе `radius` от работы.
impl PlayPlan {
    /// `SecondaryPoiSensor`: грядки в ±4 по XZ и ±2 по Y вокруг жителя.
    fn secondary_job_sites(&self, pos: [f64; 3]) -> Vec<[i32; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let mut out = Vec::new();
        for dx in -4..=4 {
            for dy in -2..=2 {
                for dz in -4..=4 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    if self
                        .block(p)
                        .is_some_and(|s| self.state_name(s).ends_with("farmland"))
                    {
                        out.push(p);
                    }
                }
            }
        }
        out
    }

    /// `Villager.wantsToSpawnGolem`: спал за последние 24000 тиков и не
    /// видел голема (`GOLEM_DETECTED_RECENTLY`, 599 тиков).
    fn wants_golem(v: &Villager, now: i64, golems: &[[f64; 3]]) -> bool {
        let slept = golem_spawn_conditions_met(v.last_slept, now);
        let seen = now < v.golem_seen
            || golems
                .iter()
                .any(|g| crate::mobs::dist2(*g, v.pos) <= 48.0 * 48.0);
        slept && !seen
    }

    /// `Villager.spawnGolemIfNeeded`: согласие 5 соседей в 10 блоках
    /// (3 в панике `VillagerPanicTrigger`), затем `trySpawnMob`.
    fn spawn_golem_if_needed(&self, id: i32, needed: usize, golems: &[[f64; 3]]) {
        let now = self.game_time();
        let (origin, wanters) = {
            let villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get(&id) else { return };
            if !Self::wants_golem(v, now, golems) {
                return;
            }
            let origin = v.pos;
            let mut wanters = Vec::new();
            for (&other, o) in villagers.iter() {
                if crate::mobs::dist2(o.pos, origin) > 10.0 * 10.0 {
                    continue;
                }
                if Self::wants_golem(o, now, golems) {
                    wanters.push(other);
                    if wanters.len() >= 5 {
                        break;
                    }
                }
            }
            (origin, wanters)
        };
        if wanters.len() < needed {
            return;
        }
        if !self.spawn_village_golem(origin) {
            return;
        }
        let mut villagers = self.sim().villagers.lock().unwrap();
        for other in wanters {
            if let Some(v) = villagers.get_mut(&other) {
                v.golem_seen = now + 599;
            }
        }
    }

    /// `SpawnUtil.trySpawnMob(..., LEGACY_IRON_GOLEM)`: до 10 попыток в
    /// радиусе ±10 по XZ и ±6 по Y, нужны твёрдая земля и 2 воздуха.
    fn spawn_village_golem(&self, origin: [f64; 3]) -> bool {
        let base = [
            origin[0].floor() as i32,
            origin[1].floor() as i32,
            origin[2].floor() as i32,
        ];
        for _ in 0..10 {
            let dx = i32::try_from(rand::random::<u32>() % 21).unwrap_or(10) - 10;
            let dz = i32::try_from(rand::random::<u32>() % 21).unwrap_or(10) - 10;
            let dy = i32::try_from(rand::random::<u32>() % 13).unwrap_or(6) - 6;
            let feet = [base[0] + dx, base[1] + dy, base[2] + dz];
            if self.walk_blocked(feet)
                || self.walk_blocked([feet[0], feet[1] + 1, feet[2]])
                || !self.walk_blocked([feet[0], feet[1] - 1, feet[2]])
            {
                continue;
            }
            let pos = [feet[0] as f64 + 0.5, feet[1] as f64, feet[2] as f64 + 0.5];
            if self
                .spawn_mob(
                    crate::mobs::Species::IronGolem,
                    pos,
                    0.0,
                    false,
                    Some("MOB_SUMMONED"),
                )
                .is_some()
            {
                return true;
            }
        }
        false
    }

    /// Строки сделки для Java (см. `Trades.recipe`).
    fn offer_lines(&self, o: &Offer) -> String {
        let cost = |(item, count): (i32, i32), extra: u32| {
            let stack = Stack {
                item,
                count,
                damage: 0,
                extra,
            };
            crate::stack_nbt::to_line(stack, self.item_name(item))
        };
        format!(
            "{} {} {} {} {} {} {} {}\n{}\n{}\n{}",
            o.uses,
            o.max_uses,
            o.xp,
            o.price_mul,
            o.demand,
            o.special_price,
            u8::from(o.reward_exp),
            u8::from(o.ignore_discounts),
            cost(o.buy, o.wants[0]),
            o.buy_b.map_or_else(|| "-".into(), |b| cost(b, o.wants[1])),
            crate::stack_nbt::to_line(o.sell, self.item_name(o.sell.item)),
        )
    }

    fn offer_from_lines(&self, text: &str) -> Option<Offer> {
        let lines: Vec<&str> = text.split('\n').collect();
        let [head, a, b, sell] = lines[..] else {
            return None;
        };
        let n: Vec<f64> = head.split(' ').filter_map(|v| v.parse().ok()).collect();
        let stack = |l: &str| crate::stack_nbt::from_line(l, |n| self.item_id(n));
        let buy = stack(a)?;
        let [uses, max_uses, xp, mul, demand, special, exp, ignore] = n[..] else {
            return None;
        };
        Some(Offer {
            buy: (buy.item, buy.count),
            buy_b: stack(b).map(|s| (s.item, s.count)),
            wants: [buy.extra, stack(b).map_or(0, |s| s.extra)],
            sell: stack(sell)?,
            uses: uses as i32,
            max_uses: max_uses as i32,
            xp: xp as i32,
            price_mul: mul as f32,
            demand: demand as i32,
            special_price: special as i32,
            max_stack: self.max_stack(buy.item),
            reward_exp: exp != 0.0,
            ignore_discounts: ignore != 0.0,
        })
    }

    fn villager_token(&self, id: i32, trader: TraderKind) -> String {
        self.object_token(id, trader.entity_name())
    }

    /// `AbstractVillager.tryAcquireTrade`: `VillagerAcquireTradeEvent` на сделку.
    /// Звать без замка жителей.
    fn acquire_trades(&self, id: i32, offers: Vec<Offer>) -> Vec<Offer> {
        if !self.event_listens(Event::VillagerAcquireTrade) {
            return offers;
        }
        let token = self.villager_token(id, TraderKind::Villager);
        offers
            .into_iter()
            .filter_map(|o| {
                let reply = self.sync_event(Event::VillagerAcquireTrade, || {
                    format!("{token}\n{}", self.offer_lines(&o))
                });
                match reply.as_deref() {
                    Some("c") => None,
                    Some(text) if !text.is_empty() => self.offer_from_lines(text),
                    _ => Some(o),
                }
            })
            .collect()
    }

    /// `PlayerTradeEvent`: `None` — отменено, иначе растить ли `uses` и давать
    /// ли опыт.
    pub(super) fn trade_event(&self, player: Uuid, id: i32, offer: &Offer) -> Option<(bool, bool)> {
        if id < 0 {
            let reply = self.sync_player_event(Event::PlayerPurchase, player, || {
                format!("{id}\n{}", self.offer_lines(offer))
            });
            return match reply.as_deref().map(str::trim) {
                Some("c") => None,
                Some(r) if r.len() == 3 => Some((r.starts_with('1'), r.ends_with('1'))),
                _ => Some((true, offer.reward_exp)),
            };
        }
        if !self.event_listens(Event::PlayerTrade) {
            return Some((true, offer.reward_exp));
        }
        let trader = self.sim().villagers.lock().unwrap().get(&id)?.trader;
        let reply = self.sync_player_event(Event::PlayerTrade, player, || {
            format!(
                "{}\n{}",
                self.villager_token(id, trader),
                self.offer_lines(offer)
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) if r.len() == 3 => Some((r.starts_with('1'), r.ends_with('1'))),
            _ => Some((true, offer.reward_exp)),
        }
    }

    /// Смена профессии после обхода жителей: `VillagerCareerChangeEvent`,
    /// затем данные и сделки. `None` — отменено или житель пропал.
    fn change_career(
        &self,
        (id, profession, reason): (i32, String, &str),
    ) -> Option<(i32, String, String, i32)> {
        let mut profession = profession;
        let reply = self.sync_event(Event::VillagerCareer, || {
            format!(
                "{} {profession} {reason}",
                self.villager_token(id, TraderKind::Villager)
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => return None,
            Some(own) if !own.is_empty() => own.clone_into(&mut profession),
            _ => {}
        }
        let (kind, pos) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let v = villagers.get_mut(&id)?;
            v.profession.clone_from(&profession);
            v.xp = 0;
            v.level = 1;
            v.offers.clear();
            (v.kind.clone(), v.pos)
        };
        let offers = self.acquire_trades(id, self.offers_for(&profession, 1, &kind, pos));
        self.sim().villagers.lock().unwrap().get_mut(&id)?.offers = offers;
        Some((id, kind, profession, 1))
    }

    /// Жители, начавшие работу в этом тике: пополнение с событиями плагинов.
    fn restock_due(&self, now: i64) {
        let due: Vec<(i32, Villager)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter_mut()
            .filter_map(|(&id, v)| std::mem::take(&mut v.restock_due).then(|| (id, v.clone())))
            .collect();
        for (id, mut v) in due {
            self.try_restock(id, &mut v, now);
            if let Some(live) = self.sim().villagers.lock().unwrap().get_mut(&id) {
                live.offers = v.offers;
                live.last_restock = v.last_restock;
                live.last_restock_check_day = v.last_restock_check_day;
                live.restocks_today = v.restocks_today;
            }
        }
    }

    /// `Villager.shouldRestock` + `restock` (на старте `WorkAtPoi`).
    fn try_restock(&self, id: i32, v: &mut Villager, now: i64) {
        let mut cancelled = |v: &Villager, o: &Offer| {
            let Some(reply) = self.sync_event(Event::VillagerReplenish, || {
                replenish_event_arg(
                    self.active_dim().key(),
                    id,
                    v.uuid,
                    v.trader.entity_name(),
                    v.pos,
                    v.yaw,
                    o,
                    |item| self.item_name(item),
                )
            }) else {
                return false;
            };
            reply.trim() == "c"
        };
        let mut update_prices = |v: &mut Villager| {
            if let Some(player) = v.trading_player {
                let amplifier = self.hero_amplifier(player);
                let reputation = v.reputation(player.as_u128());
                v.update_special_prices(amplifier, reputation);
            }
        };
        restock_trades(v, now, &mut cancelled, &mut update_prices);
    }

    /// `LivingEntity.tickEffects` для жителя: из торговли приходит только
    /// `regeneration` на 200 тиков (лечит 1 HP раз в 50 тиков).
    fn tick_villager_effects(&self, v: &mut Villager) {
        if v.effects.is_empty() {
            return;
        }
        let regen = self.survival.effects.get("minecraft:regeneration").copied();
        let mut heal = 0.0;
        for e in &mut v.effects {
            if regen == Some(e.id)
                && crate::survival::effect_due(e.duration, e.age, 50, e.amplifier)
            {
                heal += 1.0;
            }
            if e.duration < 0 {
                e.age = e.age.wrapping_add(1);
            } else if e.duration > 0 {
                e.duration -= 1;
            }
        }
        v.effects.retain(|e| e.duration != 0);
        if heal > 0.0 {
            v.health = (v.health + heal).min(20.0);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Offer {
    pub buy: (i32, i32),
    pub buy_b: Option<(i32, i32)>,
    /// Компоненты, которых требует каждая цена; 0 — подойдёт любой такой предмет.
    pub wants: [u32; 2],
    pub sell: Stack,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub price_mul: f32,
    pub demand: i32,
    /// `MerchantOffer.specialPriceDiff` (скидка героя и репутация).
    pub special_price: i32,
    /// `ItemStack.getMaxStackSize()` цены (верхняя граница `getModifiedCostCount`).
    pub max_stack: i32,
    /// `MerchantOffer.rewardExp`: выдавать ли опыт за сделку.
    pub reward_exp: bool,
    /// `Paper.IgnoreDiscounts`: не применять скидки репутации и героя.
    pub ignore_discounts: bool,
}

/// Сделка в `merchant_offers`.
fn wire_offer(o: &Offer) -> inv::MerchantOffer {
    inv::MerchantOffer {
        // `writeToStream` шлёт `getItemCostA()` — базовую цену без
        // скидок; клиент сам применяет demand/priceMultiplier/diff.
        buy: o.buy,
        buy_b: o.buy_b,
        wants: o.wants,
        sell: Some(o.sell),
        out_of_stock: o.out_of_stock(),
        uses: o.uses,
        max_uses: o.max_uses,
        xp: o.xp,
        price_diff: o.special_price,
        price_mul: o.price_mul,
        demand: o.demand,
    }
}

/// `ItemCost.test`: предмет и нужные компоненты, без числа.
fn pays(s: &Stack, item: i32, wants: u32) -> bool {
    s.item == item && crate::survival::components_satisfy(s.extra, wants)
}

impl Offer {
    fn out_of_stock(&self) -> bool {
        self.uses >= self.max_uses
    }

    /// `MerchantOffer.satisfiedBy`: цена есть в слоте в нужном количестве.
    fn satisfied(&self, a: Slot, b: Slot) -> bool {
        let check = |s: Slot, (item, count): (i32, i32), wants: u32| {
            s.is_some_and(|s| s.count >= count && pays(&s, item, wants))
        };
        if !check(a, (self.buy.0, self.price()), self.wants[0]) {
            return false;
        }
        match self.buy_b {
            Some(cost) => check(b, cost, self.wants[1]),
            None => true,
        }
    }

    /// `MerchantOffer.take`: списывает цену A (`getModifiedCostCount`) и B
    /// (сырое количество `ItemCost.count()`); `false` — стеков не хватает.
    pub(super) fn take(&self, a: &mut Slot, b: &mut Slot) -> bool {
        if !self.satisfied(*a, *b) {
            return false;
        }
        let shrink = |slot: &mut Slot, item: i32, count: i32| {
            if let Some(s) = slot
                && s.item == item
            {
                s.count -= count;
                if s.count <= 0 {
                    *slot = None;
                }
            }
        };
        shrink(a, self.buy.0, self.price());
        if let Some((item, count)) = self.buy_b {
            shrink(b, item, count);
        }
        true
    }

    pub(super) fn price(&self) -> i32 {
        // `MerchantOffer.getModifiedCostCount`: base + demand + specialPrice,
        // clamp(1..=предмет.getMaxStackSize()).
        let base = self.buy.1.max(1);
        let demand = ((base as f32 * self.demand as f32 * self.price_mul).floor() as i32).max(0);
        (base + demand + self.special_price).clamp(1, self.max_stack.max(1))
    }

    /// `Villager.updateSpecialPrices`: репутация и скидка героя деревни.
    fn apply_special_prices(&mut self, amplifier: Option<u8>, reputation: i32) {
        // `resetSpecialPrices` сбрасывает diff, `ignoreDiscounts` пропускает скидки.
        self.special_price = 0;
        if self.ignore_discounts {
            return;
        }
        if reputation != 0 {
            // `addToSpecialPriceDiff(-floor(reputation * priceMultiplier))`.
            self.special_price -= (reputation as f32 * self.price_mul).floor() as i32;
        }
        if let Some(amplifier) = amplifier {
            let modifier = 0.3 + 0.0625 * f64::from(amplifier);
            let reduction = (modifier * f64::from(self.buy.1.max(1))).floor() as i32;
            self.special_price -= reduction.max(1);
        }
    }
}

/// `MerchantOffers.getRecipeFor`: подсказка `selectionHint > 0` проверяется
/// только сама (без fallback), иначе — первая подходящая сделка.
fn merchant_recipe_for(offers: &[Offer], a: Slot, b: Slot, hint: usize) -> Option<usize> {
    if hint > 0 && hint < offers.len() {
        return offers.get(hint).filter(|o| o.satisfied(a, b)).map(|_| hint);
    }
    offers.iter().position(|o| o.satisfied(a, b))
}

#[derive(Clone, Debug)]
pub struct Villager {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub uuid: Uuid,
    pub trader: TraderKind,
    pub kind: String,
    pub profession: String,
    pub level: i32,
    pub xp: i32,
    pub offers: Vec<Offer>,
    /// `WanderingTrader.DespawnDelay`: 0 - не исчезает.
    pub despawn_delay: i32,
    /// `WanderingTrader.WanderTarget`: цель прогулки.
    pub wander_target: Option<[i32; 3]>,
    /// Игровое время последнего пополнения (`LastRestock`).
    pub last_restock: i64,
    /// `RestocksToday`.
    pub restocks_today: i32,
    /// `lastRestockCheckDay`: день последней проверки (сброс бюджета за день).
    pub last_restock_check_day: i64,
    /// Начал работу в этом тике: пополнение ждёт конца обхода.
    pub restock_due: bool,
    /// Последняя проверка рабочего блока (в игровых тиках).
    /// Занятое рабочее место; `None` — безработный или место потеряно.
    pub job_site: Option<[i32; 3]>,
    /// `POTENTIAL_JOB_SITE`: точка, к которой житель идёт для получения
    /// профессии (`GoToPotentialJobSite`, таймаут 1200 тиков).
    pub potential_job_site: Option<[i32; 3]>,
    pub potential_job_since: i64,
    /// Тик последней проверки профессии по точкам интереса.
    /// `AcquirePoi`: время следующего сканирования (jitter 20..40).
    pub last_job_check: i64,
    /// `JitteredLinearRetry`: недостижимые рабочие точки (точка → retry).
    pub failed_job_pois: std::collections::HashMap<[i32; 3], JobRetry>,
    pub custom_name: Option<String>,
    pub persistent: bool,
    /// `GiveGiftToHero.timeUntilNextGift`: тики до подарка.
    pub gift_timer: i32,
    /// `GiveGiftToHero`: пауза на поворот головы перед броском.
    pub gift_wait: Option<i32>,
    /// `GossipContainer`: UUID игрока -> значения `GossipType::ALL`.
    pub gossips: BTreeMap<u128, [i32; 5]>,
    /// `lastGossipDecayTime`.
    pub last_gossip_decay: i64,
    /// `Villager.lastTradedPlayer`: TRADE-слух и event 14 в следующем
    /// `customServerAiStep` (не сохраняется в NBT).
    pub last_traded_player: Option<Uuid>,
    /// `LivingEntity.health`.
    pub health: f32,
    /// `LivingEntity.activeEffects` (из торговли — `regeneration`).
    pub effects: Vec<crate::survival::Effect>,
    /// Текущее занятие по `villager_schedule`.
    pub activity: Activity,
    /// `MemoryModuleType.HOME`: занятая кровать.
    pub home: Option<[i32; 3]>,
    /// Точка, к которой идёт житель (`WalkTarget`).
    pub move_target: Option<[f64; 3]>,
    /// Скорость `WalkTarget` (0.0 — обычная прогулка).
    pub move_speed: f64,
    /// `WalkTarget.getCloseEnoughDist`: `reachedTarget` по Манхэттену.
    pub move_close: i32,
    /// `MoveToTargetSink.remainingCooldown`: до какого тика не двигаемся.
    pub path_cooldown: i64,
    /// `Behavior.endTimestamp` текущей сессии `MoveToTargetSink` (0 — нет).
    pub walk_deadline: i64,
    /// `MoveToTargetSink.lastTargetPos`: смена блока цели останавливает сессию.
    pub walk_target_cell: Option<[i32; 3]>,
    /// Последняя отправленная позиция (`VecDeltaCodec`).
    pub sent_pos: [i64; 3],
    /// `NoAI`: пробы и датапаки отключают мозг.
    pub no_ai: bool,
    /// Счётчик прогулки в `idle`.
    pub wander_timer: i32,
    /// `AcquirePoi(HOME)`: тик следующего поиска кровати (0 — ещё не было).
    pub last_home_check: i64,
    /// `LivingEntity.sleepingPos`: кровать, на которой спит житель.
    pub sleeping: Option<[i32; 3]>,
    /// `Entity.DATA_POSE`: 0 standing, 2 sleeping.
    pub pose: u8,
    /// `SleepInBed.nextOkStartTime`: 40 тиков после пробуждения.
    pub sleep_cooldown: i64,
    /// `MemoryModuleType.DOORS_TO_CLOSE`: открытые жителем двери.
    pub doors_to_close: Vec<[i32; 3]>,
    /// `MemoryModuleType.MEETING_POINT`: колокол на время `meet`.
    pub meeting_point: Option<[i32; 3]>,
    /// `MemoryModuleType.INTERACTION_TARGET`: UUID собеседника.
    pub interaction_target: Option<u128>,
    /// `Villager.lastGossipTime`: 1200 тиков между передачами слухов.
    pub last_gossip_time: i64,
    /// `LivingEntity.lastDamageStamp`: тик последнего урона (сырой источник).
    pub last_hurt_at: Option<i64>,
    /// `LivingEntity.lastDamageSource.getEntity`: uuid последнего обидчика.
    pub last_hurt_entity: Option<u128>,
    /// `LivingEntity.hurtTime`: до какого тика `wasHurtRecently` истинно.
    pub hurt_time: i64,
    /// `HURT_BY`: память `HurtBySensor` (скан раз в 20 тиков).
    pub hurt_by: bool,
    /// `HURT_BY_ENTITY`: память о живом обидчике.
    pub hurt_entity: Option<u128>,
    pub hurt_from: Option<[f64; 3]>,
    /// `NEAREST_HOSTILE`: ближайший видимый монстр (`VillagerHostilesSensor`).
    pub nearest_hostile: Option<[f64; 3]>,
    /// Тики следующих сканов `HurtBySensor`/`VillagerHostilesSensor`; 0 —
    /// скан ещё не назначен (первый со случайным сдвигом 0..19).
    pub hurt_scan_at: i64,
    pub hostile_scan_at: i64,
    /// `Activity.PANIC` активна (`VillagerPanicTrigger.start`).
    pub panicking: bool,
    /// `AgeableMob.age`: <0 ребёнок, >0 кулдаун размножения.
    pub age: i32,
    /// `Entity.tickCount`: тики жизни жителя (UseBonemeal-гейт `% 10`).
    pub tick_count: i64,
    /// `Villager.foodLevel`.
    pub food_level: i32,
    /// `MemoryModuleType.INTERACTION_TARGET` детской игры в салки.
    pub tag_target: Option<u128>,
    /// `SetRaidStatus`: текущая фаза рейда.
    pub raid_phase: RaidPhase,
    /// `MemoryModuleType.HIDING_PLACE`.
    pub hiding_place: Option<[i32; 3]>,
    /// `MemoryModuleType.NEAREST_BED` (сенсор кроватей у малышей).
    pub nearest_bed: Option<[i32; 3]>,
    pub jump_left: i32,
    pub jump_cooldown: i32,
    pub jump_phase: i32,
    pub jump_base_y: f64,
    /// `JumpOnBed.targetBed` (из `NEAREST_BED`).
    pub jump_target: Option<[i32; 3]>,
    /// `JumpOnBed.remainingTimeToReachBed`.
    pub jump_reach: i32,
    pub last_bed_check: i64,
    /// `Entity.onGround`: false в прыжке.
    pub airborne: bool,
    /// Скорость падения, блоков за тик, и сколько уже пролетел (`fallDistance`).
    pub fall_speed: f64,
    pub fallen: f64,
    /// `HarvestFarmland`: цель и пауза между действиями.
    pub farm_target: Option<[i32; 3]>,
    pub farm_cooldown: i64,
    /// `HarvestFarmland.validFarmlandAroundVillager`: снимок целей сессии.
    pub farm_valid: Vec<[i32; 3]>,
    /// `Behavior.endTimestamp`/`timeWorkedSoFar`: сессия 200 тиков
    /// (Harvest) или 80 (UseBonemeal); 0 — сессии нет.
    pub farm_deadline: i64,
    /// `UseBonemeal.lastBonemealingSession`: тик остановки сессии.
    pub last_bonemeal: i64,
    /// `InteractWith` с кошкой (`INTERACTION_TARGET`).
    pub cat_target: Option<[f64; 3]>,
    pub cat_timer: i32,
    /// Выбранная ветка `RunOne` и срок её действия.
    pub work_goal: WorkGoal,
    pub idle_goal: IdleGoal,
    pub meet_goal: MeetGoal,
    pub rest_goal: RestGoal,
    pub work_active: bool,
    /// `WorkAtPoi.lastCheck`: тик последнего успешного старта работы.
    pub work_cooldown: i64,
    /// `Behavior` по умолчанию: 60 тиков работы после успешного старта.
    /// `MemoryModuleType.LAST_WORKED_AT_POI`.
    pub last_worked_at: i64,
    /// `GoToWantedItem`: id предмета-сущности, к которому идёт житель.
    pub pickup_target: Option<i32>,
    pub stroll_cooldown: i64,
    /// `UseBonemeal.start/stop`: в основной руке костная мука во время сессии.
    pub bonemeal_holding: bool,
    pub branch_timer: i32,
    /// `LOOK_TARGET`: точка взгляда и пауза перед новым выбором.
    pub look_at: Option<[f64; 3]>,
    pub look_timer: i32,
    /// `SetLookAndInteract(PLAYER, 4)`: цель-игрок.
    pub player_target: Option<Uuid>,
    pub goal_timer: i32,
    /// `MemoryModuleType.BREED_TARGET` и время рождения.
    pub breed_target: Option<u128>,
    pub breed_partner: Option<i32>,
    pub breed_until: i64,
    /// Ухаживающий рядом: где он и в какой тик звал (`WALK_TARGET` партнёра).
    pub courted: Option<([f64; 3], i64)>,
    /// `InteractWithDoor` cooldown после закрытия двери.
    pub door_node: Option<[i32; 3]>,
    pub door_cooldown: i64,
    /// `AbstractVillager.inventory` (8 слотов).
    pub inventory: [Option<Stack>; 8],
    /// `ShowTradesToPlayer`: игрок, которому показываем сделки.
    pub show_player: Option<Uuid>,
    /// `Behavior.endTimestamp`: сессия длится 400..=1600 тиков.
    pub show_end: i64,
    pub show_items: Vec<Stack>,
    pub show_index: usize,
    pub show_cycle: i32,
    pub show_timer: i32,
    pub show_sent: Option<i32>,
    /// `ShowTradesToPlayer.playerItemStack`: предыдущий предмет в руке.
    pub show_held: Option<Stack>,
    /// `Mob.ambientSoundTime`: -80 после звука/удара, растёт каждый тик.
    pub ambient_timer: i32,
    /// `Villager.tradingPlayer`: игрок с открытым окном торговли.
    pub trading_player: Option<Uuid>,
    /// `LookAndFollowTradingPlayerSink` активен (для `stop`: стереть цели).
    pub trading_follow: bool,
    /// `MemoryModuleType.LAST_SLEPT`: когда заснул (для голема).
    pub last_slept: i64,
    /// `MemoryModuleType.LAST_WOKEN`: когда проснулся (`SleepInBed`).
    pub last_woken: i64,
    /// `GOLEM_DETECTED_RECENTLY`: до какого тика видел голема.
    pub golem_seen: i64,
    /// Узлы текущего шага (`Path.getPreviousNode`/`getNextNode`).
    pub path_from: Option<[i32; 3]>,
    pub path_to: Option<[i32; 3]>,
    /// `Path`: очередь узлов A* от текущей клетки до цели.
    pub nav_path: Vec<[i32; 3]>,
    /// Клетка, для которой построен `nav_path`.
    pub nav_goal: Option<[i32; 3]>,
    /// Когда перестроить путь (`PathNavigation.recomputePath`).
    pub nav_repath: i64,
    /// `CANT_REACH_WALK_TARGET_SINCE`: клетка цели и когда путь застрял.
    pub cant_reach_target: Option<[i32; 3]>,
    pub cant_reach_since: i64,
    /// Последний удар зомби (`Zombie.attackInterval` ≈ 20 тиков).
    pub last_zombie_hit: i64,
    /// `HEARD_BELL_TIME`: до какого тика житель прячется после звонка.
    pub bell_hide_until: i64,
    /// `SetHiddenState`: тики рядом с укрытием (до 4 — потом выход).
    pub hide_counter: i32,
    /// `CelebrateVillagersSurvivedRaid`: до какого тика идёт праздник.
    pub celebrate_until: i64,
    /// `SetClosestHomeAsWalkTarget`: время последнего поиска и кэш
    /// недостижимых домов (точка → до какого тика).
    pub last_home_scan: i64,
    pub failed_homes: std::collections::HashMap<[i32; 3], i64>,
}

/// Состояние окна торговли: к какому жителю и какая сделка выбрана.
impl Villager {
    /// `LivingEntity.addEffect`: сильнее — заменяет, равный — продлевает.
    fn add_effect(&mut self, effect: crate::survival::Effect) {
        if let Some(old) = self.effects.iter_mut().find(|e| e.id == effect.id) {
            if effect.amplifier > old.amplifier
                || (effect.amplifier == old.amplifier && effect.duration > old.duration)
            {
                *old = effect;
            }
        } else {
            self.effects.push(effect);
        }
    }

    /// `Villager.updateSpecialPrices`: сброс скидок, репутация и герой.
    fn update_special_prices(&mut self, amplifier: Option<u8>, reputation: i32) {
        for offer in &mut self.offers {
            offer.apply_special_prices(amplifier, reputation);
        }
    }

    /// `GossipContainer.add`: слияние, предел и отбрасывание значений < 2.
    pub(super) fn add_gossip(&mut self, target: u128, kind: GossipType, amount: i32) {
        let idx = kind.id();
        let old = self.gossips.get(&target).map_or(0, |v| v[idx]);
        let sum = old + amount;
        let mut value = if sum > kind.max() {
            old.max(kind.max())
        } else {
            sum
        };
        if value > kind.max() {
            value = kind.max();
        }
        let entry = self.gossips.entry(target).or_insert([0; 5]);
        if value < 2 {
            entry[idx] = 0;
            if entry.iter().all(|&v| v == 0) {
                self.gossips.remove(&target);
            }
        } else {
            entry[idx] = value;
        }
    }

    /// `Villager.onReputationEventFrom(ZOMBIE_VILLAGER_CURED)`: два слуха
    /// излечившему игроку.
    pub(super) fn cured_by(&mut self, player: u128) {
        self.add_gossip(player, GossipType::MajorPositive, 20);
        self.add_gossip(player, GossipType::MinorPositive, 25);
    }

    /// `Villager.getPlayerReputation`: взвешенная сумма слухов.
    pub(super) fn reputation(&self, target: u128) -> i32 {
        self.gossips.get(&target).map_or(0, |values| {
            GossipType::ALL
                .iter()
                .map(|kind| values[kind.id()] * kind.weight())
                .sum()
        })
    }

    /// `Villager.maybeDecayGossip`: раз в 24000 тиков.
    fn maybe_decay_gossip(&mut self, now: i64) {
        if self.last_gossip_decay == 0 {
            self.last_gossip_decay = now;
            return;
        }
        if now < self.last_gossip_decay + 24_000 {
            return;
        }
        self.gossips.retain(|_, values| {
            for kind in GossipType::ALL {
                let next = values[kind.id()] - kind.decay_per_day();
                values[kind.id()] = if next < 2 { 0 } else { next };
            }
            values.iter().any(|&v| v != 0)
        });
        self.last_gossip_decay = now;
    }
}

/// `BehaviorUtils.throwItem`: `ItemEntity` появляется на `getEyeY() - 0.3`
/// (рост глаз взрослого жителя 1.62).
fn thrown_item_origin(pos: [f64; 3]) -> [f64; 3] {
    [pos[0], pos[1] + 1.62 - 0.3, pos[2]]
}

/// `BehaviorUtils.throwItem`: `normalize(target - thrower.position()) * 0.3`.
fn throw_item_velocity(from: [f64; 3], target: [f64; 3]) -> [f64; 3] {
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
fn gift_table(profession: &str, baby: bool) -> String {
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

/// `GossipType` 26.3: вес, предел и суточный спад.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GossipType {
    MajorNegative,
    MinorNegative,
    MinorPositive,
    MajorPositive,
    Trading,
}

impl GossipType {
    pub const ALL: [GossipType; 5] = [
        GossipType::MajorNegative,
        GossipType::MinorNegative,
        GossipType::MinorPositive,
        GossipType::MajorPositive,
        GossipType::Trading,
    ];

    /// Индекс в массиве значений `Villager.gossips`.
    fn id(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        match self {
            GossipType::MajorNegative => "major_negative",
            GossipType::MinorNegative => "minor_negative",
            GossipType::MinorPositive => "minor_positive",
            GossipType::MajorPositive => "major_positive",
            GossipType::Trading => "trading",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "major_negative" => GossipType::MajorNegative,
            "minor_negative" => GossipType::MinorNegative,
            "minor_positive" => GossipType::MinorPositive,
            "major_positive" => GossipType::MajorPositive,
            "trading" => GossipType::Trading,
            _ => return None,
        })
    }

    fn weight(self) -> i32 {
        match self {
            GossipType::MajorNegative => -5,
            GossipType::MinorNegative => -1,
            GossipType::MinorPositive => 1,
            GossipType::MajorPositive => 5,
            GossipType::Trading => 1,
        }
    }

    fn max(self) -> i32 {
        match self {
            GossipType::MajorNegative => 100,
            GossipType::MinorNegative => 200,
            GossipType::MinorPositive => 25,
            GossipType::MajorPositive => 20,
            GossipType::Trading => 25,
        }
    }

    fn decay_per_day(self) -> i32 {
        match self {
            GossipType::MajorNegative => 10,
            GossipType::MinorNegative => 20,
            GossipType::MinorPositive => 1,
            GossipType::MajorPositive => 0,
            GossipType::Trading => 2,
        }
    }

    fn decay_per_transfer(self) -> i32 {
        match self {
            GossipType::MajorNegative => 10,
            GossipType::MinorNegative => 20,
            GossipType::MinorPositive => 5,
            GossipType::MajorPositive => 20,
            GossipType::Trading => 20,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MerchantWindow {
    pub villager: i32,
    pub selected: Option<usize>,
}

/// Торговец плагина (`CraftMerchantCustom`): только сделки, без сущности.
#[derive(Default)]
pub struct PluginMerchant {
    pub offers: Vec<Offer>,
    pub trader: Option<Uuid>,
}

impl PlayPlan {
    /// Сделки жителя или торговца плагина (номер меньше нуля).
    fn with_offers<R>(&self, id: i32, f: impl FnOnce(&mut Vec<Offer>) -> R) -> Option<R> {
        if id < 0 {
            let mut merchants = self.merchants.lock().unwrap();
            return merchants.get_mut(&id).map(|m| f(&mut m.offers));
        }
        let mut villagers = self.sim().villagers.lock().unwrap();
        villagers.get_mut(&id).map(|v| f(&mut v.offers))
    }

    /// Запросы `Merchant` плагина: `new`, `free <id>`, `get <id>` → игрок и
    /// по четыре строки на сделку, `set <id>\n<строки>`.
    pub(super) fn merchant_request(&self, line: &str) -> String {
        let (head, rest) = line.split_once('\n').unwrap_or((line, ""));
        let mut f = head.split(' ');
        let op = f.next().unwrap_or("");
        let id = f.next().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        match op {
            "new" => {
                let id = self.next_merchant.fetch_sub(1, Ordering::Relaxed);
                self.merchants
                    .lock()
                    .unwrap()
                    .insert(id, PluginMerchant::default());
                id.to_string()
            }
            "free" => {
                self.merchants.lock().unwrap().remove(&id);
                String::new()
            }
            "get" => {
                let merchants = self.merchants.lock().unwrap();
                let Some(m) = merchants.get(&id) else {
                    return String::new();
                };
                let mut out = m.trader.map_or_else(|| "-".to_owned(), |u| u.to_string());
                for o in &m.offers {
                    out.push('\n');
                    out.push_str(&self.offer_lines(o));
                }
                out
            }
            "set" => {
                let lines: Vec<&str> = rest.split('\n').filter(|l| !l.is_empty()).collect();
                let offers: Option<Vec<Offer>> = lines
                    .chunks(4)
                    .map(|c| self.offer_from_lines(&c.join("\n")))
                    .collect();
                let Some(offers) = offers else {
                    return "0".into();
                };
                u8::from(self.with_offers(id, |o| *o = offers).is_some()).to_string()
            }
            _ => {
                unknown_request("merchant", line);
                String::new()
            }
        }
    }

    fn type_of(&self, trader: TraderKind) -> Option<i32> {
        self.survival
            .entity_types
            .get(trader.entity_name())
            .copied()
    }

    fn profession_id(&self, name: &str) -> i32 {
        self.survival
            .villager_professions
            .get(name)
            .copied()
            .unwrap_or(0)
    }

    /// Сделки для профессии: у нас детально описаны только фермер и
    /// странствующий торговец, остальные получают фермерский набор.
    /// Все сделки уровней `1..=level` (`Villager.updateTrades`).
    fn offers_for(&self, profession: &str, level: i32, kind: &str, origin: [f64; 3]) -> Vec<Offer> {
        if profession == "minecraft:none" {
            return Vec::new();
        }
        if profession == "minecraft:wandering_trader" {
            return self.wandering_offers(kind, origin);
        }
        self.offers_for_levels(profession, 1, level.max(1), kind, origin)
    }

    /// Сделки для диапазона уровней (при повышении уровня добавляются
    /// только новые).
    fn offers_for_levels(
        &self,
        profession: &str,
        from: i32,
        to: i32,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        let mut out = Vec::new();
        for level in from.max(1)..=to.max(1) {
            out.extend(self.offers_for_level(profession, level, kind, origin));
        }
        out
    }

    /// Один `TradeSet` уровня: `amount` сделок без повторов, если
    /// `allow_duplicates` не задан.
    fn offers_for_level(
        &self,
        profession: &str,
        level: i32,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        let short = profession.strip_prefix("minecraft:").unwrap_or(profession);
        let Some(set) = self.survival.trades.set(short, level) else {
            return Vec::new();
        };
        self.offers_from_set(set, kind, origin)
    }

    /// `addOffersFromTradeSet`: до `amount` случайных сделок из набора
    /// (`tryAcquireTrade`: пустой оффер не добавляется и убирается из пула).
    fn offers_from_set(
        &self,
        set: &chunkwake_data::trades::TradeSetDef,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        let allowed: Vec<&String> = set
            .trades
            .iter()
            .filter(|id| {
                self.survival.trades.defs.get(*id).is_some_and(|def| {
                    !def.unsupported
                        && def
                            .variants
                            .as_ref()
                            .is_none_or(|variants| variants.iter().any(|v| v == kind))
                })
            })
            .collect();
        if allowed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut pool = allowed.clone();
        while (out.len() as i32) < set.amount {
            if pool.is_empty() {
                break;
            }
            let index = rand::random::<usize>() % pool.len();
            let id = pool[index];
            match self
                .survival
                .trades
                .defs
                .get(id)
                .and_then(|def| self.offer_from_def(def, origin))
            {
                Some(offer) => {
                    out.push(offer);
                    if !set.allow_duplicates {
                        pool.remove(index);
                    }
                }
                None => {
                    pool.remove(index);
                }
            }
        }
        out
    }

    /// `VillagerTrade.getOffer`: предметы, цена, `max_uses`, `xp` и
    /// зачарование из `given_item_modifier`.
    fn offer_from_def(
        &self,
        def: &chunkwake_data::trades::TradeDef,
        origin: [f64; 3],
    ) -> Option<Offer> {
        let buy_item = self.item_id(&def.wants.id)?;
        let sell_item = self.item_id(&def.gives.id)?;
        let mut sell = Stack::new(sell_item, def.gives.count.max(1));
        let mut extra = chunkwake_protocol::components::Extra::default();
        let mut decorated = false;
        let mut extra_cost = 0i32;
        if let Some(spec) = &def.enchant {
            let defs = &self.survival.enchanting.defs;
            let mut rng = rand::thread_rng();
            let enchants: Vec<(i32, i32)>;
            if spec.random {
                // `EnchantRandomlyFunction.run`: равномерный выбор из
                // `options`, затем `nextInt(minLevel, maxLevel)`.
                let book = def.gives.id == "minecraft:book";
                let check = !book && spec.only_compatible;
                let pool: Vec<&chunkwake_data::enchanting::EnchantDef> = defs
                    .iter()
                    .filter(|d| {
                        (spec.options.is_empty() || spec.options.iter().any(|n| n == &d.name))
                            && (!check || d.supported.contains(&def.gives.id))
                    })
                    .collect();
                let ench = *pool.get(rng.gen_range(0..pool.len()))?;
                let level = rng.gen_range(1..=ench.max_level.max(1));
                if spec.include_cost {
                    // `enchantItem`: 2 + nextInt(5 + level*10) + 3*level;
                    // `#double_trade_price` удваивает `additional_trade_cost`.
                    let mut cost = random_enchant_cost(level, rng.gen_range(0..5 + level * 10));
                    if def.double_price.iter().any(|name| name == &ench.name) {
                        cost *= 2;
                    }
                    extra_cost = cost;
                }
                enchants = vec![(ench.id, level)];
            } else {
                // `EnchantWithLevelsFunction.run`: `EnchantmentHelper.enchantItem`
                // по стоимости из `levels`, затем `additional_trade_cost`.
                let enchantable = *self.survival.enchanting.enchantable.get(&def.gives.id)?;
                let (min, max) = spec.levels.unwrap_or((1, 1));
                let level_cost = rng.gen_range(min..=max.max(min));
                enchants = select_enchantments(
                    defs,
                    &spec.options,
                    &def.gives.id,
                    enchantable,
                    level_cost,
                    &mut rng,
                );
                // `filtered` с `on_fail: discard`: без чар сделки нет.
                if enchants.is_empty() {
                    return None;
                }
                if spec.include_cost {
                    extra_cost = level_cost;
                }
            }
            if def.gives.id == "minecraft:enchanted_book" || def.gives.id == "minecraft:book" {
                extra.stored = enchants;
            } else {
                extra.enchantments = enchants;
            }
            decorated = true;
        }
        // `ExplorationMapFunction`: ближайшая структура тега в радиусе
        // `search_radius` чанков с пропуском отмеченных (`skip_existing`),
        // карта с `map_id` и значком `+` нужного типа (`map_decoration_type`).
        if let Some(spec) = &def.exploration {
            let origin = [
                origin[0].floor() as i32,
                origin[1].floor() as i32,
                origin[2].floor() as i32,
            ];
            let pos = self.exploration_map_structure(
                &spec.destination,
                origin,
                spec.search_radius,
                spec.skip_existing,
            )?;
            let decoration = *self.survival.map_decorations.get(&spec.decoration)?;
            let map_id = self.create_map(pos[0], pos[2], spec.zoom, true, true);
            self.add_map_target(map_id, decoration, pos[0], pos[2], "+");
            self.claim_map_structure(pos);
            extra.map_id = Some(map_id);
            decorated = true;
        }
        // `SetRandomDyesFunction`: случайные красители, смешанные как
        // `DyedItemColor.applyDyes`.
        let mut rng = rand::thread_rng();
        if let Some(provider) = &def.dyes {
            let count = sample_int(provider, &mut rng).max(0);
            if count > 0 {
                let palette = chunkwake_protocol::components::DYE_COLORS;
                let mut dyes = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let index = rand::random::<usize>() % palette.len();
                    dyes.push(dye_color(&format!("minecraft:{}_dye", palette[index]))?);
                }
                extra.dyed_color = mix_dyes(extra.dyed_color, &dyes);
                decorated = true;
            }
        }
        // `SetPotionFunction` / `SetRandomPotionFunction`: id зелья в
        // `potion_contents`; эффекты клиент берёт из реестра.
        if let Some(name) = &def.potion {
            extra.potion = Some(chunkwake_protocol::components::potion_id(name)?);
            decorated = true;
        } else if let Some(options) = &def.random_potion {
            let name = options.get(rand::random::<usize>() % options.len())?;
            extra.potion = Some(chunkwake_protocol::components::potion_id(name)?);
            decorated = true;
        }
        // `SetStewEffectFunction`: одна случайная запись; длительность в
        // секундах, кроме мгновенных эффектов, умножается на 20.
        if !def.stew.is_empty() {
            let (name, provider) = &def.stew[rand::random::<usize>() % def.stew.len()];
            let effect = chunkwake_protocol::components::effect_id(name)?;
            let mut duration = sample_int(provider, &mut rng);
            if !is_instant_effect(name) {
                duration *= 20;
            }
            extra.suspicious = vec![chunkwake_protocol::components::PotionEffect {
                effect,
                amplifier: 0,
                duration,
                ambient: false,
                show_particles: true,
                show_icon: true,
            }];
            decorated = true;
        }
        if decorated {
            sell.extra = chunkwake_protocol::components::intern(extra);
        }
        // `TradeCost.toItemCost`: count + additionalCost, зажатый до
        // `getDefaultMaxStackSize` предмета.
        let max_stack = self
            .survival
            .items
            .get(buy_item as usize)
            .map_or(64, |info| i32::from(info.max_stack));
        let buy = (def.wants.count.max(0) + extra_cost).min(max_stack.max(1));
        if buy < 1 {
            return None;
        }
        Some(Offer {
            buy: (buy_item, buy),
            buy_b: def
                .additional
                .as_ref()
                .and_then(|item| Some((self.item_id(&item.id)?, item.count.max(1)))),
            wants: [0; 2],
            sell,
            uses: 0,
            max_uses: def.max_uses.max(1),
            xp: def.xp.max(0),
            price_mul: def.price_mul,
            demand: 0,
            special_price: 0,
            max_stack: max_stack.max(1),
            reward_exp: true,
            ignore_discounts: false,
        })
    }

    /// `PoiManager.take`: занять точку (у кроватей/работы один владелец).
    fn claim_poi(&self, pos: [i32; 3], id: i32) {
        self.dim_state()
            .poi_claims
            .lock()
            .unwrap()
            .insert(pos, vec![id]);
    }

    /// `PoiManager.take` для POI с несколькими тикетами (колокол — 32):
    /// добавить владельца, не заменяя остальных.
    fn add_poi_claim(&self, pos: [i32; 3], id: i32) {
        let mut claims = self.dim_state().poi_claims.lock().unwrap();
        let owners = claims.entry(pos).or_default();
        if !owners.contains(&id) {
            owners.push(id);
        }
    }

    /// `PoiManager.release`: освободить точку.
    pub(crate) fn release_poi(&self, pos: [i32; 3]) {
        self.dim_state().poi_claims.lock().unwrap().remove(&pos);
    }

    /// `PoiManager.release` для одного владельца (колокол с 32 тикетами).
    fn release_poi_owner(&self, pos: [i32; 3], id: i32) {
        let mut claims = self.dim_state().poi_claims.lock().unwrap();
        if let Some(ids) = claims.get_mut(&pos) {
            ids.retain(|owner| *owner != id);
            if ids.is_empty() {
                claims.remove(&pos);
            }
        }
    }

    fn poi_has_claim(&self, pos: [i32; 3], id: i32) -> bool {
        self.dim_state()
            .poi_claims
            .lock()
            .unwrap()
            .get(&pos)
            .is_some_and(|ids| ids.contains(&id))
    }

    /// `YieldJobSite`: безработный взрослый с `POTENTIAL_JOB_SITE` уступает
    /// точку ближайшему подходящему соседу (по `NEAREST_LIVING_ENTITIES`) и
    /// передаёт ему цель ходьбы/взгляда; если у соседа уже есть `JOB_SITE`
    /// на этой точке — только освобождает свою память. Жители обрабатываются
    /// по одному, поэтому следующий дающий видит уже переданную точку.
    fn yield_potential_jobsites(&self) {
        let now = self.game_time();
        let mut villagers = self.sim().villagers.lock().unwrap();
        let ids: Vec<i32> = villagers.keys().copied().collect();
        for id in ids {
            let Some(giver) = villagers.get(&id) else {
                continue;
            };
            if giver.age < 0
                || giver.trader != TraderKind::Villager
                || giver.profession != "minecraft:none"
                || giver.job_site.is_some()
            {
                continue;
            }
            let Some(site) = giver.potential_job_site else {
                continue;
            };
            let Some(kind) = self.block(site).and_then(|s| self.poi_kind(s)) else {
                continue;
            };
            let giver_pos = giver.pos;
            // `NEAREST_LIVING_ENTITIES` отсортирован по дистанции — берём
            // первого (ближайшего) подходящего.
            let mut candidates: Vec<(i32, f64)> = villagers
                .iter()
                .filter(|(oid, other)| {
                    **oid != id
                        && other.age >= 0
                        && other.trader == TraderKind::Villager
                        && sensor_near(giver_pos, other.pos)
                })
                .map(|(oid, other)| (*oid, crate::mobs::dist2(giver_pos, other.pos)))
                .collect();
            candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut chosen: Option<(i32, Option<[f64; 3]>)> = None;
            for (oid, _) in candidates {
                let Some(other) = villagers.get(&oid) else {
                    continue;
                };
                let accepts = poi::query(&self.poi_tags, &other.profession)
                    .is_some_and(|types| types.contains(kind));
                if other.potential_job_site.is_some() || !accepts {
                    continue;
                }
                // `canReachPos` вычисляется только когда у получателя нет
                // `JOB_SITE`; при совпадающем `JOB_SITE` путь не нужен.
                let target = if other.job_site.is_none() {
                    let origin = [
                        other.pos[0].floor() as i32,
                        other.pos[1].floor() as i32,
                        other.pos[2].floor() as i32,
                    ];
                    let Some(t) = self.stand_near(site, other.pos) else {
                        continue;
                    };
                    let reachable = find_path(
                        origin,
                        [
                            t[0].floor() as i32,
                            t[1].floor() as i32,
                            t[2].floor() as i32,
                        ],
                        |p| self.nav_passable(p),
                    )
                    .is_some();
                    if !reachable {
                        continue;
                    }
                    Some(t)
                } else {
                    None
                };
                if receiver_wants_jobsite(
                    accepts,
                    other.potential_job_site.is_some(),
                    other.job_site,
                    site,
                    target.is_some(),
                ) {
                    chosen = Some((oid, target));
                    break;
                }
            }
            let Some((receiver, target)) = chosen else {
                continue;
            };
            // `start`: `eraseMemory(WALK_TARGET/LOOK_TARGET/POTENTIAL_JOB_SITE)`.
            if let Some(v) = villagers.get_mut(&id) {
                v.potential_job_site = None;
                v.potential_job_since = 0;
                v.move_target = None;
                v.move_speed = 0.0;
                v.look_at = None;
            }
            self.claim_poi(site, receiver);
            if let Some(target) = target
                && let Some(v) = villagers.get_mut(&receiver)
            {
                v.potential_job_site = Some(site);
                v.potential_job_since = now;
                // `setWalkAndLookTargetMemories(other, pos, 0.5, 1)`.
                v.move_target = Some(target);
                v.move_speed = 0.5;
                v.look_at = Some(Self::poi_center(site));
                v.look_timer = 1200;
            }
        }
    }

    /// `PoiCompetitorScan`: жители с одной рабочей точкой и подходящей
    /// профессией (`heldJobSite`) из `NEAREST_LIVING_ENTITIES` сравниваются
    /// по `Xp`; при равенстве побеждает конкурент. Проигравшие теряют
    /// `JOB_SITE`, claim переходит победителю. Сканы идут по одному жителю,
    /// поэтому более поздний видит уже освобождённые точки.
    fn resolve_poi_competitions(&self) {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let ids: Vec<i32> = villagers.keys().copied().collect();
        for id in ids {
            let Some(current) = villagers.get(&id) else {
                continue;
            };
            if current.health <= 0.0 {
                continue;
            }
            let Some(site) = current.job_site else {
                continue;
            };
            // `PoiManager.getType(pos)`: без POI скан ничего не делает.
            let Some(kind) = self.block(site).and_then(|s| self.poi_kind(s)) else {
                continue;
            };
            let pos = current.pos;
            let xp = current.xp;
            // `NEAREST_LIVING_ENTITIES` отсортирован по дистанции.
            let mut competitors: Vec<(i32, f64)> = villagers
                .iter()
                .filter(|(oid, other)| {
                    **oid != id && other.health > 0.0 && sensor_near(pos, other.pos)
                })
                .map(|(oid, other)| (*oid, crate::mobs::dist2(pos, other.pos)))
                .collect();
            competitors.sort_by(|a, b| a.1.total_cmp(&b.1));
            let participants: Vec<(i32, i32)> = competitors
                .into_iter()
                .filter(|(oid, _)| {
                    villagers.get(oid).is_some_and(|other| {
                        other.health > 0.0
                            && other.job_site == Some(site)
                            && poi::query(&self.poi_tags, &other.profession)
                                .is_some_and(|types| types.contains(kind))
                    })
                })
                .map(|(oid, _)| (oid, villagers.get(&oid).map_or(0, |v| v.xp)))
                .collect();
            if participants.is_empty() {
                continue;
            }
            let winner = poi_competitor_winner(id, xp, &participants);
            for (loser, _) in &participants {
                if *loser != winner
                    && let Some(v) = villagers.get_mut(loser)
                {
                    v.job_site = None;
                }
            }
            if winner != id
                && let Some(v) = villagers.get_mut(&id)
            {
                v.job_site = None;
            }
            if villagers
                .get(&winner)
                .is_some_and(|v| v.job_site == Some(site))
                && !self.poi_has_claim(site, winner)
            {
                self.claim_poi(site, winner);
            }
        }
    }

    /// Случайная точка в направлении цели для `SetWalkTargetFromBlockMemory`
    /// (`getPosTowards(15, 7, …)`).
    fn fallback_walk_target(&self, pos: [i32; 3], target: [i32; 3]) -> Option<[f64; 3]> {
        let (xz, y) = fallback_radius(true);
        fallback_towards(pos, target, |p| self.nav_passable(p), rand::random, xz, y)
    }

    /// `MoveToTargetSink.tryComputePath`: при отсутствии пути — точка
    /// `getPosTowards(10, 7, …)` (радиус меньше, чем у POI-поведений).
    fn sink_fallback_walk_target(&self, pos: [i32; 3], target: [i32; 3]) -> Option<[f64; 3]> {
        let (xz, y) = fallback_radius(false);
        fallback_towards(pos, target, |p| self.nav_passable(p), rand::random, xz, y)
    }

    /// `SetWalkTargetFromBlockMemory`: по таймауту освобождаются рабочая
    /// точка, дом и колокол (`Villager.releasePoi(memory)`), чтобы `AcquirePoi`
    /// выбрал другую.
    fn forget_unreachable(&self, id: i32, v: &mut Villager, cell: [i32; 3]) {
        let near = |p: [i32; 3]| {
            (p[0] - cell[0]).abs() <= 3
                && (p[1] - cell[1]).abs() <= 2
                && (p[2] - cell[2]).abs() <= 3
        };
        if let Some(site) = v.job_site.filter(|p| near(*p)) {
            self.release_poi(site);
            v.job_site = None;
        }
        if let Some(home) = v.home.filter(|p| near(*p)) {
            self.release_poi(home);
            v.home = None;
        }
        if let Some(bell) = v.meeting_point.filter(|p| near(*p)) {
            // Колокол допускает 32 владельца — снимаем только свой тикет.
            self.release_poi_owner(bell, id);
            v.meeting_point = None;
        }
        v.move_target = None;
        v.move_speed = 0.0;
        v.nav_path.clear();
        v.nav_goal = None;
        // `CANT_REACH_WALK_TARGET_SINCE = gameTime` после отказа.
        v.cant_reach_since = self.game_time();
    }

    /// `VillagerMakeLove.takeVacantBed`: `PoiManager.take(HOME, canReach,
    /// blockPosition, 48)`. Перебирает свободные дома от ближайшего и берёт
    /// первый, до которого реально доходит путь (`Path.canReach`).
    fn take_vacant_bed(&self, v: &Villager) -> Option<[i32; 3]> {
        let origin = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = 48 / 16 + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let claims = self.dim_state().poi_claims.lock().unwrap();
        let mut homes: Vec<([i32; 3], i64)> = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if *kind != "minecraft:home"
                    || claims
                        .get(pos)
                        .is_some_and(|ids| ids.len() >= poi_max_tickets(kind))
                {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= 48_i64.pow(2) {
                    homes.push((*pos, dist));
                }
            }
        }
        homes.sort_by_key(|(p, d)| (*d, *p));
        drop(claims);
        drop(map);
        homes
            .into_iter()
            .map(|(p, _)| p)
            .find(|p| self.can_reach(origin, *p, 1))
    }

    /// `PathNavigation.createPath(pos, validRange)` + `Path.canReach()`:
    /// путь до любой проходимой клетки в радиусе `range` от цели.
    fn can_reach(&self, from: [i32; 3], want: [i32; 3], range: i32) -> bool {
        if from == want {
            return true;
        }
        for dy in -range..=range {
            for dx in -range..=range {
                for dz in -range..=range {
                    let cell = [want[0] + dx, want[1] + dy, want[2] + dz];
                    if !self.nav_passable(cell) {
                        continue;
                    }
                    if cell == from {
                        return true;
                    }
                    if let Some(path) = find_path(from, cell, |p| self.nav_passable(p))
                        && !path.is_empty()
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `findAllWithType(HOME, ..., Occupancy.ANY)`: все дома в радиусе,
    /// ближайшие первыми.
    fn home_candidates(&self, origin: [i32; 3], radius: i32) -> Vec<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let mut homes: Vec<([i32; 3], i64)> = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if *kind != "minecraft:home" {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) {
                    homes.push((*pos, dist));
                }
            }
        }
        homes.sort_by_key(|(_, d)| *d);
        homes.into_iter().map(|(p, _)| p).collect()
    }

    /// `findNearestPoiPositions`: до 5 ближайших свободных точек.
    fn free_poi_candidates(
        &self,
        types: &std::collections::HashSet<String>,
        origin: [i32; 3],
        radius: i32,
        exclude: impl Fn([i32; 3]) -> bool,
    ) -> Vec<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let claims = self.dim_state().poi_claims.lock().unwrap();
        let mut all: Vec<([i32; 3], i64)> = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind)
                    || claims
                        .get(pos)
                        .is_some_and(|ids| ids.len() >= poi_max_tickets(kind))
                    || exclude(*pos)
                {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) {
                    all.push((*pos, dist));
                }
            }
        }
        all.sort_by_key(|(_, d)| *d);
        all.into_iter().take(5).map(|(p, _)| p).collect()
    }

    /// `PoiManager.getInRange` с учётом лимита тикетов (`PoiType.maxTickets`).
    fn nearest_poi(
        &self,
        types: &std::collections::HashSet<String>,
        origin: [i32; 3],
        radius: i32,
    ) -> Option<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let claims = self.dim_state().poi_claims.lock().unwrap();
        let mut best: Option<([i32; 3], i64)> = None;
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind)
                    || claims
                        .get(pos)
                        .is_some_and(|ids| ids.len() >= poi_max_tickets(kind))
                {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) && best.is_none_or(|(_, d)| dist < d) {
                    best = Some((*pos, dist));
                }
            }
        }
        best.map(|(pos, _)| pos)
    }

    /// `AcquirePoi(MEETING_POINT)`: ближайший колокол в 48 блоках.
    fn meeting_point_near(&self, pos: [f64; 3]) -> Option<[i32; 3]> {
        let types = std::collections::HashSet::from(["minecraft:meeting".to_owned()]);
        let origin = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.nearest_poi(&types, origin, 48)
    }

    /// `ValidateNearbyPoi(MEETING)` для колокола.
    fn validate_meeting_poi(&self, v: &mut Villager) {
        let Some(bell) = v.meeting_point else {
            return;
        };
        let dist = crate::mobs::dist2(v.pos, Self::poi_center(bell));
        let exists = self.block(bell).and_then(|s| self.poi_kind(s)) == Some("minecraft:meeting");
        if validate_poi(dist, exists, false, false, false) != PoiValidation::Keep {
            v.meeting_point = None;
        }
    }

    /// `ValidateNearbyPoi(HOME)` (core-пакет, каждый тик): дальше 16 — не
    /// трогаем; POI исчез — стираем (без `release`); занятая кровать без
    /// спящего жителя — стираем и освобождаем.
    fn validate_villager_home(&self, v: &mut Villager, villagers_pos: &[[f64; 3]]) {
        let Some(home) = v.home else {
            return;
        };
        let dist = crate::mobs::dist2(v.pos, Self::poi_center(home));
        // `closerToCenterThan(position, 16.0)` — строго меньше.
        if dist >= 16.0 * 16.0 {
            return;
        }
        let state = self.block(home);
        let exists = state.and_then(|s| self.poi_kind(s)) == Some("minecraft:home");
        let occupied =
            state.is_some_and(|s| self.survival.placement.prop(s, "occupied") == Some("true"));
        // `bedIsOccupiedByVillager` нужен только для занятой кровати, когда
        // сам житель не спит; позиции собраны под уже взятым lock.
        let sleeper = occupied
            && v.sleeping.is_none()
            && villagers_pos
                .iter()
                .any(|pos| villager_touches_block(*pos, home));
        let action = validate_poi(dist, exists, occupied, v.sleeping.is_some(), sleeper);
        if action == PoiValidation::Keep {
            return;
        }
        if action == PoiValidation::EraseAndRelease {
            self.release_poi(home);
        }
        v.home = None;
    }

    /// `ValidateNearbyPoi(JOB_SITE)` (core-пакет, каждый тик): дальше 16 —
    /// не трогаем; POI исчез/сменил тип — стираем память. Профессию/сделки
    /// здесь не трогаем: это делает `ResetProfession` (только `Xp=0`,
    /// уровень 1), поэтому торговавший житель остаётся при профессии.
    fn validate_villager_job(&self, v: &mut Villager) {
        let Some(site) = v.job_site else {
            return;
        };
        let dist = crate::mobs::dist2(v.pos, Self::poi_center(site));
        if dist >= 16.0 * 16.0 {
            return;
        }
        let exists = self.block(site).and_then(|s| self.poi_kind(s)) == Some(v.profession.as_str());
        if validate_poi(dist, exists, false, false, false) != PoiValidation::Keep {
            v.job_site = None;
        }
    }

    /// `GoToPotentialJobSite.tick`: цель ставится каждый тик, поэтому прогулка
    /// её не перебивает. Место у блока не меняем, пока житель к нему идёт.
    fn walk_to_potential_job(&self, v: &mut Villager, site: [i32; 3]) {
        if !v.move_target.is_some_and(|t| beside_job(t, site)) {
            let Some(target) = self.stand_near(site, v.pos) else {
                return;
            };
            v.move_target = Some(target);
        }
        v.move_speed = 0.5;
        // `closeEnoughDist = 1` ваниль считает до самого блока, а здесь цель —
        // клетка рядом с ним.
        v.move_close = 0;
        v.look_at = Some(Self::poi_center(site));
        v.look_timer = 40;
    }

    /// `ResetProfession` (основной набор, каждый тик и в любой час): без
    /// `JOB_SITE` при `Xp=0` и уровне 1 профессия сбрасывается в `none`
    /// (`RefreshBrain`, очистка `offers`).
    fn reset_villager_profession(
        &self,
        id: i32,
        v: &mut Villager,
    ) -> Option<(i32, String, &'static str)> {
        if v.job_site.is_some() || !should_reset_profession(&v.profession, v.xp, v.level) {
            return None;
        }
        v.work_active = false;
        v.goal_timer = 0;
        Some((id, "minecraft:none".into(), "LOSING_JOB"))
    }

    /// `AcquirePoi(HOME, …, requiresFreeTicket = false)`: свободная кровать в
    /// 48 блоках, до 5 кандидатов, `Optional.of((byte)14)` при занятии.
    fn acquire_villager_home(&self, id: i32, v: &mut Villager) {
        let types = std::collections::HashSet::from(["minecraft:home".to_owned()]);
        let origin = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let now = self.game_time();
        v.failed_homes.retain(|_, until| *until > now);
        let mut checked = 0;
        for bed in
            self.free_poi_candidates(&types, origin, 48, |bed| v.failed_homes.contains_key(&bed))
        {
            let reachable = self.stand_near(bed, v.pos).is_some_and(|target| {
                find_path(
                    origin,
                    [
                        target[0].floor() as i32,
                        target[1].floor() as i32,
                        target[2].floor() as i32,
                    ],
                    |p| self.nav_passable(p),
                )
                .is_some()
            });
            if !reachable {
                v.failed_homes.insert(bed, now + 40);
                checked += 1;
                if checked >= 5 {
                    break;
                }
                continue;
            }
            self.claim_poi(bed, id);
            v.home = Some(bed);
            // `AcquirePoi(HOME, …, Optional.of((byte)14))`: HAPPY_VILLAGER.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
            break;
        }
    }

    /// Свободное место рядом с точкой интереса: сосед с твёрдым полом.
    fn stand_near(&self, block: [i32; 3], from: [f64; 3]) -> Option<[f64; 3]> {
        let solid = |p: [i32; 3]| self.walk_blocked(p);
        let mut best: Option<([f64; 3], f64)> = None;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let feet = [block[0] + dx, block[1], block[2] + dz];
            if solid(feet) || solid([feet[0], feet[1] + 1, feet[2]]) {
                continue;
            }
            if !solid([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            if self.dangerous_block(feet) || self.dangerous_block([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            let pos = [feet[0] as f64 + 0.5, feet[1] as f64, feet[2] as f64 + 0.5];
            let dist = crate::mobs::dist2(pos, from);
            if best.is_none_or(|(_, d)| dist < d) {
                best = Some((pos, dist));
            }
        }
        best.map(|(pos, _)| pos).or_else(|| {
            Some([
                block[0] as f64 + 0.5,
                block[1] as f64 + 1.0,
                block[2] as f64 + 0.5,
            ])
        })
    }

    /// Коллизия для ходьбы: открытые двери/калитки проходимы.
    fn walk_blocked(&self, p: [i32; 3]) -> bool {
        self.block(p).is_some_and(|s| {
            let name = self.state_name(s);
            let open = self.survival.placement.prop(s, "open") == Some("true");
            let gate = name.ends_with("_door") || name.ends_with("_fence_gate");
            !(gate && open) && self.survival.placement.solid(s)
        })
    }

    /// `EntityType.isBlockDangerous`: огонь/лава/магма/костёр и колючие
    /// блоки, на которые житель не встаёт.
    fn dangerous_block(&self, p: [i32; 3]) -> bool {
        let Some(state) = self.block(p) else {
            return false;
        };
        let name = self.state_name(state);
        if matches!(
            name,
            "minecraft:fire"
                | "minecraft:soul_fire"
                | "minecraft:lava"
                | "minecraft:magma_block"
                | "minecraft:lava_cauldron"
                | "minecraft:wither_rose"
                | "minecraft:sweet_berry_bush"
                | "minecraft:cactus"
                | "minecraft:powder_snow"
        ) {
            return true;
        }
        name.ends_with("campfire") && self.survival.placement.prop(state, "lit") == Some("true")
    }

    /// `AbstractBedBlock.findStandUpPosition`: свободное место у изголовья
    /// по направлению кровати (`bedSurroundStandUpOffsets` + `above`).
    fn find_stand_up(
        &self,
        head: [i32; 3],
        yaw: f32,
        id: i32,
        others: &[VillagerRef],
    ) -> Option<[f64; 3]> {
        let state = self.block(head)?;
        let name = self.state_name(state);
        if !name.ends_with("_bed") {
            return None;
        }
        let facing = self.survival.placement.prop(state, "facing")?;
        let (fx, fz) = match facing {
            "north" => (0, -1),
            "south" => (0, 1),
            "west" => (-1, 0),
            "east" => (1, 0),
            _ => return None,
        };
        // `Direction.getClockWise`.
        let (mut sx, mut sz) = (-fz, fx);
        let angle = match (sx, sz) {
            (0, -1) => 180.0,
            (0, 1) => 0.0,
            (-1, 0) => 90.0,
            _ => -90.0,
        };
        let delta = (yaw - angle + 180.0).rem_euclid(360.0) - 180.0;
        if delta.abs() < 45.0 {
            sx = -sx;
            sz = -sz;
        }
        let mut offsets = vec![
            (sx, sz),
            (sx - fx, sz - fz),
            (sx - 2 * fx, sz - 2 * fz),
            (-2 * fx, -2 * fz),
            (-sx - 2 * fx, -sz - 2 * fz),
            (-sx - fx, -sz - fz),
            (-sx, -sz),
            (-sx + fx, -sz + fz),
            (fx, fz),
            (sx + fx, sz + fz),
        ];
        offsets.push((0, 0));
        offsets.push((-fx, -fz));
        let solid = |p: [i32; 3]| self.walk_blocked(p);
        for (dx, dz) in offsets {
            let feet = [head[0] + dx, head[1], head[2] + dz];
            if solid(feet) || solid([feet[0], feet[1] + 1, feet[2]]) {
                continue;
            }
            if !solid([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            if self.entity_at(feet)
                || others.iter().any(|(other, _, p)| {
                    *other != id
                        && p[0].floor() as i32 == feet[0]
                        && p[1].floor() as i32 == feet[1]
                        && p[2].floor() as i32 == feet[2]
                })
            {
                continue;
            }
            // `findSafeDismountLocation(checkDangerous=true)`.
            if self.dangerous_block(feet) || self.dangerous_block([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            return Some([feet[0] as f64 + 0.5, feet[1] as f64, feet[2] as f64 + 0.5]);
        }
        None
    }

    /// Есть ли игрок или моб в блоке (жители проверяются отдельно).
    fn entity_at(&self, pos: [i32; 3]) -> bool {
        let inside = |p: [f64; 3]| {
            p[0].floor() as i32 == pos[0]
                && p[1].floor() as i32 == pos[1]
                && p[2].floor() as i32 == pos[2]
        };
        if self.live.lock().unwrap().values().any(|l| inside(l.pos)) {
            return true;
        }
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .any(|e| e.mob.alive() && inside(e.mob.pos))
    }

    /// `DoorBlock.setOpen`: обе половины двери со звуком.
    fn set_door_open(&self, pos: [i32; 3], open: bool) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state);
        if !name.ends_with("_door") || name.contains("iron") {
            return;
        }
        let want = if open { "true" } else { "false" };
        if self.survival.placement.prop(state, "open") == Some(want) {
            return;
        }
        if let Some(partner) = self.survival.placement.partner(state) {
            let other = [
                pos[0] + partner[0],
                pos[1] + partner[1],
                pos[2] + partner[2],
            ];
            if let Some(os) = self.block(other)
                && self.state_name(os) == name
                && let Some(next) = self.survival.placement.with_prop(os, "open", want)
            {
                self.set_block(other, next);
            }
        }
        if let Some(next) = self.survival.placement.with_prop(state, "open", want) {
            self.set_block(pos, next);
        }
        let sound = if open {
            "minecraft:block.wooden_door.open"
        } else {
            "minecraft:block.wooden_door.close"
        };
        self.play_sound(
            None,
            sound,
            crate::sounds::NEUTRAL,
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            1.0,
            1.0,
        );
    }

    /// `InteractWithDoor`: открыть дверь на пути и запомнить её.
    fn open_door_on_path(&self, v: &mut Villager, pos: [i32; 3]) {
        // `InteractWithDoor` cooldown для той же двери.
        if v.door_node == Some(pos) && self.game_time() < v.door_cooldown {
            return;
        }
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state);
        if !name.ends_with("_door") || name.contains("iron") {
            return;
        }
        self.set_door_open(pos, true);
        if !v.doors_to_close.contains(&pos) {
            v.doors_to_close.push(pos);
        }
    }

    /// Идёт ли другой житель через дверь (`areOtherMobsComingThroughDoor`).
    /// `closeDoorsThatIHaveOpenedOrPassedThrough`: закрыть дверь, если
    /// житель отошёл, рядом никого нет и она ещё открыта.
    fn close_villager_doors(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        paths: &[VillagerPath],
    ) {
        for door in std::mem::take(&mut v.doors_to_close) {
            let center = [door[0] as f64 + 0.5, door[1] as f64, door[2] as f64 + 0.5];
            let dist = crate::mobs::dist2(v.pos, center);
            if dist > 3.0 * 3.0 {
                continue;
            }
            // Узлы `from`/`to` текущего пути не закрываем (vanilla пропускает
            // их), даже если житель уже рядом.
            if v.path_from == Some(door) || v.path_to == Some(door) {
                v.doors_to_close.push(door);
                continue;
            }
            // Другой житель идёт через эту дверь — не закрываем.
            if other_villager_on_door(id, door, center, paths) {
                continue;
            }
            let Some(state) = self.block(door) else {
                continue;
            };
            if !self.state_name(state).ends_with("_door")
                || self.survival.placement.prop(state, "open") != Some("true")
            {
                continue;
            }
            if self.entity_at([door[0], door[1], door[2]])
                || others.iter().any(|(other, _, p)| {
                    *other != id
                        && p[0].floor() as i32 == door[0]
                        && p[1].floor() as i32 == door[1]
                        && p[2].floor() as i32 == door[2]
                })
            {
                continue;
            }
            self.set_door_open(door, false);
            v.door_node = Some(door);
            v.door_cooldown = self.game_time() + 20;
        }
    }

    /// `SleepInBed.start`: лечь в кровать, занять её и включить позу сна.
    fn start_villager_sleep(&self, id: i32, v: &mut Villager) {
        let Some(bed) = v.home else {
            return;
        };
        let Some((head, _foot)) = self.bed_pair(bed) else {
            return;
        };
        let Some(state) = self.block(head) else {
            return;
        };
        if self.survival.placement.prop(state, "occupied") == Some("true") {
            return;
        }
        self.set_bed_occupied(head, true);
        v.home = Some(head);
        v.sleeping = Some(head);
        // `SleepInBed.start`: после удачного `startSleeping` — LAST_SLEPT.
        v.last_slept = self.game_time();
        v.pose = 2;
        v.pos = [
            head[0] as f64 + 0.5,
            head[1] as f64 + 0.6875,
            head[2] as f64 + 0.5,
        ];
        v.move_target = None;
        v.move_speed = 0.0;
        v.walk_deadline = 0;
        v.walk_target_cell = None;
        // `SleepInBed.start` стирает `CANT_REACH_WALK_TARGET_SINCE`.
        v.cant_reach_target = None;
        v.cant_reach_since = 0;
        v.sent_pos = play::quantize(v.pos);
        self.hub.send(
            None,
            play::entity_meta(self.ids.set_entity_data, id, &[(6, play::Meta::Pose(2))]),
        );
        self.hub.send(
            None,
            play::teleport_entity(self.ids.teleport_entity, id, v.pos, v.yaw, 0.0, true),
        );
    }

    /// `WakeUp`/`LivingEntity.stopSleeping`: освободить кровать, поставить
    /// `LAST_WOKEN` и позу STANDING. `nextOkStartTime` здесь не меняется.
    /// Возвращает кровать, если житель действительно спал.
    fn wake_villager(&self, id: i32, v: &mut Villager, others: &[VillagerRef]) -> Option<[i32; 3]> {
        // `Villager.stopSleeping`: `LAST_WOKEN` = текущий тик.
        v.last_woken = self.game_time();
        let bed = v.sleeping.take();
        if let Some(bed) = bed {
            self.set_bed_occupied(bed, false);
            // `stopSleeping` оставляет позицию на кровати; в симуляции без
            // гравитации встаём на свободную клетку рядом.
            if let Some(pos) = self.find_stand_up(bed, v.yaw, id, others) {
                v.pos = pos;
            } else if let Some(pos) = self.stand_near(bed, v.pos) {
                v.pos = pos;
            }
        }
        v.pose = 0;
        v.sent_pos = play::quantize(v.pos);
        v.move_target = None;
        v.move_speed = 0.0;
        self.hub.send(
            None,
            play::entity_meta(self.ids.set_entity_data, id, &[(6, play::Meta::Pose(0))]),
        );
        self.hub.send(
            None,
            play::teleport_entity(self.ids.teleport_entity, id, v.pos, v.yaw, 0.0, true),
        );
        bed
    }

    /// `SleepInBed.stop`: `stopSleeping`, `nextOkStartTime = now + 40`.
    fn stop_villager_sleep(&self, id: i32, v: &mut Villager, others: &[VillagerRef]) {
        if let Some(bed) = self.wake_villager(id, v, others) {
            // Кровать исчезла: забываем `HOME`, чтобы стек ушёл в `Idle`.
            if self.block(bed).and_then(|s| self.poi_kind(s)) != Some("minecraft:home") {
                self.release_poi(bed);
                v.home = None;
            }
            // `SleepInBed.stop`: nextOkStartTime = timestamp + 40.
            v.sleep_cooldown = self.game_time() + 40;
        }
    }

    /// Один шаг `Brain`/`WalkTarget`: работа, встреча у колокола, отдых дома
    /// и прогулка в `idle`.
    #[allow(clippy::too_many_arguments)]
    fn villager_ai_step(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        profiles: &[VillagerProfile],
        cats: &[[f64; 3]],
        breedable: &[(i32, bool, String)],
        babies: &[(i32, u128, [f64; 3], Option<u128>)],
        births: &mut Vec<Birth>,
        later: &mut Vec<Later>,
        gossip: &mut Vec<(i32, i32)>,
    ) -> Option<([f64; 3], f32)> {
        // `MEETING_POINT` ищется до выбора цели, иначе стек не увидит встречу.
        if v.activity == Activity::Meet
            && v.meeting_point.is_none()
            && let Some(bell) = self.meeting_point_near(v.pos)
        {
            v.meeting_point = Some(bell);
            // `AcquirePoi(MEETING_POINT)`: `PoiManager.take` (до 32 тикетов).
            self.add_poi_claim(bell, id);
            // `AcquirePoi(MEETING_POINT, …, Optional.of((byte)14))`.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
        }
        // `WanderingTrader.registerGoals` → `AvoidEntityGoal<Zombie>` и
        // `AvoidEntityGoal<Illager>`: без торговли торговец убегает от
        // зомби/иллагеров/вексов в 8 блоках со множителем 0.5. Это идёт раньше
        // `VillagerPanicTrigger`, иначе паника съедает ход.
        if v.trader == TraderKind::Wandering
            && v.trading_player.is_none()
            && let Some(threat) = self.trader_threat(v)
        {
            let away = trader_flee_target(v.pos, threat);
            v.move_target = Some(away);
            v.move_speed = 0.5;
            return self.walk_step(v, away, 0.5);
        }
        // `VillagerPanicTrigger` (core, priority 0): `HURT_BY` или
        // `NEAREST_HOSTILE` включают `Activity.PANIC`; `start` один раз
        // стирает PATH/WALK_TARGET/LOOK_TARGET/BREED_TARGET/INTERACTION_TARGET.
        let now = self.game_time();
        if !v.panicking && panic_trigger_active(v.hurt_by, v.nearest_hostile) {
            v.panicking = true;
            v.interaction_target = None;
            v.tag_target = None;
            v.look_at = None;
            v.look_timer = 0;
            v.move_target = None;
            v.move_speed = 0.0;
            v.nav_path.clear();
            v.nav_goal = None;
            v.path_from = None;
            v.path_to = None;
        }
        if v.panicking {
            if !still_scared(v.pos, v.hurt_by, v.nearest_hostile, v.hurt_from) {
                v.hurt_by = false;
                v.hurt_entity = None;
                v.hurt_from = None;
                v.panicking = false;
            } else if let Some(from) = panic_threat(v.nearest_hostile, v.hurt_from) {
                // `SetWalkTargetAwayFrom(NEAREST_HOSTILE)` идёт раньше
                // `SetWalkTargetAwayFrom(HURT_BY_ENTITY)`; обе — priority 1.
                if panic_away_ready(crate::mobs::dist2(v.pos, from)) {
                    let target = v
                        .move_target
                        .filter(|t| away_from_target(*t, v.pos, from))
                        .or_else(|| self.away_point(v.pos, from));
                    v.move_target = target;
                    v.move_speed = if target.is_some() { 0.75 } else { 0.0 };
                    return target.and_then(|target| self.walk_step(v, target, 0.75));
                }
            }
            // Priority 3: `VillageBoundRandomStroll(0.75, 2, 2)`.
            if let Some(target) = self.village_bound_stroll_point(v.pos, 2, 2) {
                v.move_target = Some(target);
                v.move_speed = 0.75;
                return self.walk_step(v, target, 0.75);
            }
            v.move_target = None;
            v.move_speed = 0.0;
            return None;
        }
        // `SetRaidStatus`: пре-рейд/укрытие важнее расписания.
        if v.raid_phase != RaidPhase::None
            && let Some(step) = self.raid_step(id, v, later)
        {
            return Some(step);
        }
        // `ReactToBell`: звон без рейда — HIDE на 300 тиков; `SetHiddenState`
        // выходит по `counter > 300 || HEARD_BELL_TIME + 300 <= now`, счётчик
        // растёт только когда укрытие ближе 3 блоков.
        if v.raid_phase == RaidPhase::None && v.bell_hide_until != 0 {
            if !hidden_state_should_end(v.hide_counter, v.bell_hide_until, now) {
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                if v.hiding_place
                    .is_some_and(|place| block_closer_than(feet, place, HIDDEN_STATE_CLOSE_ENOUGH))
                {
                    v.hide_counter += 1;
                }
                // `getHidePackage`: `LocateHidingPlace(32, 0.625, 2)`.
                if let Some(step) = self.hide_step(v, 32, 0.625, 2.0) {
                    return Some(step);
                }
                // Укрытие ещё не найдено (`LocateHidingPlace`) — HIDE живёт.
                return None;
            }
            // `SetHiddenState`: стереть HEARD_BELL_TIME/HIDING_PLACE и
            // вернуться к расписанию (`updateActivityFromSchedule`).
            v.bell_hide_until = 0;
            v.hiding_place = None;
            v.hide_counter = 0;
        }
        // `LookAndFollowTradingPlayerSink` (приоритет 3 core-пакета).
        // `stop` (торговля закрыта) стирает WALK_TARGET/LOOK_TARGET.
        if v.trading_player.is_none() && v.trading_follow {
            v.trading_follow = false;
            v.move_target = None;
            v.move_speed = 0.0;
            v.look_at = None;
        }
        if let Some(player) = v.trading_player
            && let Some(step) = self.trading_follow_step(v, player)
        {
            return Some(step);
        }
        // `WanderingTrader.WanderToPositionGoal(0.35)`: идёт к `WanderTarget`
        // и стирает его по достижении.
        if v.trader == TraderKind::Wandering
            && v.trading_player.is_none()
            && let Some(target) = v.wander_target
        {
            let center = [
                f64::from(target[0]) + 0.5,
                f64::from(target[1]),
                f64::from(target[2]) + 0.5,
            ];
            if crate::mobs::dist2(v.pos, center) < 2.25 {
                v.wander_target = None;
            } else {
                v.move_target = Some(center);
                v.move_speed = 0.35;
                return self.walk_step(v, center, 0.35);
            }
        }
        // `GoToWantedItem` (work-пакет, приоритет 5).
        if v.activity == Activity::Work
            && v.move_target.is_none()
            && let Some(step) = self.pickup_step(v)
        {
            return Some(step);
        }

        // `MoveToTargetSink` (приоритет 1): пока есть `WALK_TARGET`, житель
        // только идёт к нему — рабочие поведения не запускаются.
        if let Some(target) = v.move_target {
            let cell = [
                target[0].floor() as i32,
                target[1].floor() as i32,
                target[2].floor() as i32,
            ];
            let feet = [
                v.pos[0].floor() as i32,
                v.pos[1].floor() as i32,
                v.pos[2].floor() as i32,
            ];
            // `MoveToTargetSink.reachedTarget`: Манхэттен до блока цели
            // не больше `WalkTarget.closeEnoughDist`.
            if walk_target_reached(block_manhattan(feet, cell), v.move_close) {
                v.cant_reach_since = 0;
                v.cant_reach_target = None;
                v.path_cooldown = 0;
                v.move_target = None;
                v.move_speed = 0.0;
                v.move_close = 1;
                v.walk_deadline = 0;
                v.walk_target_cell = None;
            } else if now < v.path_cooldown {
                // `MoveToTargetSink.remainingCooldown`: цель остаётся, но путь
                // в этом тике не строим.
            } else {
                // `Behavior.endTimestamp`: сессия `MoveToTargetSink` живёт
                // 150..250 тиков, затем `timedOut` останавливает её.
                if v.walk_target_cell.is_none() {
                    v.walk_target_cell = Some(cell);
                    v.walk_deadline = walk_window_end(now, rand::random());
                }
                if walk_target_changed(v.walk_target_cell, cell) {
                    // `canStillUse`: цель сменилась — сессия останавливается,
                    // `WALK_TARGET`/`PATH` стираются (`stop`).
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.move_close = 1;
                    v.walk_deadline = 0;
                    v.walk_target_cell = None;
                } else if now > v.walk_deadline {
                    let stuck = block_manhattan(feet, cell) > v.move_close.max(0) + 1;
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.move_close = 1;
                    v.walk_deadline = 0;
                    v.walk_target_cell = None;
                    if stuck {
                        v.path_cooldown = now + stuck_path_cooldown(rand::random());
                    }
                } else {
                    if v.cant_reach_target != Some(cell) {
                        v.cant_reach_target = Some(cell);
                        v.cant_reach_since = 0;
                    }
                    // Скорость из `WalkTarget` (у поведения своя, иначе обычная).
                    if let Some(step) =
                        self.walk_step(v, target, walk_modifier(v.move_speed, v.trader))
                    {
                        return Some(step);
                    }
                    // Путь не построен/житель застрял (`tryComputePath` false).
                    if v.cant_reach_since == 0 {
                        v.cant_reach_since = now;
                    }
                    // `SetWalkTargetFromBlockMemory`: параметры памяти (JOB_SITE
                    // 9/100/1200, HOME 1/150/1200, MEETING 2/150/200); иначе
                    // общие 9 блоков и 1000 тиков.
                    let params =
                        poi_walk_params(v.job_site, v.home, v.meeting_point, cell, v.activity);
                    let manhattan = block_manhattan(feet, cell);
                    let far = match params {
                        Some(p) => manhattan > p.max_distance,
                        None => manhattan > 9,
                    };
                    let max_time = params.map_or(1000, |p| p.max_time);
                    if cant_reach_expired(v.cant_reach_since, now, max_time) {
                        // `SetWalkTargetFromBlockMemory`: по таймауту память
                        // освобождается сразу, без случайного обхода.
                        self.forget_unreachable(id, v, cell);
                    } else if far {
                        // `SetWalkTargetFromBlockMemory` — 15×7, generic
                        // `MoveToTargetSink.tryComputePath` — 10×7.
                        let fallback = if params.is_some() {
                            self.fallback_walk_target(feet, cell)
                        } else {
                            self.sink_fallback_walk_target(feet, cell)
                        };
                        if let Some(step) = fallback {
                            v.move_target = Some(step);
                            v.cant_reach_since = 0;
                            v.cant_reach_target = None;
                        } else {
                            self.forget_unreachable(id, v, cell);
                        }
                    }
                    // `MoveToTargetSink.stop`: застряв, цель стирается и
                    // ставится `remainingCooldown = random.nextInt(40)`;
                    // простое приближение к цели кулдауна не даёт.
                    if v.move_target.is_none() || v.move_target == Some(target) {
                        let stuck = manhattan > v.move_close.max(0) + 1;
                        v.move_target = None;
                        v.move_speed = 0.0;
                        v.move_close = 1;
                        v.walk_deadline = 0;
                        v.walk_target_cell = None;
                        if stuck {
                            v.path_cooldown = now + stuck_path_cooldown(rand::random());
                        }
                    }
                }
            }
        }
        // `RunOne` work-пакета: действия выбираются по весам, а ветка
        // завершается по факту (дошёл/собрал), затем перевыбор.
        // `SetWalkTargetFromBlockMemory(JOB_SITE, 0.5, 9, 100, 1200)`:
        // приоритет 2 — пока до работы больше 9 блоков, житель только идёт
        // (close 9, максимум 100, 1200 тиков до отказа).
        if v.activity == Activity::Work
            && v.move_target.is_none()
            && let Some(site) = v.job_site
        {
            let feet = [
                v.pos[0].floor() as i32,
                v.pos[1].floor() as i32,
                v.pos[2].floor() as i32,
            ];
            let d = block_manhattan(feet, site);
            if d > 9
                && let Some(target) = self.stand_near(site, v.pos)
            {
                v.move_target = Some(target);
                v.move_speed = 0.5;
                // `SetWalkTargetFromBlockMemory(JOB_SITE, …, close 9)`.
                v.move_close = 9;
            }
        }
        if v.activity == Activity::Work {
            match v.work_goal {
                WorkGoal::Harvest | WorkGoal::UseBonemeal => {
                    if let Some(step) = self.farm_step(v) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                WorkGoal::WorkAtPoi => {
                    // `canStillUse`: `jobSite.pos.closerToCenterThan(position, 1.73)`
                    // (центр блока, строго).
                    let at_site = v
                        .job_site
                        .is_some_and(|site| closer_to_center_than(v.pos, site, 1.73));
                    // `WorkAtPoi.checkExtraStartConditions`: гейт 300 тиков +
                    // 1/2; `lastCheck = gameTime` ставится **до** проверки
                    // дистанции, поэтому далёкий житель тоже тратит попытку.
                    let ready = work_start_ready(now, v.work_cooldown, rand::random());
                    if ready {
                        v.work_cooldown = now;
                    }
                    // `Behavior.DEFAULT_DURATION`: потом `RunOne` выбирает заново.
                    if !at_site || v.work_active && work_shift_over(now, v.work_cooldown) {
                        v.work_active = false;
                        v.goal_timer = 0;
                    } else {
                        if !v.work_active {
                            if ready {
                                v.work_active = true;
                                v.last_worked_at = work_started_at(now);
                                if let Some(sound) = work_sound(&v.profession) {
                                    self.play_sound(
                                        None,
                                        &sound,
                                        crate::sounds::NEUTRAL,
                                        v.pos,
                                        1.0,
                                        villager_voice_pitch(v),
                                    );
                                }
                                self.use_workstation(v);
                                v.restock_due = true;
                            } else {
                                // Старт не состоялся — RunOne перевыбирает.
                                v.goal_timer = 0;
                            }
                        }
                        // `WorkAtPoi.start`: LOOK_TARGET на рабочий блок.
                        if let Some(site) = v.job_site {
                            let target = [
                                site[0] as f64 + 0.5,
                                site[1] as f64 + 0.5,
                                site[2] as f64 + 0.5,
                            ];
                            return Some((v.pos, look_yaw(v.pos, target)));
                        }
                        return Some((v.pos, v.yaw));
                    }
                }
                WorkGoal::StrollAroundPoi => {
                    // `StrollAroundPoi(JOB_SITE, 0.4, 4)`: пауза 180.
                    // `OneShot`-триггер не удерживает ветку: если прогулка
                    // не началась (пауза/рядом нет места), `RunOne` вправе
                    // выбрать другую цель, иначе житель застревает в ней.
                    let site = v.job_site.unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let center = Self::poi_center(site);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if dist < 16.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 16.0, v.stroll_cooldown, now)
                    {
                        // `WalkTarget(pos, 0.4, close 1)`.
                        if let Some(target) = self.land_random_point(v.pos, 8, 6) {
                            v.move_target = Some(target);
                            v.move_speed = 0.4;
                        }
                        v.stroll_cooldown = now + 180;
                    }
                    v.goal_timer = 0;
                }
                WorkGoal::StrollToPoiList => {
                    // `StrollToPoiList(SECONDARY_JOB_SITE, ...)`: у
                    // не-фермеров память пуста → поведение fails. Пустой
                    // список грядок тоже не должен запирать `RunOne`.
                    let site = v.job_site.unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let center = Self::poi_center(site);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if v.profession == "minecraft:farmer"
                        && dist < 36.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 36.0, v.stroll_cooldown, now)
                    {
                        let candidate = self.secondary_job_sites(v.pos);
                        if let Some(f) = (!candidate.is_empty())
                            .then(|| candidate[rand::random::<usize>() % candidate.len()])
                        {
                            // `StrollToPoiList(..., speed, 1, 6, ...)`.
                            if let Some(target) = self.stand_near(f, v.pos) {
                                v.move_target = Some(target);
                                v.move_speed = 0.5;
                            }
                            v.stroll_cooldown = now + 100;
                        }
                    }
                    v.goal_timer = 0;
                }
                WorkGoal::StrollToPoi => {
                    // `StrollToPoi(JOB_SITE, 0.4, 1, 10)`: пауза 80.
                    let site = v.job_site.unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let center = Self::poi_center(site);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if dist < 100.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 100.0, v.stroll_cooldown, now)
                    {
                        // `StrollToPoi(JOB_SITE, 0.4, 1, 10)`.
                        if let Some(target) = self.stand_near(site, v.pos) {
                            v.move_target = Some(target);
                            v.move_speed = 0.4;
                        }
                        v.stroll_cooldown = now + 80;
                    }
                    v.goal_timer = 0;
                }
            }
        }
        // `TriggerGate` встречи: прогулка у колокола или социализация.
        if v.activity == Activity::Meet {
            // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.5, 6, 100, 200)`
            // (приоритет 2): к колоколу, только если дальше 6 блоков;
            // дальше 100 — случайная точка в его сторону.
            if v.move_target.is_none()
                && let Some(bell) = v.meeting_point
            {
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                match meet_approach(block_manhattan(feet, bell)) {
                    2 => {
                        if let Some(target) = self.fallback_walk_target(feet, bell) {
                            v.move_target = Some(target);
                            v.move_speed = 0.5;
                            // `SetWalkTargetFromBlockMemory(MEETING_POINT, …, close 6)`.
                            v.move_close = 6;
                        }
                    }
                    1 => {
                        if let Some(target) = self.stand_near(bell, v.pos) {
                            v.move_target = Some(target);
                            v.move_speed = 0.5;
                            v.move_close = 6;
                        }
                    }
                    _ => {}
                }
            }
            match v.meet_goal {
                MeetGoal::Socialize => {
                    if let Some(step) = self.socialize_step(id, v, others, profiles, gossip) {
                        v.branch_timer = 200;
                        return Some(step);
                    }
                    v.branch_timer -= 1;
                    if v.branch_timer <= 0 {
                        v.goal_timer = 0;
                    }
                }
                MeetGoal::Stroll => {
                    // `StrollAroundPoi(MEETING_POINT, 0.4, 40)`: пауза 180.
                    let Some(bell) = v.meeting_point else {
                        v.goal_timer = 0;
                        return None;
                    };
                    let center = Self::poi_center(bell);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if dist < 1600.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 1600.0, v.stroll_cooldown, now)
                    {
                        // `WalkTarget(pos, 0.4, close 1)`.
                        if let Some(target) = self.land_random_point(v.pos, 8, 6) {
                            v.move_target = Some(target);
                            v.move_speed = 0.4;
                        }
                        v.stroll_cooldown = now + 180;
                    }
                    v.goal_timer = 0;
                }
            }
        }
        // `RunOne` rest-пакета без дома.
        if v.activity == Activity::Rest && v.home.is_none() {
            let now = self.game_time();
            match v.rest_goal {
                RestGoal::ClosestHome => {
                    if v.move_target.is_none() && home_scan_ready(v.last_home_scan, now) {
                        let origin = [
                            v.pos[0].floor() as i32,
                            v.pos[1].floor() as i32,
                            v.pos[2].floor() as i32,
                        ];
                        let homes = self.home_candidates(origin, 48);
                        // `findClosest(HOME, ..., 48, ANY)`: скан только если
                        // ближайший дом дальше 2 блоков (`BlockPos.distSqr > 4`).
                        let closest = homes.first().copied();
                        if closest
                            .is_some_and(|home| home_distance_ok(block_dist_sqr(home, origin)))
                        {
                            // `lastScan = gameTime + random.nextInt(20)`.
                            v.last_home_scan = next_home_scan(now, rand::random());
                            let expiry = v.last_home_scan + 40;
                            let from = origin;
                            let mut inspected = 0;
                            let mut reached = false;
                            // `findAllWithType(HOME, extraPredicate, ..., ANY)`:
                            // до 4 новых домов, каждый кэшируется до `lastScan+40`
                            // ещё до проверки пути.
                            for &home in &homes {
                                if !home_cache_accepts(
                                    v.failed_homes.contains_key(&home),
                                    inspected,
                                ) {
                                    continue;
                                }
                                inspected += 1;
                                v.failed_homes.insert(home, expiry);
                                let target = self.stand_near(home, v.pos);
                                let reachable = target.is_some_and(|t| {
                                    find_path(
                                        from,
                                        [
                                            t[0].floor() as i32,
                                            t[1].floor() as i32,
                                            t[2].floor() as i32,
                                        ],
                                        |p| self.nav_passable(p),
                                    )
                                    .is_some()
                                });
                                if reachable {
                                    v.move_target = target;
                                    reached = true;
                                    break;
                                }
                            }
                            if !reached {
                                // Неудачный скан чистит записи со сроком ниже
                                // нового `lastScan`.
                                v.failed_homes.retain(|_, until| *until >= v.last_home_scan);
                            }
                        }
                    }
                    // `SetClosestHomeAsWalkTarget.create(speed)`.
                    if let Some(target) = v.move_target
                        && let Some(step) = self.walk_step(v, target, 0.5)
                    {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                RestGoal::Brownian => {
                    // `InsideBrownianWalk.create(speed)`.
                    if v.move_target.is_none() {
                        v.move_target = self.inside_brownian_point(v.pos);
                    }
                    if let Some(target) = v.move_target
                        && let Some(step) = self.walk_step(v, target, 0.5)
                    {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                RestGoal::ClosestVillage => {
                    // `GoToClosestVillage.create(speed, 4)`.
                    if v.move_target.is_none() {
                        v.move_target = self.closest_village_point(v.pos);
                    }
                    if let Some(target) = v.move_target
                        && let Some(step) = self.walk_step(v, target, 0.5)
                    {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                RestGoal::DoNothing => {
                    v.branch_timer -= 1;
                    if v.branch_timer <= 0 {
                        v.goal_timer = 0;
                    }
                    return Some((v.pos, v.yaw));
                }
            }
            let _ = now;
        }
        // Навигация продолжается, пока поведение-«однократка» уже
        // завершилось (`MoveToTargetSink`).
        if let Some(target) = v.move_target
            && let Some(step) = self.walk_step(v, target, walk_modifier(0.0, v.trader))
        {
            return Some(step);
        }
        let other_babies = babies.iter().filter(|(bid, ..)| *bid != id).count();
        // `getPlayPackage`: салки (5) при других малышах, иначе RunOne.
        if v.age < 0 && v.activity == Activity::Play {
            if other_babies > 0 {
                if let Some(step) = self.play_tag_step(id, v, babies) {
                    return Some(step);
                }
            } else {
                let branch = weighted_pick(&play_weights(), rand::random::<u32>());
                // `getPlayPackage` RunOne: каждая ветка — OneShot/Behavior,
                // после неудачи/завершения RunOne перевыбирает поведение.
                match branch {
                    Some(IdleGoal::Cat) => {
                        if let Some(step) = self.cat_step(v, cats) {
                            return Some(step);
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::JumpBed) => {
                        if let Some(step) = self.jump_on_bed_step(id, v) {
                            return Some(step);
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::Stroll) => {
                        if v.move_target.is_none()
                            && let Some(target) = self.village_bound_stroll_point(v.pos, 10, 7)
                        {
                            v.move_target = Some(target);
                            v.move_speed = 0.5;
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::Look) => {
                        if let Some(target) = v.look_at
                            && v.move_target.is_none()
                        {
                            v.move_target = stop_point(v.pos, target, 2.0);
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::DoNothing) => {
                        v.branch_timer -= 1;
                        if v.branch_timer <= 0 {
                            v.goal_timer = 0;
                        }
                        return Some((v.pos, v.yaw));
                    }
                    _ => v.goal_timer = 0,
                }
            }
        }
        // `VillagerMakeLove` — свой `GateBehavior` рядом с `RunOne`: пока есть
        // `BREED_TARGET`, он тикает при любой ветке. Иначе пауза или беседа
        // съедала единственный тик, в который рождается ребёнок.
        if v.activity == Activity::Idle
            && v.breed_target.is_some()
            && let Some(step) = self.breed_step(id, v, others, breedable, births, later)
        {
            return Some(step);
        }
        // Нас держит рядом чужой `VillagerMakeLove`: ни прогулка, ни беседа не
        // уводят, пока ухаживающий ближе 5 (в квадрате).
        if v.activity == Activity::Idle
            && let Some((suitor, at)) = v.courted
        {
            if self.game_time() - at <= 1 {
                let yaw = look_yaw(v.pos, suitor);
                v.yaw = yaw;
                return match stop_point(v.pos, suitor, COURT_STOP) {
                    Some(step) => self.walk_step(v, step, 0.5),
                    None => Some((v.pos, yaw)),
                };
            }
            v.courted = None;
        }
        // `getIdlePackage` RunOne: кошка/прыжки/размножение по весам.
        if v.activity == Activity::Idle {
            match v.idle_goal {
                IdleGoal::Cat => {
                    if let Some(step) = self.cat_step(v, cats) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::JumpBed if v.age < 0 => {
                    if let Some(step) = self.jump_on_bed_step(id, v) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::Breed if self.can_breed(v) => {
                    if let Some(step) = self.breed_step(id, v, others, breedable, births, later) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::Stroll => {
                    if v.move_target.is_none()
                        && let Some(target) = self.village_bound_stroll_point(v.pos, 10, 7)
                    {
                        v.move_target = Some(target);
                        v.move_speed = 0.5;
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::InteractVillager => {
                    // `TradeWithVillager` (idle-пакет): пока есть цель —
                    // сближение/слухи/еда/взгляд.
                    if let Some(step) = self.trade_with_target(id, v, others, profiles, gossip) {
                        return Some(step);
                    }
                    // Цели нет (или пропала) — `InteractWith(VILLAGER, 8, ..., 2)`.
                    if v.interaction_target.is_none()
                        && let Some((_, uuid, pos)) = others
                            .iter()
                            .filter(|(other, _, pos)| {
                                *other != id
                                    && interact_with_villager_ok(
                                        crate::mobs::dist2(v.pos, *pos),
                                        self.has_line_of_sight(v.pos, *pos),
                                    )
                            })
                            .min_by(|a, b| {
                                crate::mobs::dist2(v.pos, a.2)
                                    .total_cmp(&crate::mobs::dist2(v.pos, b.2))
                            })
                    {
                        v.interaction_target = Some(*uuid);
                        if let Some(step) = stop_point(v.pos, *pos, 2.0) {
                            v.move_target = Some(step);
                        }
                    } else {
                        v.goal_timer = 0;
                    }
                }
                IdleGoal::Look => {
                    // `SetWalkTargetFromLookTarget(speed, 2)`.
                    if let Some(target) = v.look_at
                        && v.move_target.is_none()
                    {
                        v.move_target = stop_point(v.pos, target, 2.0);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::DoNothing => {
                    v.branch_timer -= 1;
                    if v.branch_timer <= 0 {
                        v.goal_timer = 0;
                    }
                    return Some((v.pos, v.yaw));
                }
                _ => v.goal_timer = 0,
            }
        }
        if v.activity == Activity::Idle
            && (v.breed_target.is_some() || self.can_breed(v))
            && let Some(step) = self.breed_step(id, v, others, breedable, births, later)
        {
            return Some(step);
        }

        let goal = *goals_for(
            v.activity,
            v.home.is_some(),
            v.job_site.is_some(),
            v.meeting_point.is_some(),
        )
        .first()?;
        let target = match goal {
            Goal::Work => v.job_site.and_then(|p| self.stand_near(p, v.pos)),
            Goal::Rest => {
                let home = v.home?;
                // `SleepInBed.checkExtraStartConditions`: кровать ближе 2 от
                // центра, не занята, не раньше 100 тиков после пробуждения.
                let now = self.game_time();
                if closer_to_center_than(v.pos, home, 2.0)
                    && sleep_start_ready(now, v.sleep_cooldown)
                    && sleep_allowed(v.last_woken, now)
                {
                    self.start_villager_sleep(id, v);
                    return None;
                }
                // `SetWalkTargetFromBlockMemory(HOME, speed, 1, 150, 1200)`:
                // ближе 1 блока цель не ставится, дальше 150 — фолбэк.
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                match home_approach(block_manhattan(feet, home)) {
                    2 => self.fallback_walk_target(feet, home),
                    1 => self.stand_near(home, v.pos),
                    _ => None,
                }
            }
            Goal::Meet => {
                if let Some(step) = self.socialize_step(id, v, others, profiles, gossip) {
                    return Some(step);
                }
                // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.4, 6, 100, 200)`:
                // ближе 6 блоков цель не ставится, `closeEnoughDist` — 6.
                if v.move_target.is_none()
                    && let Some(bell) = v.meeting_point
                {
                    let center = [bell[0] as f64 + 0.5, v.pos[1], bell[2] as f64 + 0.5];
                    v.move_target = stop_point(v.pos, center, 6.0);
                }
                v.move_target
            }
            Goal::Idle => {
                if v.move_target.is_none() || v.wander_timer <= 0 {
                    let base = v.job_site.or(v.home).unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let dx = f64::from(rand::random::<u32>() % 13) - 6.0;
                    let dz = f64::from(rand::random::<u32>() % 13) - 6.0;
                    v.move_target = Some([
                        base[0] as f64 + 0.5 + dx,
                        v.pos[1],
                        base[2] as f64 + 0.5 + dz,
                    ]);
                    v.wander_timer = 100 + (rand::random::<u32>() % 100) as i32;
                }
                v.wander_timer -= 1;
                v.move_target
            }
        }?;
        self.walk_step(v, target, walk_modifier(0.0, v.trader))
    }

    /// `Sensing.hasLineOfSight`: трассировка взгляда по клеткам.
    fn has_line_of_sight(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let a = [from[0], from[1] + 1.62, from[2]];
        let b = [to[0], to[1] + 1.62, to[2]];
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let steps = (len / 0.2).ceil().max(1.0) as usize;
        for i in 1..steps {
            let t = i as f64 / steps as f64;
            let cell = [
                (a[0] + d[0] * t).floor() as i32,
                (a[1] + d[1] * t).floor() as i32,
                (a[2] + d[2] * t).floor() as i32,
            ];
            if self.walk_blocked(cell) {
                return false;
            }
        }
        true
    }

    /// `Villager.countFoodPointsInInventory`.
    fn food_points(&self, v: &Villager) -> i32 {
        v.inventory
            .iter()
            .flatten()
            .map(|s| {
                self.survival
                    .items
                    .get(s.item as usize)
                    .and_then(|i| i.food)
                    .map_or(0, |f| f.nutrition * s.count)
            })
            .sum()
    }

    /// `Villager.eatAndDigestFood`: есть из инвентаря, пока `foodLevel < 12`,
    /// затем `digestFood(12)` — `foodLevel -= 12`.
    fn eat_and_digest_food(&self, v: &mut Villager) {
        while v.food_level < 12 {
            let Some(ix) = v.inventory.iter().position(|s| {
                s.is_some_and(|st| {
                    self.survival
                        .items
                        .get(st.item as usize)
                        .is_some_and(|i| i.food.is_some())
                })
            }) else {
                break;
            };
            let stack = v.inventory[ix].as_mut().unwrap();
            let nutrition = self
                .survival
                .items
                .get(stack.item as usize)
                .and_then(|i| i.food)
                .map_or(0, |f| f.nutrition);
            v.food_level += nutrition;
            stack.count -= 1;
            if stack.count <= 0 {
                v.inventory[ix] = None;
            }
        }
        v.food_level = digest_food(v.food_level);
    }

    fn has_excess_food(&self, v: &Villager) -> bool {
        self.food_points(v) >= 24
    }

    fn wants_more_food(&self, v: &Villager) -> bool {
        self.food_points(v) < 12
    }

    /// `VillagerProfession.requestedItems` (в 26.3 только фермер).
    fn requested_items(profession: &str) -> &'static [&'static str] {
        if profession == "minecraft:farmer" {
            &[
                "minecraft:wheat",
                "minecraft:wheat_seeds",
                "minecraft:beetroot_seeds",
                "minecraft:bone_meal",
            ]
        } else {
            &[]
        }
    }

    /// `TradeWithVillager.figureOutWhatIAmWillingToTrade`: `requestedItems`
    /// собеседника **минус** собственные (self отдаёт то, что нужно другому,
    /// но не ему самому).
    fn willing_to_trade(self_prof: &str, other_prof: &str) -> Vec<&'static str> {
        let mine = Self::requested_items(self_prof);
        Self::requested_items(other_prof)
            .iter()
            .copied()
            .filter(|name| !mine.contains(name))
            .collect()
    }

    /// `TradeWithVillager.throwHalfStack`: половина стака (или всё сверх 24).
    fn throw_half_stack(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        predicate: impl Fn(i32) -> bool,
    ) -> Option<Stack> {
        for slot in &mut v.inventory {
            let Some(stack) = slot else { continue };
            if !predicate(stack.item) {
                continue;
            }
            let max = self.max_stack(stack.item).max(1);
            let count = if stack.count > max / 2 {
                stack.count / 2
            } else if stack.count > 24 {
                stack.count - 24
            } else {
                continue;
            };
            if count <= 0 {
                continue;
            }
            stack.count -= count;
            let out = Stack::new(stack.item, count);
            if stack.count <= 0 {
                *slot = None;
            }
            // `BehaviorUtils.throwItem(villager, stack, target.position())`.
            self.drop_item(
                thrown_item_origin(v.pos),
                throw_item_velocity(v.pos, target),
                out,
                items::BLOCK_DELAY,
            );
            return Some(out);
        }
        None
    }

    /// `TradeWithVillager.tick`: еда и requestedItems.
    fn trader_threat(&self, v: &Villager) -> Option<[f64; 3]> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.values()
            .filter(|e| e.mob.alive() && trader_avoids(e.mob.species))
            .filter(|e| crate::mobs::dist2(e.mob.pos, v.pos) <= 64.0)
            .min_by(|a, b| {
                crate::mobs::dist2(a.mob.pos, v.pos)
                    .total_cmp(&crate::mobs::dist2(b.mob.pos, v.pos))
            })
            .map(|e| e.mob.pos)
    }

    /// `WanderingTrader` использует обычные goals, а не `Villager`-мозг:
    /// торговля/убегание/`WanderTarget` тикают отдельно.
    fn trader_ai_step(&self, v: &mut Villager) -> Option<([f64; 3], f32)> {
        if let Some(player) = v.trading_player
            && let Some(step) = self.trading_follow_step(v, player)
        {
            return Some(step);
        }
        if v.trading_player.is_none()
            && let Some(threat) = self.trader_threat(v)
        {
            let away = trader_flee_target(v.pos, threat);
            v.move_target = Some(away);
            v.move_speed = 0.5;
            return self.walk_step(v, away, 0.5);
        }
        if v.trading_player.is_none()
            && let Some(target) = v.wander_target
        {
            let center = [
                f64::from(target[0]) + 0.5,
                f64::from(target[1]),
                f64::from(target[2]) + 0.5,
            ];
            if crate::mobs::dist2(v.pos, center) < 2.25 {
                v.wander_target = None;
            } else {
                v.move_target = Some(center);
                v.move_speed = 0.35;
                return self.walk_step(v, center, 0.35);
            }
        }
        None
    }

    fn trade_step(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        target_profession: &str,
        target_wants_food: bool,
    ) {
        let is_farmer = v.profession == "minecraft:farmer";
        if self.has_excess_food(v) && (is_farmer || target_wants_food) {
            self.throw_half_stack(v, target, |item| {
                self.survival
                    .items
                    .get(item as usize)
                    .is_some_and(|i| i.food.is_some())
            });
        }
        if is_farmer {
            let wheat = self.item_id("minecraft:wheat");
            if let Some(wheat) = wheat {
                let total: i32 = v
                    .inventory
                    .iter()
                    .flatten()
                    .filter(|s| s.item == wheat)
                    .map(|s| s.count)
                    .sum();
                if total > 32 {
                    self.throw_half_stack(v, target, |item| item == wheat);
                }
            }
        }
        // `figureOutWhatIAmWillingToTrade`: requestedItems собеседника минус свои.
        let wanted = Self::willing_to_trade(&v.profession, target_profession);
        if !wanted.is_empty() {
            self.throw_half_stack(v, target, |item| {
                wanted.iter().any(|name| self.item_id(name) == Some(item))
            });
        }
    }

    /// `ShowTradesToPlayer(400, 1600)`: показывает свой предмет сделки,
    /// которую можно совершить за предмет в руке игрока. `lookTime` — 40
    /// на старте, 900 пока предмет показан; смена предмета раз в 40 тиков.
    fn show_trades_step(
        &self,
        id: i32,
        v: &mut Villager,
        players: &[(Uuid, [f64; 3], Option<Stack>)],
    ) {
        // `checkExtraStartConditions`: INTERACTION_TARGET = игрок,
        // не малыш, `distanceToSqr <= 17.0`.
        let target = v
            .player_target
            .and_then(|uuid| players.iter().find(|(u, _, _)| *u == uuid).copied());
        let now = self.game_time();
        let Some((uuid, pos, held)) = target else {
            self.stop_showing(id, v);
            return;
        };
        // `Behavior.tickOrStop`: `timedOut` проверяется раньше `canStillUse`.
        if v.show_player == Some(uuid) && now > v.show_end {
            self.stop_showing(id, v);
            return;
        }
        if v.age < 0 || crate::mobs::dist2(v.pos, pos) > 17.0 {
            self.stop_showing(id, v);
            return;
        }
        if v.show_player != Some(uuid) {
            // `start`
            v.show_player = Some(uuid);
            v.show_end = show_trades_end(now, rand::random());
            v.show_items.clear();
            v.show_index = 0;
            v.show_cycle = 0;
            v.show_timer = 40;
            v.show_sent = None;
            v.show_held = None;
        }
        // `tick.findItemsToDisplay`: пересборка при смене предмета в руке.
        let changed = v.show_held.map(|h| h.item) != held.map(|h| h.item);
        if changed {
            v.show_held = held;
            v.show_items.clear();
            if let Some(held) = held {
                v.show_items = v
                    .offers
                    .iter()
                    .filter(|o| !o.out_of_stock())
                    .filter(|o| {
                        o.buy.0 == held.item || o.buy_b.is_some_and(|(item, _)| item == held.item)
                    })
                    .map(|o| o.sell)
                    .collect();
                if !v.show_items.is_empty() {
                    // `displayFirstItem`: показываем и держим 900 тиков.
                    v.show_timer = 900;
                    v.show_index = 0;
                    v.show_cycle = 0;
                    let item = v.show_items[0];
                    v.show_sent = Some(item.item);
                    self.hub.send(
                        None,
                        play::set_equipment(self.ids.set_equipment, id, &[(0, Some(item))]),
                    );
                }
            }
        }
        if v.show_items.is_empty() {
            // `clearHeldItem`; `lookTime = min(lookTime, 40)`.
            if v.show_sent.take().is_some() {
                self.hub.send(
                    None,
                    play::set_equipment(self.ids.set_equipment, id, &[(0, None)]),
                );
            }
            v.show_timer = v.show_timer.min(40);
        } else if v.show_items.len() >= 2 {
            // `displayCyclingItems`: каждые 40 тиков следующий предмет.
            v.show_cycle += 1;
            if v.show_cycle >= 40 {
                v.show_cycle = 0;
                v.show_index = (v.show_index + 1) % v.show_items.len();
                let item = v.show_items[v.show_index];
                if v.show_sent != Some(item.item) {
                    v.show_sent = Some(item.item);
                    self.hub.send(
                        None,
                        play::set_equipment(self.ids.set_equipment, id, &[(0, Some(item))]),
                    );
                }
            }
        }
        v.show_timer -= 1;
        if v.show_timer <= 0 {
            self.stop_showing(id, v);
        }
    }

    /// `ShowTradesToPlayer.stop`: снять предмет, стереть память.
    fn stop_showing(&self, id: i32, v: &mut Villager) {
        if v.show_player.is_some() || v.show_sent.is_some() {
            self.hub.send(
                None,
                play::set_equipment(self.ids.set_equipment, id, &[(0, None)]),
            );
        }
        v.show_player = None;
        // `ShowTradesToPlayer.stop`: `brain.eraseMemory(INTERACTION_TARGET)`.
        v.player_target = None;
        v.show_end = 0;
        v.show_items.clear();
        v.show_sent = None;
        v.show_held = None;
        v.show_index = 0;
        v.show_cycle = 0;
        v.show_timer = 0;
    }

    /// `Villager.gossip`: передать до 10 слухов с `decayPerTransfer`,
    /// обновить `lastGossipTime` у обоих.
    fn gossip_villagers(&self, id: i32, target_id: i32, now: i64) {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let [Some(a), Some(b)] = villagers.get_disjoint_mut([&id, &target_id]) else {
            return;
        };
        if now < a.last_gossip_time + 1200 || now < b.last_gossip_time + 1200 {
            return;
        }
        a.last_gossip_time = now;
        b.last_gossip_time = now;
        let entries: Vec<(u128, GossipType, i32)> = b
            .gossips
            .iter()
            .flat_map(|(&uuid, values)| {
                GossipType::ALL.into_iter().filter_map(move |kind| {
                    let value = values[kind.id()];
                    (value != 0).then_some((uuid, kind, value))
                })
            })
            .collect();
        let total: i32 = entries
            .iter()
            .map(|(_, kind, value)| (value * kind.weight()).abs())
            .sum();
        if total <= 0 {
            return;
        }
        let mut chosen = std::collections::HashSet::new();
        for _ in 0..10 {
            let mut roll = rand::random::<i32>() % total;
            for &(uuid, kind, value) in &entries {
                roll -= (value * kind.weight()).abs();
                if roll < 0 {
                    chosen.insert((uuid, kind.id()));
                    break;
                }
            }
        }
        for (uuid, idx) in chosen {
            let Some(kind) = GossipType::ALL.into_iter().find(|k| k.id() == idx) else {
                continue;
            };
            let Some((_, _, value)) = entries.iter().find(|(u, k, _)| *u == uuid && k.id() == idx)
            else {
                continue;
            };
            let decayed = value - kind.decay_per_transfer();
            if decayed >= 2 {
                let entry = a.gossips.entry(uuid).or_insert([0; 5]);
                entry[idx] = entry[idx].max(decayed).min(kind.max());
            }
        }
    }

    /// `Villager.canBreed`: еда + инвентарь >= 12, не спит, `age == 0`.
    fn can_breed(&self, v: &Villager) -> bool {
        v.food_level + self.food_points(v) >= 12 && v.sleeping.is_none() && v.age == 0
    }

    /// `Raids.getNearbyRaid` (96 блоков) и фаза `SetRaidStatus`.
    fn raid_phase_at(&self, pos: [f64; 3]) -> RaidPhase {
        let dim = self.active_dim();
        let alive: std::collections::HashSet<u128> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.alive())
            .map(|e| e.mob.uuid)
            .collect();
        let raids = self.raids.lock().unwrap();
        let Some(raid) = raids
            .iter()
            .filter(|r| r.dim == dim && crate::mobs::dist2(r.center, pos) < 96.0 * 96.0)
            .min_by(|a, b| {
                crate::mobs::dist2(a.center, pos).total_cmp(&crate::mobs::dist2(b.center, pos))
            })
        else {
            return RaidPhase::None;
        };
        let alive_count = raid.raiders.iter().filter(|u| alive.contains(u)).count() as i32;
        raid_phase(raid.groups, alive_count, raid.cooldown, raid.celebration)
    }

    /// `Heightmap.Types.MOTION_BLOCKING`: блок с коллизией, жидкость или
    /// waterlogged-блок (`blocksMotion() || !fluid.isEmpty()`).
    fn motion_blocking(&self, p: [i32; 3]) -> bool {
        self.block(p).is_some_and(|s| {
            motion_blocking_state(
                chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID),
                self.state_name(s),
                self.survival.placement.prop(s, "waterlogged") == Some("true"),
            )
        })
    }

    /// `Heightmap.MOTION_BLOCKING`: Y первого воздуха над самым высоким
    /// блоком, мешающим движению (или держащим жидкость).
    fn heightmap_top(&self, x: i32, z: i32) -> i32 {
        for y in (self.min_y()..(self.min_y() + self.template().height() as i32)).rev() {
            if self.motion_blocking([x, y, z]) {
                return y + 1;
            }
        }
        self.min_y()
    }

    /// `BlockAndLightGetter.canSeeSky`: небесный свет 15 в клетке.
    pub(super) fn can_see_sky(&self, pos: [f64; 3]) -> bool {
        let cell = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.with_world(|w| w.sky_light_at(cell)) == Some(15)
    }

    /// `MoveToSkySeeingSpot.hasNoBlocksAbove`.
    fn has_no_blocks_above(&self, pos: [f64; 3]) -> bool {
        sky_spot_ok(
            self.can_see_sky(pos),
            self.heightmap_top(pos[0].floor() as i32, pos[2].floor() as i32),
            pos[1],
        )
    }

    /// `MoveToSkySeeingSpot.getOutdoorPosition`: 10 точек ±10/±3, где
    /// небо видно и рельеф не выше ног.
    fn sky_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        for _ in 0..10 {
            let dx = i32::try_from(rand::random::<u32>() % 20).ok()? - 10;
            let dy = i32::try_from(rand::random::<u32>() % 6).ok()? - 3;
            let dz = i32::try_from(rand::random::<u32>() % 20).ok()? - 10;
            let cell = [base[0] + dx, base[1] + dy, base[2] + dz];
            let target = [cell[0] as f64 + 0.5, cell[1] as f64, cell[2] as f64 + 0.5];
            if sky_spot_ok(
                self.can_see_sky(target),
                self.heightmap_top(cell[0], cell[2]),
                pos[1],
            ) {
                return Some(target);
            }
        }
        None
    }

    /// `CelebrateVillagersSurvivedRaid`: 1% звук, 0.5% фейерверк за тик.
    fn celebrate(&self, v: &mut Villager) {
        if rand::random::<u32>().is_multiple_of(100) {
            self.play_sound(
                None,
                "minecraft:entity.villager.celebrate",
                crate::sounds::NEUTRAL,
                [v.pos[0], v.pos[1] + 1.0, v.pos[2]],
                1.0,
                villager_voice_pitch(v),
            );
        }
        if rand::random::<u32>().is_multiple_of(200) && self.has_no_blocks_above(v.pos) {
            self.spawn_celebration_firework(v.pos);
        }
    }

    /// `FireworkRocketEntity` без всадника: взлетает и взрывается по таймеру.
    fn spawn_celebration_firework(&self, pos: [f64; 3]) {
        let eye = [pos[0], pos[1] + 1.62, pos[2]];
        let flight = rand::random::<u32>() % 3;
        let mut rocket = crate::arrows::Arrow::flight(eye, [0.0; 3], false);
        rocket.firework = true;
        rocket.explosions = 1;
        rocket.lifetime =
            crate::arrows::rocket_lifetime(flight as i32, rand::random(), rand::random());
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().arrows.lock().unwrap().insert(id, rocket);
        self.mark_work();
        if let Some(packets) = self.arrow_spawn(id) {
            let range = self.tracking_range(self.survival.firework_entity_type);
            self.hub.spawn_tracked(
                Tracked {
                    id,
                    pos: eye,
                    range,
                },
                packets,
            );
        }
    }

    /// `RingBell`: удар в колокол без игрока.
    fn ring_villager_bell(&self, bell: [i32; 3]) {
        let Some(state) = self.block(bell) else {
            return;
        };
        if !self.state_name(state).ends_with("bell") {
            return;
        }
        let at = [
            bell[0] as f64 + 0.5,
            bell[1] as f64 + 0.5,
            bell[2] as f64 + 0.5,
        ];
        self.play_sound(
            None,
            "minecraft:block.bell.hit",
            crate::sounds::BLOCKS,
            at,
            2.0,
            1.0,
        );
        self.hub.send(
            None,
            play::block_event(self.ids.block_event, bell, 1, 1, state as i32),
        );
        self.emit_vibration(at, "minecraft:block_change");
    }

    /// `BellBlockEntity.updateEntities`: `HEARD_BELL_TIME = gameTime` всем живым
    /// жителям в 32 блоках; рейд проверяет уже `ReactToBell` при активации HIDE.
    pub(super) fn alert_villagers_bell(&self, bell: [i32; 3]) {
        let now = self.game_time();
        let center = [
            f64::from(bell[0]) + 0.5,
            f64::from(bell[1]) + 0.5,
            f64::from(bell[2]) + 0.5,
        ];
        let mut villagers = self.sim().villagers.lock().unwrap();
        for v in villagers.values_mut() {
            if v.trader == TraderKind::Villager && v.health > 0.0 && bell_alert_range(v.pos, center)
            {
                v.bell_hide_until = bell_hide_until(now);
            }
        }
    }

    /// `PoiManager.getRandom`: случайная точка типа в радиусе.
    fn random_poi(
        &self,
        types: &std::collections::HashSet<String>,
        origin: [i32; 3],
        radius: i32,
    ) -> Option<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let mut all = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind) {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) {
                    all.push(*pos);
                }
            }
        }
        if all.is_empty() {
            None
        } else {
            Some(all[rand::random::<u32>() as usize % all.len()])
        }
    }

    /// `LocateHidingPlace.create(radius, speed, closeEnough)`: ближайший дом
    /// в `closeEnough + 1` блоке, если он ближе `closeEnough`; иначе
    /// случайный HOME в `radius`; иначе память HOME.
    fn locate_hiding_place(
        &self,
        pos: [f64; 3],
        home: Option<[i32; 3]>,
        radius: i32,
        close_enough: f64,
    ) -> Option<[i32; 3]> {
        let types = std::collections::HashSet::from(["minecraft:home".to_owned()]);
        let origin = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        // `find(HOME, …, closeEnough + 1)` + `filter(closerToCenterThan)`.
        let search = hiding_search_radius(close_enough as i32);
        if let Some(place) = self
            .nearest_poi(&types, origin, search)
            .filter(|place| hiding_near_enough(pos, *place, close_enough))
        {
            return Some(place);
        }
        // `.or(getRandom(HOME, …, radius))`.
        if let Some(place) = self.random_poi(&types, origin, radius) {
            return Some(place);
        }
        // `.or(() -> tryGet(HOME))`.
        home
    }

    /// `LocateHidingPlace`/`SetHiddenState`: укрытие — дом рядом
    /// (`closeEnough`), иначе случайный дом в `radius`, иначе память HOME;
    /// подход со скоростью пакета (HIDE 0.625, RAID 0.7).
    fn hide_step(
        &self,
        v: &mut Villager,
        radius: i32,
        speed: f64,
        close_enough: f64,
    ) -> Option<([f64; 3], f32)> {
        let hiding = match v.hiding_place {
            Some(h) => h,
            None => {
                let h = self.locate_hiding_place(v.pos, v.home, radius, close_enough)?;
                // `LocateHidingPlace`: стереть WALK_TARGET/PATH/LOOK_TARGET/
                // BREED_TARGET/INTERACTION_TARGET, HIDING_PLACE = место.
                v.move_target = None;
                v.move_speed = 0.0;
                v.nav_path.clear();
                v.nav_goal = None;
                v.look_at = None;
                v.breed_target = None;
                v.interaction_target = None;
                v.hiding_place = Some(h);
                h
            }
        };
        let valid = self.block(hiding).and_then(|s| self.poi_kind(s)) == Some("minecraft:home");
        if !valid {
            v.hiding_place = None;
            return None;
        }
        if hiding_near_enough(v.pos, hiding, close_enough) {
            let center = [
                f64::from(hiding[0]) + 0.5,
                f64::from(hiding[1]),
                f64::from(hiding[2]) + 0.5,
            ];
            let yaw = look_yaw(v.pos, center);
            v.yaw = yaw;
            v.move_target = None;
            v.move_speed = 0.0;
            return Some((v.pos, yaw));
        }
        let target = self.stand_near(hiding, v.pos)?;
        self.walk_step(v, target, speed)
    }

    /// `getPreRaidPackage`/`getRaidPackage`: сбор у колокола или укрытие.
    fn raid_step(
        &self,
        id: i32,
        v: &mut Villager,
        later: &mut Vec<Later>,
    ) -> Option<([f64; 3], f32)> {
        match v.raid_phase {
            RaidPhase::None => None,
            RaidPhase::Victory => {
                let now = self.game_time();
                let celebrating = now < v.celebrate_until;
                // `TriggerGate.triggerOneShuffled`: (5) `MoveToSkySeeingSpot`
                // speed 0.5, (2) `VillageBoundRandomStroll` speed 0.55.
                if !self.has_no_blocks_above(v.pos) {
                    let sky_first = victory_first_goal(rand::random());
                    let goals = if sky_first {
                        [true, false]
                    } else {
                        [false, true]
                    };
                    for sky in goals {
                        if sky {
                            if v.move_target.is_none() {
                                v.move_target = self.sky_point(v.pos);
                            }
                            if let Some(target) = v.move_target
                                && let Some(step) = self.walk_step(v, target, 0.5)
                            {
                                return Some(step);
                            }
                        } else {
                            if v.move_target.is_none() {
                                v.move_target = self.village_bound_stroll_point(v.pos, 10, 7);
                            }
                            if let Some(target) = v.move_target
                                && let Some(step) = self.walk_step(v, target, 0.55)
                            {
                                return Some(step);
                            }
                        }
                    }
                }
                v.move_target = None;
                v.move_speed = 0.0;
                if !celebrating {
                    return Some((v.pos, v.yaw));
                }
                // `CelebrateVillagersSurvivedRaid.tick`: 1% звук, 0.5% фейерверк
                // (фейерверк — только под открытым небом).
                v.yaw = look_yaw(v.pos, [v.pos[0], v.pos[1] + 4.0, v.pos[2]]);
                self.celebrate(v);
                Some((v.pos, v.yaw))
            }
            RaidPhase::PreRaid => {
                if v.meeting_point.is_none()
                    && let Some(bell) = self.meeting_point_near(v.pos)
                {
                    v.meeting_point = Some(bell);
                    // `AcquirePoi(MEETING_POINT)`: `PoiManager.take`.
                    self.add_poi_claim(bell, id);
                    // `AcquirePoi(MEETING_POINT, …, Optional.of((byte)14))`.
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
                }
                let Some(bell) = v.meeting_point else {
                    // `VillageBoundRandomStroll(speed * 1.5 = 0.75)`.
                    if v.move_target.is_none() {
                        v.move_target = self.village_bound_stroll_point(v.pos, 10, 7);
                        v.move_speed = 0.75;
                    }
                    return match v.move_target {
                        Some(target) => self.walk_step(v, target, 0.75),
                        None => Some((v.pos, v.yaw)),
                    };
                };
                // `RingBell` (приоритет 0): 5% за тик, если блок колокола
                // ближе 3 по координатам блоков.
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                if ring_bell_roll(rand::random())
                    && block_closer_than(feet, bell, RING_BELL_FROM_DISTANCE)
                {
                    self.ring_villager_bell(bell);
                    // `BellBlockEntity.updateEntities`: слышат все в 32 блоках.
                    later.push(Later::Bell(bell));
                }
                let now = self.game_time();
                // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.75, 2, 150, 200)`:
                // цель — сам блок колокола, а не соседняя клетка.
                let manhattan = block_manhattan(feet, bell);
                if manhattan <= PRE_RAID_CLOSE {
                    let center = [
                        f64::from(bell[0]) + 0.5,
                        f64::from(bell[1]) + 0.5,
                        f64::from(bell[2]) + 0.5,
                    ];
                    let yaw = look_yaw(v.pos, center);
                    v.yaw = yaw;
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.cant_reach_since = 0;
                    v.cant_reach_target = None;
                    return Some((v.pos, yaw));
                }
                if v.cant_reach_target != Some(bell) {
                    v.cant_reach_target = Some(bell);
                    v.cant_reach_since = 0;
                }
                // Дальше 200 тиков без пути — `releasePoi(MEETING_POINT)`.
                if cant_reach_expired(v.cant_reach_since, now, PRE_RAID_MAX_TIME) {
                    self.forget_unreachable(id, v, bell);
                    return Some((v.pos, v.yaw));
                }
                let target = if manhattan > PRE_RAID_MAX_DISTANCE {
                    // `getPosTowards(15, 7, …)`; если 1000 попыток пусты —
                    // освободить колокол.
                    match self.fallback_walk_target(feet, bell) {
                        Some(target) => target,
                        None => {
                            self.forget_unreachable(id, v, bell);
                            return Some((v.pos, v.yaw));
                        }
                    }
                } else {
                    [f64::from(bell[0]) + 0.5, v.pos[1], f64::from(bell[2]) + 0.5]
                };
                v.move_target = Some(target);
                v.move_speed = 0.75;
                v.move_close = PRE_RAID_CLOSE;
                let step = self.walk_step(v, target, 0.75);
                // `MoveToTargetSink` не построил путь — включаем таймаут.
                if step.is_none() && v.cant_reach_since == 0 {
                    v.cant_reach_since = now;
                }
                step
            }
            // `getRaidPackage`: `LocateHidingPlace(24, 0.7, 1)`.
            RaidPhase::Raid => self.hide_step(v, 24, 0.7, 1.0),
        }
    }

    /// `InsideBrownianWalk`: под крышей выбирает случайную точку в кубе 3×3×3,
    /// где неба не видно, есть опора и нет коллизии.
    fn inside_brownian_target(
        base: [i32; 3],
        can_see_sky: impl Fn([f64; 3]) -> bool,
        standable: impl Fn([i32; 3]) -> bool,
        mut next: impl FnMut(usize) -> usize,
    ) -> Option<[f64; 3]> {
        let center = |c: [i32; 3]| {
            [
                f64::from(c[0]) + 0.5,
                f64::from(c[1]),
                f64::from(c[2]) + 0.5,
            ]
        };
        if can_see_sky(center(base)) {
            return None;
        }
        let mut cells = Vec::with_capacity(27);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    cells.push([base[0] + dx, base[1] + dy, base[2] + dz]);
                }
            }
        }
        for i in (1..cells.len()).rev() {
            let j = next(i + 1).min(i);
            cells.swap(i, j);
        }
        cells
            .into_iter()
            .find(|&c| !can_see_sky(center(c)) && standable(c))
            .map(center)
    }

    /// `InsideBrownianWalk.create(speed)`: под крышей — шаг в случайную
    /// клетку 3×3×3 с опорой и без видимого неба.
    fn inside_brownian_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        Self::inside_brownian_target(
            base,
            |p| self.can_see_sky(p),
            |c| {
                // `loadedAndEntityCanStandOn(pos)`: опора снизу с прочной
                // верхней гранью (`isFaceSturdy(UP)`); `noCollision(AABB)` —
                // клетка и голова свободны.
                let below = [c[0], c[1] - 1, c[2]];
                self.block(below)
                    .is_some_and(|s| self.survival.placement.sturdy(s, 1))
                    && !self.walk_blocked(c)
                    && !self.walk_blocked([c[0], c[1] + 1, c[2]])
            },
            |n| usize::try_from(rand::random::<u32>()).unwrap_or(0) % n.max(1),
        )
    }

    /// `SecondaryPoiSensor`: есть ли грядка в ±4 по XZ и ±2 по Y.
    fn has_secondary_job_site(&self, v: &Villager) -> bool {
        // `secondaryPoi` в 26.3 непуст только у фермера (`Blocks.FARMLAND`).
        if v.profession != "minecraft:farmer" {
            return false;
        }
        !self.secondary_job_sites(v.pos).is_empty()
    }

    /// `SetLookAndInteract(PLAYER, 4)`: запомнить видимого игрока в 4 блоках
    /// (`INTERACTION_TARGET`). Своя задача мозга: идёт каждый тик, даже когда
    /// житель шагает или смотрит на что-то другое.
    fn notice_player(&self, v: &mut Villager, players: &[(Uuid, [f64; 3], Option<Stack>)]) {
        if v.player_target.is_some() {
            return;
        }
        let nearest = players
            .iter()
            .filter(|(_, pos, _)| {
                let dist = crate::mobs::dist2(v.pos, *pos);
                // Луч зрения — только к тем, кто уже достаточно близко.
                look_and_interact_near(dist, true)
                    && look_and_interact_near(dist, self.has_line_of_sight(v.pos, *pos))
            })
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, a.1).total_cmp(&crate::mobs::dist2(v.pos, b.1))
            });
        if let Some(target) = nearest {
            v.player_target = Some(target.0);
        }
    }

    /// `ShowTradesToPlayer.lookAtTarget`: пока житель показывает сделки, он
    /// каждый тик ставит `LOOK_TARGET` на игрока — важнее прочих взглядов.
    fn look_at_customer(
        &self,
        v: &Villager,
        players: &[(Uuid, [f64; 3], Option<Stack>)],
    ) -> Option<f32> {
        let customer = v.show_player?;
        players
            .iter()
            .find(|(uuid, _, _)| *uuid == customer)
            .map(|(_, pos, _)| look_yaw(v.pos, *pos))
    }

    /// `getFullLookBehavior`/`getMinimalLookBehavior`: `RunOne` с весами
    /// (кошка 8, житель/игрок 2, категории существ по 1, ничего 2).
    fn look_step(
        &self,
        v: &mut Villager,
        others: &[VillagerRef],
        players: &[(Uuid, [f64; 3], Option<Stack>)],
        cats: &[[f64; 3]],
        look_targets: &[([f64; 3], crate::mobs::Category)],
    ) -> Option<f32> {
        if v.look_timer > 0 {
            v.look_timer -= 1;
            if let Some(target) = v.look_at {
                if crate::mobs::dist2(v.pos, target) <= 64.0
                    && self.has_line_of_sight(v.pos, target)
                {
                    return Some(look_yaw(v.pos, target));
                }
                v.look_at = None;
            }
            return None;
        }
        let nearest = |points: &[[f64; 3]]| {
            points
                .iter()
                .filter(|p| crate::mobs::dist2(v.pos, **p) <= 64.0)
                .filter(|p| self.has_line_of_sight(v.pos, **p))
                .min_by(|a, b| {
                    crate::mobs::dist2(v.pos, **a).total_cmp(&crate::mobs::dist2(v.pos, **b))
                })
                .copied()
        };
        let cat = nearest(cats);
        let villager = others
            .iter()
            .filter(|(other, _, _)| *other != -1)
            .map(|(_, _, p)| *p)
            .min_by(|a, b| crate::mobs::dist2(v.pos, *a).total_cmp(&crate::mobs::dist2(v.pos, *b)))
            .filter(|p| crate::mobs::dist2(v.pos, *p) <= 64.0)
            .filter(|p| self.has_line_of_sight(v.pos, *p));
        let player = nearest(&players.iter().map(|(_, pos, _)| *pos).collect::<Vec<_>>());
        let mut candidates: Vec<([f64; 3], u32)> = Vec::new();
        if let Some(c) = cat {
            candidates.push((c, 8));
        }
        if let Some(c) = villager {
            candidates.push((c, 2));
        }
        if let Some(c) = player {
            candidates.push((c, 2));
        }
        // `getFullLookBehavior`: по одному `SetEntityLookTarget(MobCategory, 8)`
        // на категорию (вес 1), берётся ближайшая сущность категории.
        let categories = [
            crate::mobs::Category::Creature,
            crate::mobs::Category::WaterCreature,
            crate::mobs::Category::Axolotls,
            crate::mobs::Category::UndergroundWaterCreature,
            crate::mobs::Category::WaterAmbient,
            crate::mobs::Category::Monster,
        ];
        for category in categories {
            let target = look_targets
                .iter()
                .filter(|(_, c)| *c == category)
                .map(|(pos, _)| *pos)
                .filter(|pos| crate::mobs::dist2(v.pos, *pos) <= 64.0)
                .filter(|pos| self.has_line_of_sight(v.pos, *pos))
                .min_by(|a, b| {
                    crate::mobs::dist2(v.pos, *a).total_cmp(&crate::mobs::dist2(v.pos, *b))
                });
            if let Some(pos) = target {
                candidates.push((pos, 1));
            }
        }
        candidates.push((v.pos, 2));
        let roll = rand::random::<u32>() % candidates.iter().map(|(_, w)| *w).sum::<u32>().max(1);
        let mut r = roll;
        for (pos, weight) in candidates {
            if r < weight {
                if pos == v.pos {
                    // `DoNothing(30, 60)` в look-RunOne.
                    v.look_at = None;
                    v.look_timer = 30 + (rand::random::<u32>() % 31) as i32;
                    return None;
                }
                v.look_at = Some(pos);
                // `LookAtTargetSink(45, 90)`.
                v.look_timer = 45 + (rand::random::<u32>() % 46) as i32;
                return Some(look_yaw(v.pos, pos));
            }
            r -= weight;
        }
        v.look_timer = 30 + (rand::random::<u32>() % 31) as i32;
        None
    }

    /// `InteractWith.of(CAT, 8, INTERACTION_TARGET, speed, 2)`: подойти к
    /// кошке и смотреть на неё.
    fn cat_step(&self, v: &mut Villager, cats: &[[f64; 3]]) -> Option<([f64; 3], f32)> {
        if let Some(target) = v.cat_target {
            let nearest = cats.iter().copied().min_by(|a, b| {
                crate::mobs::dist2(*a, target).total_cmp(&crate::mobs::dist2(*b, target))
            });
            let Some(cat) = nearest else {
                v.cat_target = None;
                return None;
            };
            if v.cat_timer > 0 {
                v.cat_timer -= 1;
                if crate::mobs::dist2(v.pos, cat) > 4.0 {
                    return self.walk_step(v, [cat[0], v.pos[1], cat[2]], 0.5);
                }
                let yaw = look_yaw(v.pos, cat);
                v.yaw = yaw;
                return Some((v.pos, yaw));
            }
            v.cat_target = None;
            return None;
        }
        // Пауза между играми с кошкой.
        if !rand::random::<u32>().is_multiple_of(20) {
            return None;
        }
        let cat = cats
            .iter()
            .filter(|p| crate::mobs::dist2(v.pos, **p) <= 8.0 * 8.0)
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, **a).total_cmp(&crate::mobs::dist2(v.pos, **b))
            })
            .copied()?;
        v.cat_target = Some(cat);
        v.cat_timer = 60;
        if crate::mobs::dist2(v.pos, cat) <= 4.0 {
            let yaw = look_yaw(v.pos, cat);
            v.yaw = yaw;
            Some((v.pos, yaw))
        } else {
            self.walk_step(v, [cat[0], v.pos[1], cat[2]], 0.5)
        }
    }

    /// Максимальный возраст ванильных `CropBlock`.
    fn crop_max_age(name: &str) -> Option<i32> {
        Some(match name {
            "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" => 7,
            "minecraft:beetroots" => 3,
            _ => return None,
        })
    }

    /// Есть ли у жителя предмет (по имени) в инвентаре.
    fn has_item(&self, v: &Villager, name: &str) -> bool {
        v.inventory
            .iter()
            .flatten()
            .any(|s| self.item_name(s.item) == name)
    }

    /// Забрать один предмет из инвентаря жителя.
    fn take_item(&self, v: &mut Villager, name: &str) -> bool {
        for slot in &mut v.inventory {
            let Some(stack) = slot else { continue };
            if self.item_name(stack.item) != name {
                continue;
            }
            stack.count -= 1;
            if stack.count <= 0 {
                *slot = None;
            }
            return true;
        }
        false
    }

    /// Семена, которые фермер может посадить (`#villager_plantable_seeds`),
    /// в порядке слотов инвентаря (как `HarvestFarmland.tick`).
    fn plantable_seed(&self, v: &Villager) -> Option<(&'static str, &'static str)> {
        v.inventory
            .iter()
            .flatten()
            .find_map(|stack| plantable_crop(self.item_name(stack.item)))
    }

    /// `HarvestFarmland`/`UseBonemeal`: собрать спелое, посадить семена или
    /// ускорить рост костной мукой в 3×3×3 вокруг фермера.
    fn farm_step(&self, v: &mut Villager) -> Option<([f64; 3], f32)> {
        // `HarvestFarmland.checkExtraStartConditions`: только FARMER
        // (MOB_GRIEFING в сервере всегда включён — геймрулов нет) и
        // `SECONDARY_JOB_SITE`. У `UseBonemeal` таких требований нет.
        if v.work_goal == WorkGoal::Harvest
            && (v.profession != "minecraft:farmer" || !self.has_secondary_job_site(v))
        {
            return None;
        }
        let now = self.game_time();
        // `Behavior.canStillUse`: `timeWorkedSoFar < 200` / `80`.
        if v.farm_deadline > 0 && now >= v.farm_deadline {
            self.stop_farm_session(v, now);
            return None;
        }
        // `UseBonemeal.checkExtraStartConditions`: `tickCount % 10`, сессии
        // не чаще 160 тиков. Идущую сессию это условие не прерывает.
        if v.work_goal == WorkGoal::UseBonemeal
            && v.farm_deadline == 0
            && !bonemeal_ready(v.tick_count, v.last_bonemeal)
        {
            return None;
        }
        // `checkExtraStartConditions`: `countItem(BONE_MEAL) > 0` только для
        // нового старта; сессия с уже потраченной мукой доигрывается до 80.
        if v.work_goal == WorkGoal::UseBonemeal
            && v.farm_deadline == 0
            && !self.has_item(v, "minecraft:bone_meal")
        {
            return None;
        }
        if let Some(target) = v.farm_target {
            let center = [
                target[0] as f64 + 0.5,
                target[1] as f64,
                target[2] as f64 + 0.5,
            ];
            // `tick`: `closerToCenterThan(position, 1.0)`.
            if closer_to_center_than(v.pos, target, 1.0) {
                if farm_work_ready(now, v.farm_cooldown, v.work_goal) {
                    match self.farm_action(v, target) {
                        // `nextOkStartTime` не меняется: следующий тик —
                        // посадка (воздух) или перевыбор цели (недозрелая).
                        FarmAct::Harvested | FarmAct::Planted => v.farm_cooldown = now,
                        FarmAct::Immature => self.next_farm_target(v, now),
                        FarmAct::Bonemealed => {
                            v.farm_cooldown = now + farm_action_delay(WorkGoal::UseBonemeal);
                            if !self.repick_bonemeal_target(v) {
                                self.stop_farm_session(v, now);
                            }
                        }
                        FarmAct::Nothing => {}
                    }
                }
                return Some((v.pos, v.yaw));
            }
            // Приподнятая грядка: у самой клетки обычная ходьба уже считает цель
            // достигнутой, а работать можно, только взойдя на неё.
            let (dx, dz) = (center[0] - v.pos[0], center[2] - v.pos[2]);
            if dx * dx + dz * dz < ARRIVED * ARRIVED {
                let at = [center[0], v.pos[1], center[2]];
                return self.walk_step_direct(v, at, walk_blocks(v.trader, 0.5), 0.1);
            }
            // `WalkTarget(aboveFarmlandPos/cropPos, 0.5, 1)`.
            return self.walk_step(v, [center[0], v.pos[1], center[2]], 0.5);
        }
        // `checkExtraStartConditions`/`pickNextTarget`: свежий снимок 3×3×3.
        let targets = if v.work_goal == WorkGoal::UseBonemeal {
            self.bonemeal_targets(v)
        } else {
            self.harvest_targets(v)
        };
        if targets.is_empty() {
            return None;
        }
        let pick = targets[rand::random::<usize>() % targets.len()];
        if v.farm_deadline == 0 {
            // `UseBonemeal.start`: `nextWorkCycleTime = now`; у
            // `HarvestFarmland.start` нужен `gameTime > nextOkStartTime`.
            if v.work_goal == WorkGoal::UseBonemeal {
                v.farm_cooldown = now;
            } else if !farm_work_ready(now, v.farm_cooldown, WorkGoal::Harvest) {
                return None;
            }
            v.farm_deadline = now + farm_session_ticks(v.work_goal);
        }
        v.farm_valid = targets;
        v.farm_target = Some(pick);
        let center = [pick[0] as f64 + 0.5, v.pos[1], pick[2] as f64 + 0.5];
        self.walk_step(v, center, 0.5)
    }

    /// `HarvestFarmland.checkExtraStartConditions`: 3×3×3; спелая культура
    /// или воздух над farmland при наличии `#villager_plantable_seeds`.
    fn harvest_targets(&self, v: &Villager) -> Vec<[i32; 3]> {
        let mut targets = Vec::new();
        for p in self.farm_scan(v) {
            let Some(state) = self.block(p) else { continue };
            let name = self.state_name(state);
            if let Some(max) = Self::crop_max_age(name) {
                let age = self
                    .survival
                    .placement
                    .prop(state, "age")
                    .and_then(|a| a.parse::<i32>().ok())
                    .unwrap_or(0);
                if age >= max {
                    targets.push(p);
                }
            } else if name.ends_with(":air")
                && self
                    .block([p[0], p[1] - 1, p[2]])
                    .is_some_and(|s| self.state_name(s).ends_with("farmland"))
                && self.plantable_seed(v).is_some()
            {
                targets.push(p);
            }
        }
        targets
    }

    /// `UseBonemeal.pickNextTarget`: 3×3×3, только недозрелые культуры.
    fn bonemeal_targets(&self, v: &Villager) -> Vec<[i32; 3]> {
        let mut targets = Vec::new();
        for p in self.farm_scan(v) {
            let Some(state) = self.block(p) else { continue };
            let Some(max) = Self::crop_max_age(self.state_name(state)) else {
                continue;
            };
            let age = self
                .survival
                .placement
                .prop(state, "age")
                .and_then(|a| a.parse::<i32>().ok())
                .unwrap_or(0);
            if age < max {
                targets.push(p);
            }
        }
        targets
    }

    /// `BlockPos`-обход 3×3×3 от `villager.blockPosition()`.
    fn farm_scan(&self, v: &Villager) -> Vec<[i32; 3]> {
        let base = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let mut out = Vec::with_capacity(27);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    out.push([base[0] + dx, base[1] + dy, base[2] + dz]);
                }
            }
        }
        out
    }

    /// `HarvestFarmland.tick`: недозрелая цель убирается из списка, затем
    /// случайная оставшаяся; пустой список — `stop`.
    fn next_farm_target(&self, v: &mut Villager, now: i64) {
        if let Some(current) = v.farm_target {
            drop_farm_target(&mut v.farm_valid, current);
        }
        match random_target(&v.farm_valid) {
            Some(next) => {
                v.farm_target = Some(next);
                v.farm_cooldown = now + farm_action_delay(WorkGoal::Harvest);
            }
            None => self.stop_farm_session(v, now),
        }
    }

    /// `UseBonemeal.tick`: после `growCrop` — новый `pickNextTarget`.
    fn repick_bonemeal_target(&self, v: &mut Villager) -> bool {
        match random_target(&self.bonemeal_targets(v)) {
            Some(next) => {
                v.farm_target = Some(next);
                true
            }
            None => {
                v.farm_target = None;
                false
            }
        }
    }

    /// `HarvestFarmland.stop`/`UseBonemeal.stop`.
    fn stop_farm_session(&self, v: &mut Villager, now: i64) {
        v.farm_target = None;
        v.farm_valid.clear();
        v.farm_deadline = 0;
        v.goal_timer = 0;
        if v.work_goal == WorkGoal::UseBonemeal {
            // `UseBonemeal.stop`: `lastBonemealingSession = tickCount`;
            // своего `nextOkStartTime` у поведения нет.
            v.last_bonemeal = v.tick_count;
            v.farm_cooldown = 0;
        } else {
            // `HarvestFarmland.stop`: `nextOkStartTime = gameTime + 40`.
            v.farm_cooldown = now + 40;
        }
    }

    /// Одно действие на выбранном блоке (`HarvestFarmland.tick`).
    fn farm_action(&self, v: &mut Villager, p: [i32; 3]) -> FarmAct {
        let Some(state) = self.block(p) else {
            return FarmAct::Nothing;
        };
        let name = self.state_name(state);
        if let Some(max) = Self::crop_max_age(name) {
            let age = self
                .survival
                .placement
                .prop(state, "age")
                .and_then(|a| a.parse::<i32>().ok())
                .unwrap_or(0);
            let harvest_goal = v.work_goal == WorkGoal::Harvest;
            if age >= max {
                if !harvest_goal {
                    return FarmAct::Nothing;
                }
                self.break_drops(p);
                self.set_block(p, 0);
                // `destroyBlock(..., drop)`: настоящая block
                // loot-таблица (`minecraft:blocks/wheat` и т. п.).
                let short = name.strip_prefix("minecraft:").unwrap_or(name);
                let table = format!("minecraft:blocks/{short}");
                let age_s = age.to_string();
                let prop = |q: &str| (q == "age").then(|| age_s.clone());
                let level = |_: &str| 0;
                let ctx = crate::loot::Ctx {
                    prop: &prop,
                    table: &table,
                    block: name,
                    tool: None,
                    level: &level,
                    entity: None,
                    killed_by_player: false,
                    smelt: &|_| None,
                };
                for drop in crate::loot::roll(&self.survival.loot, &ctx, &mut rand::thread_rng()) {
                    let Some(id) = self.item_id(&drop.name) else {
                        continue;
                    };
                    let Some(extra) = self.loot_extra(&drop, Some(p)) else {
                        continue;
                    };
                    let mut stack = Stack::new(id, drop.count.min(self.max_stack(id).max(1)));
                    stack.extra = extra;
                    self.drop_item(
                        [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5],
                        [0.0, 0.2, 0.0],
                        stack,
                        items::BLOCK_DELAY,
                    );
                }
                return FarmAct::Harvested;
            }
            if harvest_goal {
                // `state` прочитан до разрушения: посадка в тот же тик не
                // выполняется; недозрелая культура — повод сменить цель.
                return FarmAct::Immature;
            }
            if self.has_item(v, "minecraft:bone_meal")
                && self.bonemeal_at(p)
                && self.take_item(v, "minecraft:bone_meal")
            {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 1505, p, 15, false),
                );
                return FarmAct::Bonemealed;
            }
            return FarmAct::Nothing;
        }
        if v.work_goal == WorkGoal::Harvest && self.plant_crop(v, p) {
            return FarmAct::Planted;
        }
        FarmAct::Nothing
    }

    /// `HarvestFarmland.tick`: посадить `#villager_plantable_seeds` в воздух
    /// над грядкой (сразу после сбора или как цель). `true`, если посадил.
    fn plant_crop(&self, v: &mut Villager, p: [i32; 3]) -> bool {
        let air = self
            .block(p)
            .is_some_and(|s| self.state_name(s).ends_with(":air"));
        let farmland = self
            .block([p[0], p[1] - 1, p[2]])
            .is_some_and(|s| self.state_name(s).ends_with("farmland"));
        if !air || !farmland {
            return false;
        }
        let Some((seed, crop)) = self.plantable_seed(v) else {
            return false;
        };
        let Some(block) = self.survival.placement.default_state(crop) else {
            return false;
        };
        if !self.take_item(v, seed) {
            return false;
        }
        self.set_block(p, block);
        self.play_sound(
            None,
            "minecraft:item.crop.plant",
            crate::sounds::BLOCKS,
            [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5],
            1.0,
            1.0,
        );
        true
    }

    /// `UseBonemeal.start/stop`: во время сессии (до 80 тиков) в основной руке
    /// костная мука; конец сессии/смена активности убирают предмет.
    fn sync_bonemeal_hand(&self, id: i32, v: &mut Villager) {
        let hold = bonemeal_should_hold(v.work_goal, v.activity, v.farm_deadline > 0);
        if hold == v.bonemeal_holding {
            return;
        }
        v.bonemeal_holding = hold;
        let item = if hold {
            self.item_id("minecraft:bone_meal")
                .map(|item| Stack::new(item, 1))
        } else {
            None
        };
        self.hub.send(
            None,
            play::set_equipment(self.ids.set_equipment, id, &[(0, item)]),
        );
    }

    /// `GoToWantedItem`: идёт к ближайшему нужному предмету в 4 блоках и
    /// подбирает его в инвентарь жителя.
    fn pickup_step(&self, v: &mut Villager) -> Option<([f64; 3], f32)> {
        let mut found = None;
        {
            let mut dropped = self.sim().dropped.lock().unwrap();
            if let Some(id) = v.pickup_target {
                if let Some(d) = dropped.get(&id) {
                    if d.free_for_mobs()
                        && villager_wants_item(self.item_name(d.stack.item), &v.profession)
                    {
                        found = Some((id, d.pos, d.stack));
                    } else {
                        v.pickup_target = None;
                    }
                } else {
                    v.pickup_target = None;
                }
            }
            if found.is_none() {
                // `NearestItemSensor`: ближайший видимый нужный предмет в
                // 32 блоках; `GoToWantedItem` идёт к нему, только если он
                // ближе 4 блоков (`closerThan(maxDist = 4)`).
                let nearest = dropped
                    .iter()
                    .filter(|(_, d)| {
                        d.free_for_mobs()
                            && villager_wants_item(self.item_name(d.stack.item), &v.profession)
                            && villager_sees_item(v.pos, d.pos)
                            && self.has_line_of_sight(v.pos, d.pos)
                    })
                    .min_by(|a, b| {
                        crate::mobs::dist2(v.pos, a.1.pos)
                            .total_cmp(&crate::mobs::dist2(v.pos, b.1.pos))
                    })
                    .map(|(&id, d)| (id, d.pos, d.stack));
                if let Some((id, pos, stack)) = nearest
                    && crate::mobs::dist2(v.pos, pos) <= 16.0
                {
                    v.pickup_target = Some(id);
                    found = Some((id, pos, stack));
                }
            }
            if let Some((id, pos, stack)) = found
                && self.vars.flag("mob_griefing")
                && villager_in_reach(v.pos, pos)
            {
                let left = self.give_villager_item(v, stack.item, stack.count);
                v.pickup_target = None;
                if left > 0 {
                    // `AbstractVillager.pickUpItem`: остаток остаётся в `ItemEntity`.
                    if let Some(d) = dropped.get_mut(&id) {
                        d.stack.count = left;
                    }
                } else {
                    dropped.remove(&id);
                    self.hub
                        .send(None, play::remove_entities(self.ids.remove_entities, &[id]));
                }
                return None;
            }
        }
        let (_, pos, _) = found?;
        v.move_target = Some(pos);
        self.walk_step(v, pos, 0.5)
    }

    /// `Mob.aiStep`: каждый тик подбирает предметы, чьи AABB пересекаются с
    /// хитбоксом жителя + `ITEM_PICKUP_REACH` (`mobGriefing` и `wantsToPickUp`).
    fn auto_pickup(&self, v: &mut Villager) {
        let mut dropped = self.sim().dropped.lock().unwrap();
        let mut taken = Vec::new();
        for (&id, d) in dropped.iter_mut() {
            if !d.free_for_mobs()
                || !villager_wants_item(self.item_name(d.stack.item), &v.profession)
                || !villager_in_reach(v.pos, d.pos)
            {
                continue;
            }
            let left = self.give_villager_item(v, d.stack.item, d.stack.count);
            if left > 0 {
                d.stack.count = left;
            } else {
                taken.push(id);
            }
        }
        for id in taken {
            dropped.remove(&id);
            self.hub
                .send(None, play::remove_entities(self.ids.remove_entities, &[id]));
        }
    }

    /// `WorkAtComposter.useWorkstation`: хлеб из пшеницы и компостирование.
    fn use_workstation(&self, v: &mut Villager) {
        if v.profession != "minecraft:farmer" {
            return;
        }
        let Some(site) = v.job_site else {
            return;
        };
        let Some(state) = self.block(site) else {
            return;
        };
        if self.state_name(state) != "minecraft:composter" {
            return;
        }
        self.composter_bread(v);
        self.composter_fill(v, site, state);
    }

    fn villager_item_count(&self, v: &Villager, name: &str) -> i32 {
        v.inventory
            .iter()
            .flatten()
            .filter(|s| self.item_name(s.item) == name)
            .map(|s| s.count)
            .sum()
    }

    /// `SimpleContainer.addItem`: возвращает остаток, не поместившийся в инвентарь.
    fn give_villager_item(&self, v: &mut Villager, item: i32, count: i32) -> i32 {
        let mut left = count;
        let max = self.max_stack(item).max(1);
        for slot in &mut v.inventory {
            if left <= 0 {
                break;
            }
            if let Some(stack) = slot
                && stack.item == item
                && stack.count < max
            {
                let add = left.min(max - stack.count);
                stack.count += add;
                left -= add;
            }
        }
        for slot in &mut v.inventory {
            if left <= 0 {
                break;
            }
            if slot.is_none() {
                let add = left.min(max);
                *slot = Some(Stack::new(item, add));
                left -= add;
            }
        }
        left
    }

    fn composter_bread(&self, v: &mut Villager) {
        let bread = self.villager_item_count(v, "minecraft:bread");
        let wheat = self.villager_item_count(v, "minecraft:wheat");
        let n = bread_from_wheat(bread, wheat);
        if n <= 0 {
            return;
        }
        let Some(bread_item) = self.item_id("minecraft:bread") else {
            return;
        };
        for _ in 0..n * 3 {
            if !self.take_item(v, "minecraft:wheat") {
                break;
            }
        }
        // `SimpleContainer.addItem` остаток → `spawnAtLocation(..., 0.5)`.
        let left = self.give_villager_item(v, bread_item, n);
        if left > 0 {
            self.drop_item(
                [v.pos[0], v.pos[1] + 0.5, v.pos[2]],
                [0.0, 0.0, 0.0],
                Stack::new(bread_item, left),
                items::BLOCK_DELAY,
            );
        }
    }

    fn composter_fill(&self, v: &mut Villager, site: [i32; 3], state: u32) {
        let level = self
            .survival
            .placement
            .prop(state, "level")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        let mut level = level;
        if level >= 8 {
            // `ComposterBlock.extractProduce`: BONE_MEAL выпадает как
            // `ItemEntity` над компостером (не в инвентарь).
            if let Some(bone_meal) = self.item_id("minecraft:bone_meal") {
                self.drop_item(
                    composter_produce_origin(site, rand::random(), rand::random()),
                    [0.0, 0.0, 0.0],
                    Stack::new(bone_meal, 1),
                    items::BLOCK_DELAY,
                );
            }
            if let Some(next) = self.survival.placement.with_prop(state, "level", "0") {
                self.set_block(site, next);
            }
            // `ComposterBlock.extractProduce`: `SoundEvents.COMPOSTER_EMPTY`.
            self.play_sound(
                None,
                "minecraft:block.composter.empty",
                crate::sounds::BLOCKS,
                [
                    f64::from(site[0]) + 0.5,
                    f64::from(site[1]) + 0.5,
                    f64::from(site[2]) + 0.5,
                ],
                1.0,
                1.0,
            );
            level = 0;
        }
        // `WorkAtComposter.compostItems`: компостируется только избыток
        // `wheat_seeds`/`beetroot_seeds` (сверх 10 каждого, с конца инвентаря),
        // до 20 попыток. В 26.3 `insertItem` тратит предмет на каждой попытке
        // (`addLayer` возвращает состояние), а слой добавляется всегда на
        // уровне 0 и с шансом `compostable` (30% для семян) иначе.
        let seeds = [
            self.item_id("minecraft:wheat_seeds"),
            self.item_id("minecraft:beetroot_seeds"),
        ];
        let mut budget = 20;
        let mut counts = [0_i32; 2];
        for i in (0..v.inventory.len()).rev() {
            if budget <= 0 || level >= 7 {
                break;
            }
            let Some(stack) = v.inventory[i] else {
                continue;
            };
            let Some(idx) = seeds.iter().position(|s| *s == Some(stack.item)) else {
                continue;
            };
            let count = stack.count;
            let seen = counts[idx];
            counts[idx] += count;
            let amount = compost_amount(seen, count, budget);
            if amount <= 0 {
                continue;
            }
            budget -= amount;
            let chance = compost_chance(self.item_name(stack.item)).unwrap_or(0.0);
            let mut left = count;
            for _ in 0..amount {
                if level >= 7 {
                    break;
                }
                // `ComposterBlock.insertItem` -> `stack.shrink(1)`.
                left -= 1;
                if composter_raises(level, chance, rand::random()) {
                    level += 1;
                }
                if left <= 0 {
                    break;
                }
            }
            v.inventory[i] = if left <= 0 {
                None
            } else {
                let mut rest = stack;
                rest.count = left;
                Some(rest)
            };
        }
        let original_level = self
            .survival
            .placement
            .prop(state, "level")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        if level != original_level
            && let Some(next) =
                self.survival
                    .placement
                    .with_prop(state, "level", &level.to_string())
        {
            self.set_block(site, next);
        }
        if level == 7 && original_level < 7 {
            // `ComposterBlock.addLayer`: `scheduleTick(pos, COMPOSTER, 20)` —
            // через 20 тиков уровень станет 8 и зазвучит `composter.ready`.
            self.schedule(site, 20);
        }
        // `spawnComposterFillEffects`: `levelEvent(1500, pos, state != original)`.
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                1500,
                site,
                i32::from(level != original_level),
                false,
            ),
        );
    }

    /// `JumpOnBed`: малыш идёт к `NEAREST_BED`, прыгает `3 + nextInt(4)` раз
    /// с кулдауном 5 тиков и бросает это после 100 тиков ходьбы.
    fn jump_on_bed_step(&self, id: i32, v: &mut Villager) -> Option<([f64; 3], f32)> {
        // `checkExtraStartConditions`: `Mob.isBaby() && nearBed`.
        if v.age >= 0 {
            return None;
        }
        if v.jump_target.is_none() {
            // `start`: `targetBed = NEAREST_BED`, 100 тиков на дорогу,
            // `remainingJumps = 3 + nextInt(4)`, `WalkTarget(bed, speed, 0)`.
            let bed = v.nearest_bed?;
            v.jump_target = Some(bed);
            v.jump_reach = JUMP_ON_BED_REACH;
            v.jump_left = initial_bed_jumps(rand::random());
            v.jump_cooldown = 0;
        }
        let bed = v.jump_target?;
        // `canStillUse`: цель всё ещё `#minecraft:beds`.
        if !self.jumpable_bed_at(bed) {
            self.stop_jump_on_bed(id, v);
            return None;
        }
        let on_bed = self.on_or_over_bed(v.pos);
        // `tiredOfWalking` / `tiredOfJumping`.
        if jump_on_bed_tired(on_bed, v.jump_reach, v.jump_left) {
            self.stop_jump_on_bed(id, v);
            return None;
        }
        // `tick`: на кровати кулдаун тикает и во время прыжка (5 тиков от
        // `JumpControl.jump()`); `onOrOverBed` истинно, пока под ногами кровать.
        if on_bed && v.jump_cooldown > 0 {
            v.jump_cooldown -= 1;
        }
        if v.jump_phase > 0 {
            // Тик прыжка: `LivingEntity.travel` — смещение и гравитация.
            v.jump_phase += 1;
            if v.jump_phase >= bed_jump_land_tick() {
                v.pos[1] = v.jump_base_y;
                v.jump_phase = 0;
                v.airborne = false;
            } else {
                v.pos[1] = v.jump_base_y + bed_jump_offset(v.jump_phase);
                v.airborne = true;
            }
            return Some((v.pos, v.yaw));
        }
        if on_bed {
            if v.jump_cooldown > 0 || !self.on_bed_surface(v.pos) {
                return Some((v.pos, v.yaw));
            }
            // `JumpControl.jump()`: `remainingJumps--`, `cooldown = 5`.
            v.jump_left -= 1;
            v.jump_cooldown = JUMP_ON_BED_COOLDOWN;
            v.jump_base_y = v.pos[1];
            v.jump_phase = 1;
            v.pos[1] = v.jump_base_y + bed_jump_offset(1);
            v.airborne = true;
            return Some((v.pos, v.yaw));
        }
        // `!onOrOverBed`: `remainingTimeToReachBed--` и шаг к кровати
        // (`WalkTarget(bed, speed, close 0)`).
        v.jump_reach -= 1;
        let center = [bed[0] as f64 + 0.5, bed[1] as f64, bed[2] as f64 + 0.5];
        let xz = ((v.pos[0] - center[0]).powi(2) + (v.pos[2] - center[2]).powi(2)).sqrt();
        // В нашей ходьбе кровать непроходима: у самой цели поднимаемся на
        // поверхность, как это делает pathfinder ванили.
        if xz <= 0.85 {
            v.pos = [center[0], center[1] + 0.5625, center[2]];
            v.airborne = false;
            return Some((v.pos, v.yaw));
        }
        self.walk_step(v, [center[0], v.pos[1], center[2]], 0.5)
    }

    /// `JumpOnBed.stop`: сбросить цель и счётчики; в симуляции без физики
    /// ещё и сойти с кровати на свободное место.
    fn stop_jump_on_bed(&self, id: i32, v: &mut Villager) {
        if v.jump_phase > 0 {
            v.pos[1] = v.jump_base_y;
            v.jump_phase = 0;
            v.airborne = false;
        }
        if self.on_or_over_bed(v.pos) {
            let feet = [
                v.pos[0].floor() as i32,
                v.pos[1].floor() as i32,
                v.pos[2].floor() as i32,
            ];
            let bed = if self.jumpable_bed_at(feet) {
                feet
            } else {
                [feet[0], feet[1] - 1, feet[2]]
            };
            if let Some(pos) = self.find_stand_up(bed, v.yaw, -1, &[]) {
                v.pos = pos;
            } else if let Some(pos) = self.stand_near(bed, v.pos) {
                v.pos = pos;
            }
            v.sent_pos = play::quantize(v.pos);
            self.hub.send(
                None,
                play::teleport_entity(self.ids.teleport_entity, id, v.pos, v.yaw, 0.0, true),
            );
        }
        v.jump_target = None;
        v.jump_reach = 0;
        v.jump_left = 0;
        v.jump_cooldown = 0;
        v.move_target = None;
        v.move_speed = 0.0;
    }

    /// `JumpOnBed.isJumpable`: блок в
    /// `#minecraft:villager_babies_can_jump_on_bed` (`#minecraft:beds`).
    fn jumpable_bed_at(&self, p: [i32; 3]) -> bool {
        self.block(p)
            .is_some_and(|s| self.state_name(s).ends_with("_bed"))
    }

    /// `JumpOnBed.onOrOverBed`: блок ног или блок под ногами — кровать.
    fn on_or_over_bed(&self, pos: [f64; 3]) -> bool {
        let feet = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.jumpable_bed_at(feet) || self.jumpable_bed_at([feet[0], feet[1] - 1, feet[2]])
    }

    /// `JumpOnBed.onBedSurface`: блок ног — кровать.
    fn on_bed_surface(&self, pos: [f64; 3]) -> bool {
        let feet = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.jumpable_bed_at(feet)
    }

    /// `PlayTagWithOtherKids`: раз в 10 тиков малыш либо убегает от того,
    /// кто его догоняет, либо сам догоняет другого малыша (0.6 modifier).
    fn play_tag_step(
        &self,
        id: i32,
        v: &mut Villager,
        babies: &[(i32, u128, [f64; 3], Option<u128>)],
    ) -> Option<([f64; 3], f32)> {
        let me = v.uuid.as_u128();
        // `level.getRandom().nextInt(10) != 0` — продолжаем текущую погоню.
        if !rand::random::<u32>().is_multiple_of(10) {
            let target = v.tag_target?;
            let (_, _, pos, _) = babies.iter().find(|(_, u, _, _)| *u == target)?;
            v.yaw = look_yaw(v.pos, *pos);
            return self.walk_step(v, [pos[0], v.pos[1], pos[2]], 0.17);
        }
        // Кто-то гонится за мной — убегаем (`LandRandomPos` 20 x 8).
        let chased = babies
            .iter()
            .any(|(other, _, _, target)| *other != id && *target == Some(me));
        if chased {
            v.tag_target = None;
            if v.move_target.is_none() || v.wander_timer <= 0 {
                v.move_target = self.flee_point(v.pos);
                v.wander_timer = 40;
            }
            v.wander_timer -= 1;
            return self.walk_step(v, v.move_target?, 0.17);
        }
        // Ищем, кого уже догоняют (1..=5 преследователей), иначе любого.
        let mut counts: Vec<(u128, i32)> = Vec::new();
        for (_, _, _, target) in babies {
            if let Some(target) = target {
                match counts.iter_mut().find(|(u, _)| u == target) {
                    Some(entry) => entry.1 += 1,
                    None => counts.push((*target, 1)),
                }
            }
        }
        let candidate = counts
            .iter()
            .filter(|(_, n)| (1..=5).contains(n))
            .min_by_key(|(_, n)| *n)
            .map(|(u, _)| *u)
            .or_else(|| {
                babies
                    .iter()
                    .find(|(other, _, _, _)| *other != id)
                    .map(|(_, u, _, _)| *u)
            })?;
        let (_, _, pos, _) = babies.iter().find(|(_, u, _, _)| *u == candidate)?;
        v.tag_target = Some(candidate);
        v.yaw = look_yaw(v.pos, *pos);
        self.walk_step(v, [pos[0], v.pos[1], pos[2]], 0.17)
    }

    /// `GoToClosestVillage`: если житель вне деревни, идёт к ближайшей
    /// деревенской точке (колокол/дом/рабочий блок).
    fn nearest_village_poi(&self, base: [i32; 3], radius: i32) -> Option<[i32; 3]> {
        let mut types: std::collections::HashSet<String> = poi::job_types();
        types.insert("minecraft:home".into());
        types.insert("minecraft:meeting".into());
        self.nearest_poi(&types, base, radius)
    }

    fn closest_village_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let target = self.nearest_village_poi(base, 48)?;
        let center = [
            f64::from(target[0]) + 0.5,
            f64::from(target[1]),
            f64::from(target[2]) + 0.5,
        ];
        // `isVillage`: в пределах 16 блоков от POI деревни уже не уходим.
        if crate::mobs::dist2(pos, center) <= 16.0 * 16.0 {
            return None;
        }
        village_towards(base, target, |p| self.nav_passable(p), rand::random)
    }

    /// `LandRandomPos.getPos(mob, xz, y)`: случайная проходимая точка.
    fn land_random_point(&self, pos: [f64; 3], xz: i32, y: i32) -> Option<[f64; 3]> {
        let xz = u32::try_from(xz * 2 + 1).ok()?;
        let y = u32::try_from(y * 2 + 1).ok()?;
        for _ in 0..10 {
            let dx = f64::from(rand::random::<u32>() % xz) - f64::from(xz / 2);
            let dz = f64::from(rand::random::<u32>() % xz) - f64::from(xz / 2);
            let dy = f64::from(rand::random::<u32>() % y) - f64::from(y / 2);
            let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let cell = target.map(|v| v.floor() as i32);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if self.nav_passable(cell)
                && self
                    .block(below)
                    .is_some_and(|s| self.survival.placement.solid(s))
                && !self.dangerous_block(below)
            {
                return Some(target);
            }
        }
        None
    }

    /// `VillageBoundRandomStroll(speed, maxXZ, maxY)`: в деревне — точка в
    /// `maxXZ × maxY`, вне её — в сторону ближайшей деревенской секции.
    fn village_bound_stroll_point(
        &self,
        pos: [f64; 3],
        max_xz: i32,
        max_y: i32,
    ) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let target = self.nearest_village_poi(base, 48);
        let in_village = target.is_some_and(|t| {
            crate::mobs::dist2(
                pos,
                [
                    f64::from(t[0]) + 0.5,
                    f64::from(t[1]),
                    f64::from(t[2]) + 0.5,
                ],
            ) <= 16.0 * 16.0
        });
        if !in_village && let Some(target) = target {
            return stroll_towards(
                base,
                target,
                max_xz,
                max_y,
                |p| self.nav_passable(p),
                rand::random,
            );
        }
        self.land_random_point(pos, max_xz, max_y)
    }

    /// `SetWalkTargetAwayFrom`/`LandRandomPos.getPosAway`: случайная точка
    /// в 16 блоках по XZ и 7 по Y, дальше от угрозы.
    fn away_point(&self, pos: [f64; 3], threat: [f64; 3]) -> Option<[f64; 3]> {
        for _ in 0..10 {
            let dx = f64::from(rand::random::<u32>() % 33) - 16.0;
            let dz = f64::from(rand::random::<u32>() % 33) - 16.0;
            let dy = f64::from(rand::random::<u32>() % 15) - 7.0;
            let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let cell = target.map(|v| v.floor() as i32);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if away_from_target(target, pos, threat)
                && !self.walk_blocked(cell)
                && !self.walk_blocked([cell[0], cell[1] + 1, cell[2]])
                && self
                    .block(below)
                    .is_some_and(|s| self.survival.placement.solid(s))
                && !self.dangerous_block(cell)
                && !self.dangerous_block(below)
            {
                return Some(target);
            }
        }
        None
    }

    /// Случайная проходимая точка в 20 блоках по XZ и 8 по Y.
    fn flee_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        for _ in 0..10 {
            let dx = f64::from(rand::random::<u32>() % 41) - 20.0;
            let dz = f64::from(rand::random::<u32>() % 41) - 20.0;
            let dy = f64::from(rand::random::<u32>() % 9) - 4.0;
            let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let cell = target.map(|v| v.floor() as i32);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if !self.walk_blocked(cell)
                && !self.walk_blocked([cell[0], cell[1] + 1, cell[2]])
                && self
                    .block(below)
                    .is_some_and(|s| self.survival.placement.solid(s))
                && !self.dangerous_block(cell)
                && !self.dangerous_block(below)
            {
                return Some(target);
            }
        }
        None
    }

    /// `VillagerMakeLove`: пара, 275-325 тиков, свободная кровать и ребёнок.
    fn breed_step(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        breedable: &[(i32, bool, String)],
        births: &mut Vec<Birth>,
        later: &mut Vec<Later>,
    ) -> Option<([f64; 3], f32)> {
        let now = self.game_time();
        if let Some(target) = v.breed_target {
            let Some((other_id, _, pos)) = others
                .iter()
                .find(|(other, uuid, _)| *other != id && *uuid == target)
            else {
                v.breed_target = None;
                v.breed_partner = None;
                v.breed_until = 0;
                return None;
            };
            let partner_ok = breedable.iter().any(|(pid, ok, _)| pid == other_id && *ok);
            // `VillagerMakeLove.canStillUse`: `time <= birthTimestamp`
            // и `isBreedingPossible` (цель видна, оба могут размножаться).
            if !partner_ok || !self.can_breed(v) {
                v.breed_target = None;
                v.breed_partner = None;
                v.breed_until = 0;
                return None;
            }
            if v.breed_until == 0 {
                v.breed_until = now + 275 + i64::from(rand::random::<u32>() % 50);
                // `VillagerMakeLove.start`: event 18 (сердечки) обоим.
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, id, 18));
                if let Some(partner) = v.breed_partner {
                    self.hub
                        .send(None, inv::entity_event(self.ids.entity_event, partner, 18));
                }
            }
            // `canStillUse` ложно после `birthTimestamp` без рождения —
            // поведение останавливается и `BREED_TARGET` стирается.
            if now > v.breed_until {
                v.breed_target = None;
                v.breed_partner = None;
                v.breed_until = 0;
                return None;
            }
            let dist = crate::mobs::dist2(v.pos, *pos);
            if dist > 5.0 {
                // `tick`: пока пара дальше 5 (в квадрате), идём навстречу
                // (`lockGazeAndWalkToEachOther(..., 0.5, 2)`).
                if let Some(step) = stop_point(v.pos, *pos, COURT_STOP) {
                    return self.walk_step(v, step, 0.5);
                }
                let yaw = look_yaw(v.pos, *pos);
                v.yaw = yaw;
                return Some((v.pos, yaw));
            }
            // Близко: взгляд друг на друга и шаг навстречу каждый тик, причём
            // обоим — `lockGazeAndWalkToEachOther` ставит цель и партнёру.
            let yaw = look_yaw(v.pos, *pos);
            v.yaw = yaw;
            later.push(Later::Come(*other_id, v.pos));
            if now >= v.breed_until {
                // `eatAndDigestFood` обоим, затем `tryToGiveBirth`.
                self.eat_and_digest_food(v);
                if let Some(partner) = v.breed_partner {
                    later.push(Later::Eat(partner));
                }
                self.try_birth(id, v, breedable, births);
            } else if rand::random::<u32>().is_multiple_of(35) {
                // `VillagerMakeLove.tick`: 1/35 — сердечки (12) обоим.
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, id, 12));
                if let Some(partner) = v.breed_partner {
                    self.hub
                        .send(None, inv::entity_event(self.ids.entity_event, partner, 12));
                }
            }
            return Some((v.pos, yaw));
        }
        if !self.can_breed(v) || v.activity != Activity::Idle {
            return None;
        }
        let partner = others
            .iter()
            .filter(|(other, _, _)| *other != id)
            .filter(|(other, _, pos)| {
                breedable.iter().any(|(pid, ok, _)| pid == other && *ok)
                    && crate::mobs::dist2(v.pos, *pos) <= 8.0 * 8.0
            })
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, a.2).total_cmp(&crate::mobs::dist2(v.pos, b.2))
            });
        let (partner_id, uuid, pos) = partner?;
        v.breed_target = Some(*uuid);
        v.breed_partner = Some(*partner_id);
        v.breed_until = 0;
        self.walk_step(v, *pos, 0.21)
    }

    /// `VillagerMakeLove.tryToGiveBirth`: свободная кровать и запрос на
    /// рождение (сам спавн — после цикла, без блокировки жителей).
    fn try_birth(
        &self,
        id: i32,
        v: &mut Villager,
        breedable: &[(i32, bool, String)],
        births: &mut Vec<Birth>,
    ) {
        let Some(bed) = self.take_vacant_bed(v) else {
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 13));
            if let Some(partner) = v.breed_partner {
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, partner, 13));
            }
            v.breed_target = None;
            v.breed_partner = None;
            v.breed_until = 0;
            return;
        };
        let partner_kind = v
            .breed_partner
            .and_then(|pid| breedable.iter().find(|(bid, _, _)| *bid == pid))
            .map(|(_, _, kind)| kind.clone())
            .unwrap_or_else(|| v.kind.clone());
        // `Villager.getBreedOffspring`: 50% биом, 25% родитель, 25% партнёр.
        // Биомы в симуляции не моделируются, поэтому ветка биома — plains.
        let kind = offspring_kind(
            rand::random::<f64>(),
            "minecraft:plains",
            &v.kind,
            &partner_kind,
        );
        births.push(Birth {
            parent: id,
            partner: v.breed_partner,
            pos: v.pos,
            kind,
            bed,
        });
        v.breed_target = None;
        v.breed_partner = None;
        v.breed_until = 0;
    }

    /// Выполняет отложенные рождения: ребёнок с `Age:-24000`, кулдаун
    /// `6000` у обоих родителей (вне блокировки жителей).
    fn process_births(&self, births: Vec<Birth>) {
        for birth in births {
            let Some(child) = self.summon_trader(TraderKind::Villager, birth.pos, None) else {
                self.release_poi(birth.bed);
                continue;
            };
            {
                let mut villagers = self.sim().villagers.lock().unwrap();
                if let Some(c) = villagers.get_mut(&child) {
                    c.age = -24_000;
                    c.kind = birth.kind.clone();
                    c.profession = "minecraft:none".into();
                    c.level = 1;
                    c.xp = 0;
                    c.offers.clear();
                    c.home = Some(birth.bed);
                    c.sent_pos = play::quantize(birth.pos);
                }
                if let Some(p) = villagers.get_mut(&birth.parent) {
                    p.age = 6000;
                }
                if let Some(pid) = birth.partner
                    && let Some(p) = villagers.get_mut(&pid)
                {
                    p.age = 6000;
                }
            }
            self.claim_poi(birth.bed, child);
            self.hub.send(
                None,
                play::entity_meta(
                    self.ids.set_entity_data,
                    child,
                    &[(16, play::Meta::Bool(true))],
                ),
            );
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, child, 12));
        }
    }

    /// `LookAndFollowTradingPlayerSink`: пока открыто окно торговли, житель
    /// смотрит на игрока и подходит к нему (close 2).
    fn trading_follow_step(&self, v: &mut Villager, uuid: Uuid) -> Option<([f64; 3], f32)> {
        let player = self.live.lock().unwrap().get(&uuid).map(|l| l.pos)?;
        let cell = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let in_water = self.block(cell).is_some_and(|s| self.water_at(Some(s)));
        let now = self.game_time();
        if !trading_follow_allowed(
            crate::mobs::dist2(v.pos, player),
            in_water,
            was_hurt_recently(now, v.hurt_time),
        ) {
            // `LookAndFollowTradingPlayerSink.stop`: стереть WALK_TARGET
            // и LOOK_TARGET, чтобы житель не шёл по старой цели.
            if v.trading_follow {
                v.trading_follow = false;
                v.move_target = None;
                v.move_speed = 0.0;
                v.look_at = None;
            }
            return None;
        }
        v.trading_follow = true;
        v.look_at = Some(player);
        v.look_timer = 45;
        if let Some(target) = stop_point(v.pos, player, 2.0) {
            v.move_target = Some(target);
            if let Some(step) = self.walk_step(v, target, 0.5) {
                return Some(step);
            }
        }
        v.move_target = None;
        v.move_speed = 0.0;
        let yaw = look_yaw(v.pos, player);
        v.yaw = yaw;
        Some((v.pos, yaw))
    }

    /// `TradeWithVillager.tick` (idle/meet): ведёт `INTERACTION_TARGET`-жителя —
    /// сближение, слухи, еда/requestedItems и взгляд.
    fn trade_with_target(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        profiles: &[VillagerProfile],
        gossip: &mut Vec<(i32, i32)>,
    ) -> Option<([f64; 3], f32)> {
        let target = v.interaction_target?;
        let Some((other_id, _, pos)) = others
            .iter()
            .find(|(other, uuid, _)| *other != id && *uuid == target)
        else {
            v.interaction_target = None;
            return None;
        };
        // `BehaviorUtils.targetIsValid`: цель должна оставаться в
        // `NEAREST_VISIBLE_LIVING_ENTITIES` (бокс 16 + видимость).
        if !trade_target_visible(v.pos, *pos, self.has_line_of_sight(v.pos, *pos)) {
            v.interaction_target = None;
            return None;
        }
        // `TradeWithVillager.tick`: сплетни на `distanceToSqr <= 5.0`
        // (≈2.24 блока), иначе идём к партнёру (0.5, close 2).
        if crate::mobs::dist2(v.pos, *pos) > 5.0
            && let Some(step) = stop_point(v.pos, *pos, 2.0)
        {
            return self.walk_step(v, step, 0.5);
        }
        // `TradeWithVillager.tick`: смотреть друг на друга, обмениваться
        // слухами (`Villager.gossip`) и едой/requestedItems.
        gossip.push((id, *other_id));
        if let Some((_, profession, wants_food)) =
            profiles.iter().find(|(pid, _, _)| pid == other_id)
        {
            self.trade_step(v, *pos, profession, *wants_food);
        }
        let yaw = look_yaw(v.pos, *pos);
        v.yaw = yaw;
        Some((v.pos, yaw))
    }

    /// `SocializeAtBell`: раз в 100 тиков у колокола выбрать ближайшего
    /// жителя в 32 блоках, подойти и смотреть на него.
    fn socialize_step(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        profiles: &[VillagerProfile],
        gossip: &mut Vec<(i32, i32)>,
    ) -> Option<([f64; 3], f32)> {
        if v.interaction_target.is_some() {
            return self.trade_with_target(id, v, others, profiles, gossip);
        }
        let bell = v.meeting_point?;
        // `SocializeAtBell`: 1% за тик и колокол ближе 4 от центра блока.
        if !rand::random::<u32>().is_multiple_of(100) || !closer_to_center_than(v.pos, bell, 4.0) {
            return None;
        }
        let (_, uuid, pos) = others
            .iter()
            .filter(|(other, _, _)| *other != id)
            .filter(|(_, _, pos)| {
                // `SocializeAtBell`: `distanceToSqr <= 32.0` (≈5.66 блока).
                crate::mobs::dist2(v.pos, *pos) <= 32.0 && self.has_line_of_sight(v.pos, *pos)
            })
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, a.2).total_cmp(&crate::mobs::dist2(v.pos, b.2))
            })?;
        v.interaction_target = Some(*uuid);
        // `WALK_TARGET = new WalkTarget(new EntityTracker(target, false), 0.3, 1)`.
        if crate::mobs::dist2(v.pos, *pos) <= 1.0 {
            let yaw = look_yaw(v.pos, *pos);
            v.yaw = yaw;
            Some((v.pos, yaw))
        } else {
            self.walk_step(v, *pos, 0.3)
        }
    }

    /// `WalkNodeEvaluator`: клетка ног занята — можно подняться на один блок,
    /// если свободны клетка на уровне ног и над головой. Возвращает высоту
    /// ног после шага или `None`, если проход закрыт.
    fn step_up_y(feet: [i32; 3], blocked: impl Fn([i32; 3]) -> bool) -> Option<f64> {
        if !blocked(feet) {
            return Some(f64::from(feet[1]));
        }
        let up = [feet[0], feet[1] + 1, feet[2]];
        if blocked(up) || blocked([up[0], up[1] + 1, up[2]]) {
            return None;
        }
        Some(f64::from(feet[1] + 1))
    }

    /// `InteractWithDoor`: закрытую дверь/калитку можно открыть на пути.
    fn nav_blocked(&self, p: [i32; 3]) -> bool {
        if !self.walk_blocked(p) {
            return false;
        }
        self.block(p).is_some_and(|s| {
            let name = self.state_name(s);
            !(name.ends_with("_door") && !name.contains("iron"))
        })
    }

    /// `WalkNodeEvaluator.getBlockPathType`: клетка ног проходима, есть
    /// место над головой, нет опасного блока и есть опора (блок или вода).
    fn nav_passable(&self, p: [i32; 3]) -> bool {
        if self.nav_blocked(p) || self.nav_blocked([p[0], p[1] + 1, p[2]]) {
            return false;
        }
        if self.dangerous_block(p) || self.dangerous_block([p[0], p[1] - 1, p[2]]) {
            return false;
        }
        let below = [p[0], p[1] - 1, p[2]];
        self.walk_blocked(below)
            || self.block(below).is_some_and(|s| self.water_at(Some(s)))
            || self.block(p).is_some_and(|s| self.water_at(Some(s)))
    }

    /// Центр блока (`BlockPos.getCenter`): `(x + 0.5, y + 0.5, z + 0.5)`.
    fn poi_center([x, y, z]: [i32; 3]) -> [f64; 3] {
        [f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5]
    }

    /// Ближайшая проходимая клетка к цели: цель может указывать внутрь
    /// рабочего блока или кровати.
    fn nav_goal_near(&self, want: [i32; 3]) -> Option<[i32; 3]> {
        if self.nav_passable(want) {
            return Some(want);
        }
        for dy in [0, 1, -1, 2, -2] {
            for radius in 1_i32..=2 {
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx.abs().max(dz.abs()) != radius {
                            continue;
                        }
                        let p = [want[0] + dx, want[1] + dy, want[2] + dz];
                        if self.nav_passable(p) {
                            return Some(p);
                        }
                    }
                }
            }
        }
        None
    }

    /// Жидкость состояния блока: вода/лава (как `state_fluid`).
    pub(super) fn fluid_kind(&self, p: [i32; 3]) -> Option<crate::fluids::Kind> {
        self.block(p)
            .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
            .map(|f| f.kind)
    }

    /// `Entity.getFluidHeight`: высота жидкости над ногами до поверхности.
    fn fluid_height(&self, pos: [f64; 3], kind: crate::fluids::Kind) -> f64 {
        let x = pos[0].floor() as i32;
        let z = pos[2].floor() as i32;
        let feet = pos[1].floor() as i32;
        if self.fluid_kind([x, feet, z]) != Some(kind) {
            return 0.0;
        }
        let mut top = feet + 1;
        while self.fluid_kind([x, top, z]) == Some(kind) {
            top += 1;
        }
        f64::from(top) - pos[1]
    }

    /// Поверхность жидкости, в которой (или на которой) стоят ноги: верх
    /// колонки воды/лавы. `None` — ноги не касаются жидкости.
    fn fluid_surface(&self, pos: [f64; 3]) -> Option<f64> {
        let x = pos[0].floor() as i32;
        let z = pos[2].floor() as i32;
        let feet = pos[1].floor() as i32;
        let (kind, start) = match self.fluid_kind([x, feet, z]) {
            Some(kind) => (kind, feet),
            None => (self.fluid_kind([x, feet - 1, z])?, feet - 1),
        };
        let mut top = start + 1;
        while self.fluid_kind([x, top, z]) == Some(kind) {
            top += 1;
        }
        Some(f64::from(top))
    }

    /// `Swim` (core-пакет, приоритет 0): в воде глубже 0.4 блока или в лаве
    /// с шансом 0.8 за тик — `JumpControl.jump()`, то есть +0.04 по Y
    /// (`jumpInLiquid`), но не выше поверхности. Возвращает true, если
    /// позиция изменилась.
    fn swim_step(&self, v: &mut Villager) -> bool {
        let feet = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let Some(kind) = self.fluid_kind(feet) else {
            return false;
        };
        let in_lava = kind == crate::fluids::Kind::Lava;
        if !swim_gate(self.fluid_height(v.pos, kind), in_lava) {
            return false;
        }
        if !swim_should_jump(rand::random()) {
            return false;
        }
        let Some(surface) = self.fluid_surface(v.pos) else {
            return false;
        };
        let y = swim_impulse(v.pos[1], surface);
        let moved = y > v.pos[1];
        v.pos[1] = y;
        moved
    }

    /// `LivingEntity.travel` по вертикали: без опоры под ногами житель падает.
    ///
    /// Опору даёт клетка под центром: ходьба считает ноги так же. В жидкости
    /// высоту задаёт [`Self::swim_step`], в прыжке на кровати — сам прыжок.
    fn fall_step(&self, v: &mut Villager, weightless: bool) -> Fell {
        let mut fell = Fell::default();
        if weightless || v.jump_phase > 0 || self.fluid_surface(v.pos).is_some() {
            (v.fall_speed, v.fallen) = (0.0, 0.0);
            return fell;
        }
        let (x, z) = (v.pos[0].floor() as i32, v.pos[2].floor() as i32);
        // Ноги ровно на грани стоят на клетке ниже неё. Невыданный чанк — опора.
        let support = |y: f64| {
            let cell = [x, (y - 1e-6).floor() as i32, z];
            (self.block(cell).is_none() || self.walk_blocked(cell)).then_some(cell[1] + 1)
        };
        if support(v.pos[1]).is_none() {
            v.fall_speed = (v.fall_speed + 0.08) * 0.98;
            let to = v.pos[1] - v.fall_speed;
            // Клетки по пути: за тик на большой скорости можно пролететь несколько.
            let mut y = v.pos[1].ceil() - 1.0;
            let mut land = None;
            while y > to && land.is_none() {
                land = support(y).map(f64::from);
                y -= 1.0;
            }
            let land = land.or_else(|| support(to).map(f64::from).filter(|top| *top >= to));
            let next = land.unwrap_or(to).min(v.pos[1]);
            v.fallen += v.pos[1] - next;
            v.pos[1] = next;
            v.airborne = land.is_none();
            fell.moved = true;
            if land.is_none() {
                return fell;
            }
        }
        if v.fallen > 0.0 {
            let damage = crate::mobs::fall_damage(v.fallen, 3.0);
            fell.damage = (damage > 0.0).then_some(damage);
        }
        (v.fall_speed, v.fallen) = (0.0, 0.0);
        fell
    }

    /// `PathNavigation`: строит A*-путь к цели и ведёт жителя по узлам.
    /// Прямой шаг остаётся запасным, если путь не найден.
    ///
    /// `modifier` — множитель поведения (`speedModifier`), а не блоки за тик.
    fn walk_step(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        modifier: f64,
    ) -> Option<([f64; 3], f32)> {
        let speed = walk_blocks(v.trader, modifier);
        let dx = target[0] - v.pos[0];
        let dz = target[2] - v.pos[2];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < ARRIVED {
            v.move_target = None;
            v.move_speed = 0.0;
            v.path_from = None;
            v.path_to = None;
            v.nav_path.clear();
            v.nav_goal = None;
            return None;
        }
        let goal = [
            target[0].floor() as i32,
            target[1].floor() as i32,
            target[2].floor() as i32,
        ];
        let now = self.game_time();
        let from = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        // Телепорт/сон могли унести жителя далеко от первого узла.
        let path_near = v.nav_path.first().is_none_or(|n| {
            (n[0] - from[0]).abs() <= 2
                && (n[1] - from[1]).abs() <= 2
                && (n[2] - from[2]).abs() <= 2
        });
        if v.nav_goal != Some(goal) || !path_near || (v.nav_path.is_empty() && now >= v.nav_repath)
        {
            v.nav_goal = Some(goal);
            v.nav_repath = now + 200;
            v.nav_path = self
                .nav_goal_near(goal)
                .and_then(|to| find_path(from, to, |p| self.nav_passable(p)))
                .unwrap_or_default();
        }
        // Узел считается достигнутым чуть раньше прямого шага (0.8), иначе
        // `walk_step_direct` сбросил бы `move_target` на промежуточной точке.
        while let Some(&node) = v.nav_path.first() {
            let ox = f64::from(node[0]) + 0.5 - v.pos[0];
            let oz = f64::from(node[2]) + 0.5 - v.pos[2];
            if ox * ox + oz * oz < 0.9 * 0.9 && (v.pos[1] - f64::from(node[1])).abs() < 1.2 {
                v.nav_path.remove(0);
            } else {
                break;
            }
        }
        if let Some(&node) = v.nav_path.first() {
            let step = [
                f64::from(node[0]) + 0.5,
                f64::from(node[1]),
                f64::from(node[2]) + 0.5,
            ];
            let out = self.walk_step_direct(v, step, speed, ARRIVED);
            if out.is_none() {
                // Путь устарел (дверь/блок/динамическая преграда) —
                // перестроим чуть позже, не каждый тик.
                v.nav_path.clear();
                v.nav_goal = Some(goal);
                v.nav_repath = now + 20;
            }
            return out;
        }
        let out = self.walk_step_direct(v, target, speed, ARRIVED);
        if out.is_none() {
            v.nav_goal = Some(goal);
            v.nav_repath = now + 200;
        }
        out
    }

    /// Шаг к точке по прямой с проверкой коллизий и открыванием дверей.
    fn walk_step_direct(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        speed: f64,
        arrived: f64,
    ) -> Option<([f64; 3], f32)> {
        let dx = target[0] - v.pos[0];
        let dz = target[2] - v.pos[2];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < arrived {
            v.move_target = None;
            v.move_speed = 0.0;
            v.path_from = None;
            v.path_to = None;
            return None;
        }
        let step = speed.min(dist);
        let nx = v.pos[0] + dx / dist * step;
        let nz = v.pos[2] + dz / dist * step;
        let feet_y = v.pos[1].floor() as i32;
        let here = [v.pos[0].floor() as i32, feet_y, v.pos[2].floor() as i32];
        let feet = [nx.floor() as i32, feet_y, nz.floor() as i32];
        v.path_from = Some(here);
        v.path_to = Some(feet);
        self.open_door_on_path(v, here);
        if feet != here {
            self.open_door_on_path(v, feet);
        }
        let stepped_y = Self::step_up_y(feet, |p| self.walk_blocked(p))?;
        let stand = [feet[0], stepped_y.floor() as i32, feet[2]];
        // `WalkNodeEvaluator`: опасные блоки (огонь/лава/магма/кактус…) не
        // проходятся, иначе житель сгорит при прогулке.
        if self.dangerous_block(stand) || self.dangerous_block([stand[0], stand[1] - 1, stand[2]]) {
            return None;
        }
        let yaw = look_yaw(v.pos, target);
        v.pos[0] = nx;
        v.pos[2] = nz;
        if stepped_y > v.pos[1] {
            // Подъём на блок: ноги сразу на его верхней грани.
            v.pos[1] = stepped_y;
        } else if let Some(surface) = self.fluid_surface(v.pos) {
            // В жидкости вертикаль задаёт плавучесть (`Swim`), а не Y узла
            // пути: иначе житель шёл бы по дну водоёма. На суше вниз ведёт
            // только падение, см. [`Self::fall_step`].
            v.pos[1] += (target[1].max(surface) - v.pos[1]).clamp(-0.2, 0.2);
        }
        v.yaw = yaw;
        v.airborne = false;
        Some((v.pos, yaw))
    }

    /// `Villager` + `AcquirePoi`/`WorkAtPoi`: профессия по рабочему блоку.
    ///
    /// Безработный занимает ближайшую свободную точку в 48 блоках и
    /// получает её профессию; если блок исчез или сменился, профессия
    /// сбрасывается в `none`, а место освобождается. Возвращает данные для
    /// `DATA_VILLAGER_DATA`, если профессия/уровень изменились.
    fn update_villager_job(
        &self,
        id: i32,
        v: &mut Villager,
    ) -> Option<(i32, String, &'static str)> {
        if v.trader != TraderKind::Villager {
            return None;
        }
        // `AcquirePoi(..., requiresFreeTicket = true)`: младенец работу не берёт.
        if !acquire_poi_allowed(true, v.age < 0) {
            return None;
        }
        if v.job_site.is_some() {
            // `ValidateNearbyPoi(JOB_SITE)` выполняется каждый тик в тике
            // жителя; здесь только «уже трудоустроен — не ищем».
            return None;
        }
        let now = self.game_time();
        // `GoToPotentialJobSite`: 1200 тиков на дорогу, `stop` освобождает POI.
        if let Some(site) = v.potential_job_site {
            let dist = crate::mobs::dist2(v.pos, Self::poi_center(site));
            let kind = self.block(site).and_then(|s| self.poi_kind(s));
            // `ValidateNearbyPoi(POTENTIAL_JOB_SITE)`: только ближе 16; при
            // исчезновении POI память стирается без `release` (claim снимает
            // `note_poi` при изменении блока).
            if dist < 16.0 * 16.0 && kind.is_none() {
                v.potential_job_site = None;
                v.potential_job_since = 0;
                return None;
            }
            // `GoToPotentialJobSite.stop` по таймауту: `PoiManager.release` +
            // `eraseMemory`.
            if potential_job_expired(v.potential_job_since, now) {
                self.release_poi(site);
                v.potential_job_site = None;
                v.potential_job_since = 0;
                return None;
            }
            // `AssignProfessionFromJobSite`: `closerToCenterThan(position, 2.0)`
            // (core-пакет, без привязки к активности).
            if let Some(kind) = kind
                && closer_to_center_than(v.pos, site, 2.0)
            {
                self.claim_poi(site, id);
                v.job_site = Some(site);
                v.potential_job_site = None;
                v.potential_job_since = 0;
                v.failed_job_pois.clear();
                // `AssignProfessionFromJobSite`: entity event 14.
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
                if should_assign_profession(&v.profession) {
                    return Some((id, kind.to_owned(), "EMPLOYED"));
                }
                return None;
            }
            // `GoToPotentialJobSite.checkExtraStartConditions`: старт только
            // в IDLE/WORK/PLAY (`since = 0` — поведение ещё не стартовало).
            if v.potential_job_since == 0 {
                if !potential_job_walk_allowed(v.activity) {
                    return None;
                }
                v.potential_job_since = now;
            }
            // `tick`: `setWalkAndLookTargetMemories(villager, pos, 0.5, 1)`.
            self.walk_to_potential_job(v, site);
            return None;
        }
        let types = if v.profession == "minecraft:none" {
            poi::job_types()
        } else {
            poi::query(&self.poi_tags, &v.profession)?
        };
        let origin = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        v.failed_job_pois.retain(|_, retry| retry.still_valid(now));
        let mut checked = 0;
        // `findNearestPoiPositions` принимает posPredicate: точки с активным
        // `JitteredLinearRetry` не попадают в пятёрку кандидатов.
        for site in self.free_poi_candidates(&types, origin, 48, |site| {
            v.failed_job_pois
                .get(&site)
                .is_some_and(|retry| !retry.should_retry(now))
        }) {
            // `JitteredLinearRetry.shouldRetry` + `markAttempt`.
            if let Some(retry) = v.failed_job_pois.get_mut(&site) {
                if !retry.should_retry(now) {
                    continue;
                }
                retry.mark_attempt(now);
            }
            let Some(kind) = self.block(site).and_then(|s| self.poi_kind(s)) else {
                continue;
            };
            if v.profession != "minecraft:none" && kind != v.profession {
                continue;
            }
            // `findPathToPois` + `Path.canReach`: точка должна быть
            // достижима, иначе кэшируем её и пробуем следующую.
            let target = self.stand_near(site, v.pos);
            let reachable = target.is_some_and(|t| {
                find_path(
                    origin,
                    [
                        t[0].floor() as i32,
                        t[1].floor() as i32,
                        t[2].floor() as i32,
                    ],
                    |p| self.nav_passable(p),
                )
                .is_some()
            });
            if !reachable {
                v.failed_job_pois.insert(site, JobRetry::new(now));
                checked += 1;
                if checked >= 5 {
                    break;
                }
                continue;
            }
            self.claim_poi(site, id);
            v.potential_job_site = Some(site);
            // `AcquirePoi`: после удачного `take` карта retry очищается.
            v.failed_job_pois.clear();
            // `AcquirePoi` только запоминает точку; `GoToPotentialJobSite`
            // стартует в IDLE/WORK/PLAY (`since = 0` — ещё не стартовало).
            v.potential_job_since = 0;
            if potential_job_walk_allowed(v.activity) {
                v.potential_job_since = now;
                self.walk_to_potential_job(v, site);
            }
            return None;
        }
        None
    }

    fn villager_type_id(&self, name: &str) -> i32 {
        self.survival.villager_types.get(name).copied().unwrap_or(0)
    }

    /// `WanderingTrader.updateTrades`: `WANDERING_TRADER_BUYING`,
    /// `WANDERING_TRADER_UNCOMMON`, `WANDERING_TRADER_COMMON` из данных
    /// (2/2/5 сделок, без повторов внутри набора).
    fn wandering_offers(&self, kind: &str, origin: [f64; 3]) -> Vec<Offer> {
        let mut out = Vec::new();
        for id in [
            "wandering_trader/buying",
            "wandering_trader/uncommon",
            "wandering_trader/common",
        ] {
            if let Some(set) = self.survival.trades.named_set(id) {
                out.extend(self.offers_from_set(set, kind, origin));
            }
        }
        out
    }

    fn villager_named(&self, trader: TraderKind, kind: &str, profession: &str) -> String {
        if trader == TraderKind::Wandering {
            return "entity.minecraft.wandering_trader".into();
        }
        let short = |n: &str| n.trim_start_matches("minecraft:").to_owned();
        if profession == "minecraft:none" {
            return format!("entity.minecraft.villager.{}", short(kind));
        }
        format!("entity.minecraft.villager.{}", short(profession))
    }

    /// `/summon minecraft:villager <pos> <nbt>`.
    pub(super) fn summon_villager(&self, pos: [f64; 3], nbt: Option<&Compound>) -> Option<i32> {
        self.summon_trader(TraderKind::Villager, pos, nbt)
    }

    /// `/summon minecraft:wandering_trader <pos> <nbt>`.
    pub(super) fn summon_wandering_trader(
        &self,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        self.summon_trader(TraderKind::Wandering, pos, nbt)
    }

    fn summon_trader(
        &self,
        trader: TraderKind,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        let mut v = Villager {
            pos,
            yaw: 0.0,
            uuid: Uuid::from_u128(rand::random()),
            trader,
            kind: "minecraft:plains".into(),
            profession: if trader == TraderKind::Wandering {
                "minecraft:wandering_trader".into()
            } else {
                "minecraft:farmer".into()
            },
            level: 1,
            xp: 0,
            offers: Vec::new(),
            despawn_delay: 0,
            wander_target: None,
            last_restock: 0,
            restocks_today: 0,
            last_restock_check_day: 0,
            restock_due: false,
            gift_timer: 600,
            gift_wait: None,
            gossips: BTreeMap::new(),
            last_gossip_decay: 0,
            last_traded_player: None,
            health: 20.0,
            effects: Vec::new(),
            activity: Activity::Idle,
            home: None,
            move_target: None,
            move_speed: 0.0,
            move_close: 1,
            path_cooldown: 0,
            walk_deadline: 0,
            walk_target_cell: None,
            sent_pos: play::quantize(pos),
            no_ai: false,
            wander_timer: 0,
            last_home_check: 0,
            sleeping: None,
            pose: 0,
            sleep_cooldown: 0,
            doors_to_close: Vec::new(),
            meeting_point: None,
            interaction_target: None,
            last_gossip_time: 0,
            last_hurt_at: None,
            last_hurt_entity: None,
            hurt_time: 0,
            hurt_by: false,
            hurt_entity: None,
            hurt_from: None,
            nearest_hostile: None,
            hurt_scan_at: 0,
            hostile_scan_at: 0,
            panicking: false,
            age: 0,
            tick_count: 0,
            food_level: 0,
            tag_target: None,
            raid_phase: RaidPhase::None,
            hiding_place: None,
            nearest_bed: None,
            jump_left: 0,
            jump_cooldown: 0,
            jump_phase: 0,
            jump_base_y: 0.0,
            jump_target: None,
            jump_reach: 0,
            last_bed_check: 0,
            airborne: false,
            fall_speed: 0.0,
            fallen: 0.0,
            farm_target: None,
            farm_cooldown: 0,
            last_bonemeal: 0,
            cat_target: None,
            cat_timer: 0,
            work_goal: WorkGoal::WorkAtPoi,
            idle_goal: IdleGoal::Stroll,
            meet_goal: MeetGoal::Socialize,
            rest_goal: RestGoal::DoNothing,
            work_active: false,
            work_cooldown: 0,
            last_worked_at: 0,
            pickup_target: None,
            stroll_cooldown: 0,
            farm_valid: Vec::new(),
            farm_deadline: 0,
            bonemeal_holding: false,
            branch_timer: 0,
            look_at: None,
            look_timer: 0,
            player_target: None,
            goal_timer: 0,
            breed_target: None,
            breed_partner: None,
            breed_until: 0,
            courted: None,
            door_node: None,
            door_cooldown: 0,
            inventory: [None; 8],
            show_player: None,
            show_end: 0,
            show_items: Vec::new(),
            show_index: 0,
            show_cycle: 0,
            show_timer: 0,
            show_sent: None,
            show_held: None,
            ambient_timer: 0,
            trading_player: None,
            trading_follow: false,
            last_slept: 0,
            last_woken: 0,
            golem_seen: 0,
            path_from: None,
            path_to: None,
            nav_path: Vec::new(),
            nav_goal: None,
            nav_repath: 0,
            cant_reach_target: None,
            cant_reach_since: 0,
            last_zombie_hit: 0,
            bell_hide_until: 0,
            hide_counter: 0,
            celebrate_until: 0,
            last_home_scan: 0,
            failed_homes: std::collections::HashMap::new(),
            job_site: None,
            potential_job_site: None,
            potential_job_since: 0,
            last_job_check: 0,
            failed_job_pois: std::collections::HashMap::new(),
            custom_name: None,
            persistent: trader == TraderKind::Villager,
        };
        if let Some(nbt) = nbt {
            apply_villager_nbt(&mut v, nbt, |n| self.item_id(n), |i| self.max_stack(i));
        }
        if v.profession == "minecraft:none" {
            v.offers.clear();
        } else if v.offers.is_empty() {
            v.offers = self.offers_for(&v.profession, v.level, &v.kind, v.pos);
        }
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().villagers.lock().unwrap().insert(id, v.clone());
        self.note_native(id, v.uuid);
        self.mark_work();
        self.sim().entity_new.lock().unwrap().insert((
            (v.pos[0].floor() as i32) >> 4,
            (v.pos[2].floor() as i32) >> 4,
        ));
        self.hub.spawn_tracked(
            Tracked {
                id,
                pos: v.pos,
                range: self.tracking_range(self.type_of(v.trader)?),
            },
            self.villager_packets(id, &v).unwrap_or_default(),
        );
        Some(id)
    }

    fn villager_packets(&self, id: i32, v: &Villager) -> Option<Vec<Vec<u8>>> {
        let mut out = vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            v.uuid,
            self.type_of(v.trader)?,
            v.pos,
            [0.0; 3],
            v.yaw,
            0.0,
            0,
        )];
        if v.trader == TraderKind::Villager {
            // `Villager.DATA_VILLAGER_DATA` (индекс 19) и
            // `DATA_VILLAGER_DATA_FINALIZED` (20).
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    // Флаг ребёнка первым: клиентские сенсоры читают его
                    // раньше остальных метаданных.
                    (16, play::Meta::Bool(v.age < 0)),
                    (
                        19,
                        play::Meta::VillagerData {
                            kind: self.villager_type_id(&v.kind),
                            profession: self.profession_id(&v.profession),
                            level: v.level,
                        },
                    ),
                    (20, play::Meta::Bool(true)),
                ],
            ));
        } else {
            // `AbstractVillager.DATA_UNHAPPY_COUNTER` (18).
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[(18, play::Meta::Int(0))],
            ));
        }
        Some(out)
    }

    /// Тик загруженных жителей: спавн, исчезновение торговца и пополнение
    /// запасов у рабочего блока (`WorkAtPoi` + `Villager.shouldRestock`).
    /// `WanderingTraderSpawner.tick`: раз в 1200 тиков уменьшает задержку,
    /// затем с шансом `spawnChance` пытается поставить торговца и двух лам.
    /// Работает только в Верхнем мире и при включённом
    /// `spawn_wandering_traders`.
    fn tick_wandering_trader_spawner(&self) {
        if self.active_dim() != Dimension::Overworld || !self.vars.flag("spawn_wandering_traders") {
            return;
        }
        let path = self
            .world_dir
            .as_ref()
            .map(|d| d.join("data").join("wandering_trader.json"));
        let chance = {
            let mut st = WANDER_SPAWN.lock().unwrap();
            if !st.loaded || st.world != path {
                let saved = path
                    .as_ref()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|s| serde_json::from_str::<WanderSave>(&s).ok())
                    .unwrap_or(WanderSave {
                        spawn_delay: 24000,
                        spawn_chance: 25,
                    });
                st.loaded = true;
                st.world.clone_from(&path);
                st.tick_delay = 1200;
                st.spawn_delay = if saved.spawn_delay > 0 {
                    saved.spawn_delay
                } else {
                    24000
                };
                st.spawn_chance = if (25..=75).contains(&saved.spawn_chance) {
                    saved.spawn_chance
                } else {
                    25
                };
            }
            let Some(chance) = wander_check(&mut st) else {
                return;
            };
            save_wander(path.as_ref(), st.spawn_delay, st.spawn_chance);
            chance
        };
        if rand::random::<u32>() % 100 > chance as u32 {
            return;
        }
        if self.spawn_wandering_trader_caravan() {
            let mut st = WANDER_SPAWN.lock().unwrap();
            st.spawn_chance = 25;
            save_wander(path.as_ref(), st.spawn_delay, st.spawn_chance);
        }
    }

    /// `WanderingTraderSpawner.spawn`: случайный игрок, бросок 1/10, точка
    /// встречи в 48 блоках (иначе позиция игрока), торговец и две ламы на
    /// поводке. `true` — попытка удалась (в том числе без игроков).
    fn spawn_wandering_trader_caravan(&self) -> bool {
        let player = {
            let players = self.hub.players.lock().unwrap();
            if players.is_empty() {
                return true;
            }
            let values: Vec<[f64; 3]> = players.values().map(|p| p.pos).collect();
            values[rand::random::<usize>() % values.len()]
        };
        if !rand::random::<u32>().is_multiple_of(10) {
            return false;
        }
        let player_block = [
            player[0].floor() as i32,
            player[1].floor() as i32,
            player[2].floor() as i32,
        ];
        let base = self.meeting_point_near(player).unwrap_or(player_block);
        let Some(pos) = self.find_wandering_spawn_near(base, 48) else {
            return false;
        };
        let Some(id) = self.summon_wandering_trader(pos, None) else {
            return false;
        };
        let uuid = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            v.despawn_delay = 48000;
            v.wander_target = Some(base);
            v.uuid
        };
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        for _ in 0..2 {
            let Some(llama_pos) = self.find_wandering_spawn_near(base, 4) else {
                continue;
            };
            let _ = self.spawn_mob_with(
                crate::mobs::Species::TraderLlama,
                llama_pos,
                0.0,
                false,
                Some("EVENT"),
                |m| {
                    m.leash = Some(crate::leash::Leash::to(crate::leash::LeashHolder::Entity(
                        uuid,
                    )));
                },
            );
        }
        true
    }

    /// `WanderingTraderSpawner.findSpawnPositionNear`: до 10 попыток в
    /// радиусе `radius` по heightmap, проверка опоры, места и биома.
    fn find_wandering_spawn_near(&self, base: [i32; 3], radius: i32) -> Option<[f64; 3]> {
        for _ in 0..10 {
            let x = base[0] + rand::random::<i32>().rem_euclid(radius * 2) - radius;
            let z = base[2] + rand::random::<i32>().rem_euclid(radius * 2) - radius;
            let y = self.heightmap_top(x, z);
            if !self.wandering_spawn_ok([x, y, z]) {
                continue;
            }
            return Some([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]);
        }
        None
    }

    /// `SpawnPlacementTypes.ON_GROUND` + `hasEnoughSpace` + тег биома
    /// `#minecraft:without_wandering_trader_spawns`.
    fn wandering_spawn_ok(&self, p: [i32; 3]) -> bool {
        let solid = self
            .block([p[0], p[1] - 1, p[2]])
            .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID));
        if !solid || self.motion_blocking(p) || self.motion_blocking([p[0], p[1] + 1, p[2]]) {
            return false;
        }
        if let Some(names) = self
            .survival
            .biome_tags
            .get("minecraft:without_wandering_trader_spawns")
            && self
                .biome_name_at(p)
                .is_some_and(|b| names.contains(b.as_str()))
        {
            return false;
        }
        true
    }

    pub(super) fn tick_villagers(&self) {
        self.tick_wandering_trader_spawner();
        let loaded = std::mem::take(&mut *self.sim().villagers_loaded.lock().unwrap());
        for v in loaded {
            let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
            let packets = self.villager_packets(id, &v).unwrap_or_default();
            let tracked = Tracked {
                id,
                pos: v.pos,
                range: self.tracking_range(self.type_of(v.trader).unwrap_or(0)),
            };
            let (uuid, named) = (v.uuid, v.custom_name.is_some());
            self.sim().villagers.lock().unwrap().insert(id, v);
            self.hub.spawn_tracked(tracked, packets);
            self.note_spawned(id, uuid, named);
            self.mark_work();
        }
        if self.sim().villagers.lock().unwrap().is_empty() {
            return;
        }
        let now = self.game_time();
        // `PoiCompetitorScan` и `YieldJobSite` — OneShot core-пакета, то есть
        // проверяются каждый тик, а не раз в 20.
        self.resolve_poi_competitions();
        self.yield_potential_jobsites();
        let day = self.day_time.load(Ordering::Relaxed);
        let mut moves: Vec<VillagerMove> = Vec::new();
        let ids: Vec<i32> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        // Сенсор `NEAREST_VISIBLE_LIVING_ENTITIES` (упрощённо — без
        // проверки линии видимости): снимок жителей на этот тик.
        let others: Vec<VillagerRef> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, v)| (id, v.uuid.as_u128(), v.pos))
            .collect();
        let babies: Vec<(i32, u128, [f64; 3], Option<u128>)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, v)| v.age < 0)
            .map(|(&id, v)| (id, v.uuid.as_u128(), v.pos, v.tag_target))
            .collect();
        let breedable: Vec<(i32, bool, String)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, v)| (id, self.can_breed(v), v.kind.clone()))
            .collect();
        let profiles: Vec<VillagerProfile> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, v)| (id, v.profession.clone(), self.wants_more_food(v)))
            .collect();
        // `VillagerHostilesSensor`: только монстры из таблицы типов и со
        // своей дальностью. Позиции живых сущностей нужны ещё и для
        // `HURT_BY_ENTITY` (память живёт, пока обидчик жив).
        let mobs = self.sim().mobs.lock().unwrap();
        let threats: Vec<(crate::mobs::Species, [f64; 3])> = mobs
            .values()
            .filter(|e| e.mob.alive() && e.mob.species.is_monster())
            .map(|e| (e.mob.species, e.mob.pos))
            .collect();
        let mut entity_pos: std::collections::HashMap<u128, [f64; 3]> = mobs
            .values()
            .filter(|e| e.mob.alive())
            .map(|e| (e.mob.uuid, e.mob.pos))
            .collect();
        drop(mobs);
        for (uuid, player) in self.live.lock().unwrap().iter() {
            entity_pos.insert(uuid.as_u128(), player.pos);
        }
        let zombies: Vec<(Uuid, [f64; 3], crate::mobs::Species, f32)> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| {
                e.mob.alive()
                    && matches!(
                        e.mob.species,
                        crate::mobs::Species::Zombie
                            | crate::mobs::Species::Drowned
                            | crate::mobs::Species::ZombieVillager
                    )
            })
            .map(|e| {
                (
                    Uuid::from_u128(e.mob.uuid),
                    e.mob.pos,
                    e.mob.species,
                    e.mob.species.attack_damage(),
                )
            })
            .collect();
        let cats: Vec<[f64; 3]> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.alive() && e.mob.species == crate::mobs::Species::Cat)
            .map(|e| e.mob.pos)
            .collect();
        let look_targets: Vec<([f64; 3], crate::mobs::Category)> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter_map(|e| {
                if !e.mob.alive() || e.mob.species == crate::mobs::Species::Cat {
                    return None;
                }
                let category = e.mob.species.category();
                (look_category_weight(category) > 0).then_some((e.mob.pos, category))
            })
            .collect();
        let golems: Vec<[f64; 3]> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.alive() && e.mob.species == crate::mobs::Species::IronGolem)
            .map(|e| e.mob.pos)
            .collect();
        // Жители видят игроков своего мира, но не зрителей.
        let dim = self.active_dim();
        let visible: std::collections::HashSet<Uuid> = self
            .hub
            .players
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| p.collects && p.dimension == dim)
            .map(|(uuid, _)| *uuid)
            .collect();
        let players: Vec<(Uuid, [f64; 3], Option<Stack>)> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .filter(|(uuid, _)| visible.contains(uuid))
            .map(|(uuid, l)| (*uuid, l.pos, l.slots[36 + l.selected.min(8)]))
            .collect();
        let paths: Vec<VillagerPath> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, v)| Some((id, v.pos, v.path_from?, v.path_to?)))
            .collect();
        let mut births: Vec<Birth> = Vec::new();
        let mut later: Vec<Later> = Vec::new();
        // `Entity.isNoGravity`: флаг общий для всех сущностей и живёт в реестре.
        let weightless = self.weightless(&ids);
        let mut gossip: Vec<(i32, i32)> = Vec::new();
        let mut gone = Vec::new();
        let mut jobs: Vec<(i32, String, &'static str)> = Vec::new();
        let hero_id = self
            .survival
            .effects
            .get("minecraft:hero_of_the_village")
            .copied();
        let heroes: Vec<Uuid> = match hero_id {
            Some(id) => self
                .live
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, l)| l.effects.iter().any(|e| e.id == id))
                .map(|(uuid, _)| *uuid)
                .collect(),
            None => Vec::new(),
        };
        let mut gifts: Vec<([f64; 3], [f64; 3], String, bool)> = Vec::new();
        let mut golem_checks: Vec<(i32, usize)> = Vec::new();
        let mut falls: Vec<(i32, f32)> = Vec::new();
        let mut zombie_hits: Vec<(i32, f32, Uuid, crate::mobs::Species, [f64; 3])> = Vec::new();
        // `Villager.customServerAiStep`: event 14 после `broadcastEntityEvent`.
        let mut trade_events: Vec<i32> = Vec::new();
        for id in ids {
            let mut villagers = self.sim().villagers.lock().unwrap();
            // `ValidateNearbyPoi.bedIsOccupiedByVillager`: AABB любого жителя
            // против единичного куба блока кровати.
            let villager_pos: Vec<[f64; 3]> = villagers.values().map(|o| o.pos).collect();
            let Some(v) = villagers.get_mut(&id) else {
                continue;
            };
            // `Entity.baseTick`: `tickCount++` (UseBonemeal-гейт `% 10`).
            v.tick_count += 1;
            // `HurtBySensor`/`VillagerHostilesSensor`: независимые сканы раз
            // в 20 тиков со случайным первым сдвигом 0..19.
            if !v.no_ai {
                if v.hurt_scan_at == 0 {
                    v.hurt_scan_at = now + i64::from(rand::random::<u32>() % 20);
                }
                if now >= v.hurt_scan_at {
                    v.hurt_scan_at = now + 20;
                    v.hurt_by = hurt_by_present(now, v.last_hurt_at);
                    if v.hurt_by
                        && let Some(uuid) = v.last_hurt_entity
                        && entity_pos.contains_key(&uuid)
                    {
                        v.hurt_entity = Some(uuid);
                    }
                    if let Some(uuid) = v.hurt_entity {
                        match entity_pos.get(&uuid) {
                            Some(&pos) => v.hurt_from = Some(pos),
                            None => {
                                v.hurt_entity = None;
                                v.hurt_from = None;
                            }
                        }
                    }
                }
                if v.hostile_scan_at == 0 {
                    v.hostile_scan_at = now + i64::from(rand::random::<u32>() % 20);
                }
                if now >= v.hostile_scan_at {
                    v.hostile_scan_at = now + 20;
                    v.nearest_hostile =
                        nearest_hostile(v.pos, &threats, |p| self.has_line_of_sight(v.pos, p));
                }
            }
            if v.despawn_delay > 0 {
                v.despawn_delay -= 1;
                if v.despawn_delay == 0 {
                    gone.push(id);
                    continue;
                }
            }
            // `Zombie` атакует ближайшего жителя раз в 20 тиков; удар может
            // закончиться обращением (`Villager.die`).
            if v.health > 0.0
                && now >= v.last_zombie_hit + 20
                && let Some((uuid, pos, species, attack)) = zombies
                    .iter()
                    .filter(|(_, pos, _, _)| {
                        crate::mobs::dist2(v.pos, *pos) <= 1.5 * 1.5
                            && self.has_line_of_sight(v.pos, *pos)
                    })
                    .min_by(|a, b| {
                        crate::mobs::dist2(v.pos, a.1).total_cmp(&crate::mobs::dist2(v.pos, b.1))
                    })
            {
                let damage = crate::survival::mob_damage_for(self.difficulty(), *attack);
                if damage > 0.0 {
                    v.last_zombie_hit = now;
                    zombie_hits.push((id, damage, *uuid, *species, *pos));
                }
            }
            if v.trader == TraderKind::Villager && !v.no_ai {
                if v.potential_job_site.is_some() {
                    // `GoToPotentialJobSite` и `AssignProfessionFromJobSite` — каждый тик.
                    if let Some(change) = self.update_villager_job(id, v) {
                        jobs.push(change);
                    }
                } else if v.last_job_check == 0 {
                    // `AcquirePoi`: первый скан откладывается на 0..19 тиков.
                    v.last_job_check = first_poi_scan(now, rand::random());
                } else if now >= v.last_job_check {
                    v.last_job_check = next_poi_scan(now, rand::random());
                    if let Some(change) = self.update_villager_job(id, v) {
                        jobs.push(change);
                    }
                }
            }
            if v.health > 0.0 {
                // `LivingEntity.tickEffects`.
                self.tick_villager_effects(v);
            }
            if v.health > 0.0 && self.vars.flag("mob_griefing") {
                // `Mob.aiStep`: подбор предметов в `ITEM_PICKUP_REACH`.
                self.auto_pickup(v);
            }
            v.maybe_decay_gossip(now);
            // `Villager.customServerAiStep`: `lastTradedPlayer` -> TRADE (+2)
            // и `broadcastEntityEvent(14)`, затем сброс.
            if let Some(p) = v.last_traded_player.take() {
                v.add_gossip(p.as_u128(), GossipType::Trading, 2);
                trade_events.push(id);
            }
            // `Mob.baseTick`: `random(1000) < ambientSoundTime++`;
            // `Villager.getAmbientSound` — ничего во сне,
            // `entity.villager.trade` при торговле, иначе ambient.
            if v.health > 0.0 {
                let roll = i32::try_from(rand::random::<u32>() % 1000).unwrap_or(0);
                if roll < v.ambient_timer {
                    v.ambient_timer = -80;
                    if v.sleeping.is_none() {
                        let sound = if v.trading_player.is_some() {
                            "minecraft:entity.villager.trade"
                        } else {
                            "minecraft:entity.villager.ambient"
                        };
                        self.play_sound(
                            None,
                            sound,
                            crate::sounds::NEUTRAL,
                            v.pos,
                            1.0,
                            villager_voice_pitch(v),
                        );
                    }
                } else {
                    v.ambient_timer += 1;
                }
            }
            // `GolemSensor` (200 тиков): голем рядом ->
            // `GOLEM_DETECTED_RECENTLY` на 599 тиков.
            if now % 200 == 0
                && golems
                    .iter()
                    .any(|g| crate::mobs::dist2(*g, v.pos) <= 48.0 * 48.0)
            {
                v.golem_seen = now + 599;
            }
            // `VillagerPanicTrigger.tick`: раз в 100 тиков —
            // `spawnGolemIfNeeded(..., 3)` (пока жива паника).
            if !v.no_ai && now % 100 == 0 && panic_trigger_active(v.hurt_by, v.nearest_hostile) {
                golem_checks.push((id, 3));
            }
            if v.age < 0 {
                v.age += 1;
            } else if v.age > 0 {
                v.age -= 1;
            }
            if !v.no_ai && v.trader == TraderKind::Villager {
                // `SetRaidStatus`: 5% за тик (`nextInt(20) == 0`).
                if brain_roll_20(rand::random()) {
                    let phase = self.raid_phase_at(v.pos);
                    if phase != v.raid_phase {
                        v.raid_phase = phase;
                        // `SetRaidStatus` меняет только активность: `HIDING_PLACE`
                        // и `HEARD_BELL_TIME` живут до `SetHiddenState`.
                        v.move_target = None;
                        v.move_speed = 0.0;
                        // `CelebrateVillagersSurvivedRaid` стартует на победе и
                        // идёт ровно 600 тиков (`canStillUse` — рейд не остановлен).
                        v.celebrate_until = if phase == RaidPhase::Victory {
                            celebrate_window(now)
                        } else {
                            0
                        };
                    }
                }
                // `ResetRaidStatus`: 1/20 при отсутствии активного рейда —
                // `setDefaultActivity(IDLE)` + `updateActivityFromSchedule`.
                if reset_raid_status(rand::random(), v.raid_phase == RaidPhase::None) {
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.celebrate_until = 0;
                }
            }
            // `Villager.customServerAiStep`: 1/100 за тик в активном рейде.
            if !v.no_ai
                && v.raid_phase == RaidPhase::Raid
                && rand::random::<u32>().is_multiple_of(100)
            {
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, id, 42));
            }
            if v.age < 0 && now % 20 == 0 && now != v.last_bed_check {
                v.last_bed_check = now;
                let types = std::collections::HashSet::from(["minecraft:home".to_owned()]);
                let origin = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                v.nearest_bed = self.nearest_poi(&types, origin, 24);
            }
            let activity = if v.age < 0 {
                Activity::at_baby(day)
            } else {
                Activity::at(day)
            };
            if v.activity != activity {
                v.activity = activity;
                v.move_target = None;
                v.move_speed = 0.0;
                v.wander_timer = 0;
                // `MEETING_POINT` — память core-пакета и при смене активности
                // не стирается (`UpdateActivityFromSchedule` её не трогает).
                v.interaction_target = None;
                v.tag_target = None;
                v.goal_timer = 0;
                // `SleepInBed` продолжает тикать и после смены активности:
                // его `stop` будит с `nextOkStartTime = now + 40`.
                if !v.no_ai && v.sleeping.is_some() {
                    self.stop_villager_sleep(id, v, &others);
                }
            }
            if v.trader == TraderKind::Villager && v.goal_timer <= 0 {
                // Конец ветки `RunOne`: `stop` её поведения сбрасывает
                // сессию `HarvestFarmland`/`UseBonemeal`.
                if v.farm_deadline > 0 {
                    self.stop_farm_session(v, now);
                }
                v.work_goal = weighted_pick(&work_weights(&v.profession), rand::random::<u32>())
                    .unwrap_or(WorkGoal::WorkAtPoi);
                v.idle_goal = weighted_pick(&idle_weights(), rand::random::<u32>())
                    .unwrap_or(IdleGoal::Stroll);
                v.meet_goal = weighted_pick(&meet_weights(), rand::random::<u32>())
                    .unwrap_or(MeetGoal::Socialize);
                v.rest_goal = weighted_pick(&rest_weights(), rand::random::<u32>())
                    .unwrap_or(RestGoal::DoNothing);
                v.branch_timer = do_nothing_ticks(v.activity, rand::random());
                v.work_active = false;
                v.goal_timer = 1;
            }
            if v.trader == TraderKind::Villager && !v.no_ai {
                self.validate_meeting_poi(v);
                // `ValidateNearbyPoi(JOB_SITE)` и `ResetProfession` — каждый тик.
                // Нанятый в этом тике получит профессию в его конце: до тех пор
                // место сверять не с чем, и оно сразу бы освободилось.
                if !jobs.iter().any(|(hired, ..)| *hired == id) {
                    self.validate_villager_job(v);
                    if let Some(change) = self.reset_villager_profession(id, v) {
                        jobs.push(change);
                    }
                }
                // `ValidateNearbyPoi(HOME)` — каждый тик.
                self.validate_villager_home(v, &villager_pos);
                // `AcquirePoi(HOME)`: первый скан 0..19, затем 20..39 тиков.
                if v.home.is_none() {
                    if v.last_home_check == 0 {
                        v.last_home_check = first_poi_scan(now, rand::random());
                    } else if now >= v.last_home_check {
                        v.last_home_check = next_poi_scan(now, rand::random());
                        self.acquire_villager_home(id, v);
                    }
                }
                let bed_gone = v.sleeping.is_some_and(|bed| {
                    self.block(bed).and_then(|s| self.poi_kind(s)) != Some("minecraft:home")
                });
                // `SleepInBed.canStillUse`: REST (без паники/рейда/HIDE), дом
                // на месте, `y > bedY + 0.4` и `closerToCenterThan(…, 1.14)`.
                let rest = rest_active(
                    v.activity,
                    v.panicking,
                    v.raid_phase != RaidPhase::None,
                    v.bell_hide_until != 0,
                ) && !panic_trigger_active(v.hurt_by, v.nearest_hostile);
                let keep_sleeping = v
                    .sleeping
                    .is_some_and(|bed| sleep_can_still_use(v.pos, bed, rest, !bed_gone));
                if v.sleeping.is_some() && !keep_sleeping {
                    // Замещающая активность/кровать — `SleepInBed.stop` (+40);
                    // устаревшая поза при уже не-REST — `WakeUp` без кулдауна.
                    if v.activity == Activity::Rest {
                        self.stop_villager_sleep(id, v, &others);
                    } else {
                        let _ = self.wake_villager(id, v, &others);
                    }
                }
                self.close_villager_doors(id, v, &others, &paths);
                if v.sleeping.is_none() {
                    // `Swim` (core-пакет): всплывание в воде/лаве каждый тик.
                    let swam = self.swim_step(v);
                    let fell = self.fall_step(v, weightless.contains(&id));
                    if let Some(damage) = fell.damage {
                        falls.push((id, damage));
                    }
                    if let Some((pos, yaw)) = self.villager_ai_step(
                        id,
                        v,
                        &others,
                        &profiles,
                        &cats,
                        &breedable,
                        &babies,
                        &mut births,
                        &mut later,
                        &mut gossip,
                    ) {
                        moves.push((id, pos, yaw, v.sent_pos, !v.airborne));
                        v.sent_pos = play::quantize(v.pos);
                    } else if let Some(yaw) = self
                        .look_at_customer(v, &players)
                        .or_else(|| self.look_step(v, &others, &players, &cats, &look_targets))
                    {
                        v.yaw = yaw;
                        moves.push((id, v.pos, yaw, v.sent_pos, true));
                        v.sent_pos = play::quantize(v.pos);
                    } else if swam || fell.moved {
                        // Житель всплыл или упал, но других целей в этом тике нет.
                        moves.push((id, v.pos, v.yaw, v.sent_pos, !swam && !v.airborne));
                        v.sent_pos = play::quantize(v.pos);
                    }
                }
                if trades_and_gifts_active(v.activity) {
                    self.show_trades_step(id, v, &players);
                    self.notice_player(v, &players);
                } else if v.show_player.is_some() || v.show_sent.is_some() {
                    // Активность без `ShowTradesToPlayer` — `stop`: снять
                    // предмет и стереть `INTERACTION_TARGET`.
                    self.stop_showing(id, v);
                }
                self.sync_bonemeal_hand(id, v);
            }
            if v.trader == TraderKind::Wandering && !v.no_ai && v.sleeping.is_none() {
                let fell = self.fall_step(v, weightless.contains(&id));
                if let Some(damage) = fell.damage {
                    falls.push((id, damage));
                }
                let step = self.trader_ai_step(v);
                if step.is_some() || fell.moved {
                    let (pos, yaw) = step.unwrap_or((v.pos, v.yaw));
                    moves.push((id, pos, yaw, v.sent_pos, !v.airborne));
                    v.sent_pos = play::quantize(v.pos);
                }
            }
            if v.trader == TraderKind::Villager
                && !trades_and_gifts_active(v.activity)
                && v.gift_wait.is_some()
            {
                // `GiveGiftToHero.stop` при смене активности.
                v.gift_wait = None;
                v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                v.move_target = None;
                v.move_speed = 0.0;
                v.look_at = None;
            }
            if v.trader == TraderKind::Villager && trades_and_gifts_active(v.activity) {
                // `NEAREST_VISIBLE_PLAYER` (`PlayerSensor`: FOLLOW_RANGE 16,
                // видимость), затем `getNearestTargetableHero` = `filter(isHero)`.
                // Важно: если ближайший видимый игрок не герой — подарка нет,
                // даже когда другой герой виден дальше.
                let hero = players
                    .iter()
                    .filter(|(_, pos, _)| crate::mobs::dist2(v.pos, *pos) <= 16.0 * 16.0)
                    .filter(|(_, pos, _)| self.has_line_of_sight(v.pos, *pos))
                    .min_by(|a, b| {
                        crate::mobs::dist2(v.pos, a.1).total_cmp(&crate::mobs::dist2(v.pos, b.1))
                    })
                    .filter(|(uuid, _, _)| heroes.contains(uuid))
                    .map(|(uuid, pos, _)| (*uuid, *pos));
                // `GiveGiftToHero`: Behavior с таймаутом 100 тиков; пока
                // герой дальше 5 блоков, житель идёт к нему (0.5, close 5),
                // смотрит на него и бросает подарок после 20 тиков.
                match hero {
                    Some((hero_uuid, hero_pos)) => {
                        if let Some(wait) = v.gift_wait {
                            v.yaw = look_yaw(v.pos, hero_pos);
                            // `isWithinThrowingDistance`: блок-расстояние < 5.
                            let feet = [
                                v.pos[0].floor() as i32,
                                v.pos[1].floor() as i32,
                                v.pos[2].floor() as i32,
                            ];
                            let hero_cell = [
                                hero_pos[0].floor() as i32,
                                hero_pos[1].floor() as i32,
                                hero_pos[2].floor() as i32,
                            ];
                            if block_closer_than(feet, hero_cell, 5.0) {
                                v.move_target = None;
                                v.move_speed = 0.0;
                                if wait <= 80 {
                                    gifts.push((v.pos, hero_pos, v.profession.clone(), v.age < 0));
                                    v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                                    v.gift_wait = None;
                                    // `stop`: стереть `INTERACTION_TARGET` и предмет.
                                    self.stop_showing(id, v);
                                } else {
                                    v.gift_wait = Some(wait - 1);
                                }
                            } else if wait <= 0 {
                                // Таймаут поведения — `stop` пересчитывает паузу.
                                v.gift_wait = None;
                                v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                                v.move_target = None;
                                v.move_speed = 0.0;
                                self.stop_showing(id, v);
                            } else {
                                v.move_target = Some([hero_pos[0], v.pos[1], hero_pos[2]]);
                                v.move_speed = 0.5;
                                v.gift_wait = Some(wait - 1);
                            }
                        } else if v.gift_timer > 0 {
                            v.gift_timer -= 1;
                        } else {
                            // `start`: `INTERACTION_TARGET = герой` (общая память
                            // с `ShowTradesToPlayer`).
                            v.gift_wait = Some(100);
                            v.player_target = Some(hero_uuid);
                        }
                    }
                    None => {
                        if v.gift_wait.is_some() {
                            // `canStillUse` = герой видим — иначе `stop`.
                            v.gift_wait = None;
                            v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                            self.stop_showing(id, v);
                        }
                    }
                }
            }
        }
        for id in trade_events {
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 14));
        }
        for (id, damage) in falls {
            self.hurt_villager_inner(id, damage, None, None, Some("FALL minecraft:fall"));
        }
        for (id, damage, uuid, species, pos) in zombie_hits {
            self.hurt_villager_by_mob(id, damage, uuid, species, pos);
        }
        for act in later {
            match act {
                Later::Eat(partner) => {
                    if let Some(p) = self.sim().villagers.lock().unwrap().get_mut(&partner) {
                        self.eat_and_digest_food(p);
                    }
                }
                Later::Come(partner, suitor) => {
                    if let Some(p) = self.sim().villagers.lock().unwrap().get_mut(&partner) {
                        p.courted = Some((suitor, now));
                    }
                }
                Later::Bell(bell) => self.alert_villagers_bell(bell),
            }
        }
        self.process_births(births);
        for (a, b) in gossip {
            self.gossip_villagers(a, b, now);
            // `Villager.gossip` -> `spawnGolemIfNeeded(..., 5)`.
            golem_checks.push((a, 5));
            golem_checks.push((b, 5));
        }
        for (id, needed) in golem_checks {
            self.spawn_golem_if_needed(id, needed, &golems);
        }
        for (id, pos, yaw, sent, on_ground) in moves {
            let q = play::quantize(pos);
            let packet = match play::delta(sent, q) {
                Some(d) => play::move_entity_pos_rot(
                    self.ids.move_entity_pos_rot,
                    id,
                    d,
                    yaw,
                    0.0,
                    on_ground,
                ),
                None => {
                    play::teleport_entity(self.ids.teleport_entity, id, pos, yaw, 0.0, on_ground)
                }
            };
            self.hub.send(None, packet);
            self.mark_work();
        }
        for (vpos, ppos, profession, baby) in gifts {
            let table = gift_table(&profession, baby);
            let no_prop = |_: &str| None;
            let level = |_: &str| 0;
            let smelt = |_: &str| None;
            let ctx = crate::loot::Ctx {
                prop: &no_prop,
                table: &table,
                block: "",
                tool: None,
                level: &level,
                entity: None,
                killed_by_player: false,
                smelt: &smelt,
            };
            let mut rng = rand::thread_rng();
            for drop in crate::loot::roll(&self.survival.loot, &ctx, &mut rng) {
                let Some(item) = self.item_id(&drop.name) else {
                    continue;
                };
                let origin = vpos.map(|v| v.floor() as i32);
                let Some(extra) = self.loot_extra(&drop, Some(origin)) else {
                    continue;
                };
                let mut stack = Stack::new(item, drop.count.min(self.max_stack(item).max(1)));
                stack.extra = extra;
                self.drop_item(
                    thrown_item_origin(vpos),
                    throw_item_velocity(vpos, ppos),
                    stack,
                    items::BLOCK_DELAY,
                );
            }
        }
        if !gone.is_empty() {
            let mut villagers = self.sim().villagers.lock().unwrap();
            for id in &gone {
                villagers.remove(id);
            }
            drop(villagers);
            self.hub.remove_tracked(&gone);
            self.mark_work();
        }
        // Точки исчезнувших жителей освобождаем (обычно их снимает
        // `release_poi` при сбросе профессии, здесь — страховка).
        if now % 100 == 0 {
            let alive: std::collections::HashSet<i32> = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .keys()
                .copied()
                .collect();
            self.dim_state()
                .poi_claims
                .lock()
                .unwrap()
                .retain(|_, ids| {
                    ids.retain(|id| alive.contains(id));
                    !ids.is_empty()
                });
        }
        self.restock_due(now);
        for (id, kind, profession, level) in jobs.into_iter().filter_map(|j| self.change_career(j))
        {
            self.hub.send(
                None,
                play::entity_meta(
                    self.ids.set_entity_data,
                    id,
                    &[(
                        19,
                        play::Meta::VillagerData {
                            kind: self.villager_type_id(&kind),
                            profession: self.profession_id(&profession),
                            level,
                        },
                    )],
                ),
            );
        }
    }

    /// Есть ли рядом (в кубе ±2) блок рабочего места.
    pub(super) fn track_villagers(&self, out: &mut Vec<Tracked>) {
        for (&id, v) in self.sim().villagers.lock().unwrap().iter() {
            out.push(Tracked {
                id,
                pos: v.pos,
                range: self.tracking_range(self.type_of(v.trader).unwrap_or(0)),
            });
        }
    }

    pub(super) fn villager_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let villagers = self.sim().villagers.lock().unwrap();
        let v = villagers.get(&id)?;
        self.villager_packets(id, v)
    }

    /// Позиция жителя и его UUID (для `@e` и `interact`).
    pub(super) fn villager_at(&self, id: i32) -> Option<([f64; 3], f32)> {
        self.sim()
            .villagers
            .lock()
            .unwrap()
            .get(&id)
            .map(|v| (v.pos, v.yaw))
    }

    pub(super) fn is_villager(&self, id: i32) -> bool {
        if id < 0 {
            return self.merchants.lock().unwrap().contains_key(&id);
        }
        self.sim().villagers.lock().unwrap().contains_key(&id)
    }

    /// Заголовок окна торговли: имя профессии (`Villager.getTitle`).
    pub(super) fn villager_title(&self, id: i32) -> serde_json::Value {
        let villagers = self.sim().villagers.lock().unwrap();
        let Some(v) = villagers.get(&id) else {
            return serde_json::json!({"translate": "entity.minecraft.villager"});
        };
        v.custom_name
            .as_ref()
            .map(|n| serde_json::json!({ "text": n }))
            .unwrap_or_else(|| {
                let key = self.villager_named(v.trader, &v.kind, &v.profession);
                serde_json::json!({"translate": key})
            })
    }

    /// `Villager.startTrading`: обновить скидки героя деревни.
    fn hero_amplifier(&self, uuid: Uuid) -> Option<u8> {
        let id = *self.survival.effects.get("minecraft:hero_of_the_village")?;
        let live = self.live.lock().unwrap();
        live.get(&uuid)?
            .effects
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.amplifier)
    }

    /// `Villager.hurt`: урон жителю, слухи о нападавшем и смерть.
    pub(super) fn hurt_villager(&self, id: i32, amount: f32, attacker: Option<Uuid>) -> bool {
        self.hurt_villager_inner(id, amount, attacker, None, None)
    }

    /// Удар зомби: при смерти с шансом сложности житель превращается в
    /// `ZombieVillager` (`Villager.die`).
    pub(super) fn hurt_villager_by_mob(
        &self,
        id: i32,
        amount: f32,
        attacker: Uuid,
        species: crate::mobs::Species,
        from: [f64; 3],
    ) -> bool {
        self.hurt_villager_inner(id, amount, None, Some((attacker, species, from)), None)
    }

    fn hurt_villager_inner(
        &self,
        id: i32,
        amount: f32,
        attacker: Option<Uuid>,
        mob: Option<(Uuid, crate::mobs::Species, [f64; 3])>,
        source: Option<&str>,
    ) -> bool {
        let mut amount = amount;
        let blame = survival::Blame::owner(attacker.or(mob.map(|m| m.0)).map(|u| u.as_u128()));
        let cause = match blame.by {
            Some(_) if mob.is_some() => "ENTITY_ATTACK minecraft:mob_attack",
            Some(_) => "ENTITY_ATTACK minecraft:player_attack",
            None if amount == f32::MAX => "KILL minecraft:generic_kill",
            None => source.unwrap_or("CUSTOM minecraft:generic"),
        };
        // `Entity.isInvulnerableTo`: неуязвимого берут только `/kill` и игрок в
        // творческом.
        if amount != f32::MAX
            && self.is_immune(id)
            && !attacker.is_some_and(|a| self.is_creative(a))
        {
            return false;
        }
        let reply = self.sync_event(crate::live::Event::MobDamage, || {
            entity_events::damage_arg(
                &self.event_entity(id),
                cause,
                amount,
                &format!("0\n{}", self.blame_tokens(blame)),
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => return false,
            Some(r) => {
                if let Some(a) = r.strip_prefix("d ").and_then(|a| a.parse().ok()) {
                    amount = a;
                }
            }
            None => {}
        }
        let (pos, died, pitch, infected) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            if v.health <= 0.0 {
                return false;
            }
            v.health = (v.health - amount.max(0.0)).max(0.0);
            // `LivingEntity.hurt`: `hurtTime = hurtDuration` (10 тиков) и
            // `lastDamageStamp = gameTime` (для `HurtBySensor`, окно 40).
            if amount > 0.0 {
                let now = self.game_time();
                v.hurt_time = now + 10;
                v.last_hurt_at = Some(now);
            }
            if let Some(player) = attacker {
                // `Villager.setLastHurtByMob` -> `VILLAGER_HURT`.
                v.add_gossip(player.as_u128(), GossipType::MinorNegative, 25);
                v.last_hurt_entity = Some(player.as_u128());
            }
            // `HURT_BY_ENTITY` запишет скан `HurtBySensor`.
            if let Some((uuid, _, from)) = mob {
                v.last_hurt_entity = Some(uuid.as_u128());
                v.hurt_from = Some(from);
            }
            // `Mob.playHurtSound` -> `resetAmbientSoundTime`.
            v.ambient_timer = -80;
            let died = v.health <= 0.0;
            let chance = zombie_infection_chance(self.difficulty().id());
            let infect = died
                && v.trader == TraderKind::Villager
                && v.age >= 0
                && chance > 0.0
                && mob.is_some_and(|(_, species, _)| {
                    matches!(
                        species,
                        crate::mobs::Species::Zombie | crate::mobs::Species::Drowned
                    )
                })
                && (chance >= 1.0 || rand::random::<f64>() < chance);
            let infected = infect.then(|| v.clone());
            (v.pos, died, villager_voice_pitch(v), infected)
        };
        if attacker.is_some() {
            // `Villager.setLastHurtByMob`: event 13 (дым) при ударе игроком.
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 13));
        }
        if let Some(player) = attacker {
            let live = self.live.lock().unwrap().get(&player).map(|l| l.pos);
            let pos = live.or_else(|| {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.values()
                    .find(|e| e.mob.uuid == player.as_u128())
                    .map(|e| e.mob.pos)
            });
            if let Some(pos) = pos {
                let mut villagers = self.sim().villagers.lock().unwrap();
                if let Some(v) = villagers.get_mut(&id) {
                    v.hurt_from = Some(pos);
                }
            }
        }
        let infect = infected.is_some();
        self.play_sound(
            None,
            if infect {
                "minecraft:entity.zombie.infect"
            } else if died {
                "minecraft:entity.villager.death"
            } else {
                "minecraft:entity.villager.hurt"
            },
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            pitch,
        );
        self.emit_vibration(pos, "minecraft:entity_damage");
        if !died {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            return true;
        }
        self.emit_vibration(pos, "minecraft:entity_die");
        // `tellWitnessesThatIWasMurdered`: VILLAGER_KILLED свидетелям.
        if let Some(player) = attacker {
            let mut villagers = self.sim().villagers.lock().unwrap();
            for (&other, v) in villagers.iter_mut() {
                if other != id && crate::mobs::dist2(v.pos, pos) <= 16.0 * 16.0 {
                    v.add_gossip(player.as_u128(), GossipType::MajorNegative, 25);
                }
            }
        }
        if !infect {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
        }
        self.remove_entity(id);
        self.hub
            .send(None, play::remove_entities(self.ids.remove_entities, &[id]));
        if let Some(v) = infected {
            self.infect_villager(&v);
        }
        true
    }

    /// `Villager.die` → `ConversionParams`: профессия/тип/уровень/опыт
    /// переносятся в `ZombieVillager`, UUID сохраняется.
    fn infect_villager(&self, v: &Villager) {
        // `ConversionParams`: переносим не только VillagerData/Xp, но и
        // `Offers`/`Gossips`, чтобы после лечения сохранились сделки и слухи.
        let nbt = self.villager_to_nbt(v);
        self.spawn_mob_nbt(crate::mobs::Species::ZombieVillager, v.pos, v.yaw, &nbt);
    }

    /// `ClientboundMerchantOffersPacket` для окна.
    pub(super) fn villager_offers_packet(
        &self,
        window: i32,
        id: i32,
        uuid: Uuid,
    ) -> Option<Vec<u8>> {
        if id < 0 {
            let offers: Vec<inv::MerchantOffer> =
                self.with_offers(id, |o| o.iter().map(wire_offer).collect())?;
            return Some(inv::merchant_offers(
                self.ids.merchant_offers,
                window,
                &offers,
                1,
                0,
                false,
                false,
            ));
        }
        let amplifier = self.hero_amplifier(uuid);
        let mut villagers = self.sim().villagers.lock().unwrap();
        let v = villagers.get_mut(&id)?;
        // `Villager.startTrading` считает скидки; у странствующего торговца
        // их нет (`updateSpecialPrices` объявлен только в `Villager`).
        let wandering = v.trader == TraderKind::Wandering;
        if !wandering {
            let reputation = v.reputation(uuid.as_u128());
            v.update_special_prices(amplifier, reputation);
        }
        let offers: Vec<inv::MerchantOffer> = v.offers.iter().map(wire_offer).collect();
        // `openTradingScreen(..., level)`: у торговца уровень 1,
        // `showProgressBar`/`canRestock` — false (у жителя — true).
        let (level, xp) = if wandering { (1, 0) } else { (v.level, v.xp) };
        Some(inv::merchant_offers(
            self.ids.merchant_offers,
            window,
            &offers,
            level,
            xp,
            !wandering,
            !wandering,
        ))
    }

    /// Сделка жителя по индексу.
    pub(super) fn villager_offer(&self, id: i32, idx: usize) -> Option<Offer> {
        self.with_offers(id, |offers| offers.get(idx).copied())?
    }

    /// `MerchantContainer.getRecipeFor`: выбранная сделка, если цена в слотах
    /// подходит, иначе первая подходящая нераспроданная.
    /// `/data merge entity` для жителя: применяет NBT к живому состоянию
    /// (`Offers`, `VillagerData`, `Xp`, `Health`, `Pos`, `Gossips`, ...).
    pub(super) fn store_villager_nbt(&self, id: i32, nbt: &Compound) -> bool {
        let meta = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            // `AbstractVillager.resetOffers`: новый набор сделок уровня.
            if nbt.contains_key("cw.reset_offers") {
                v.offers = self.offers_for(&v.profession, v.level, &v.kind, v.pos);
            }
            apply_villager_nbt(v, nbt, |n| self.item_id(n), |i| self.max_stack(i));
            if let Some(health) = nbt.get("Health").and_then(number) {
                v.health = (health as f32).clamp(0.0, 20.0);
            }
            if let Some(pos) = list3(nbt.get("Pos")) {
                v.pos = pos;
                v.sent_pos = play::quantize(pos);
            }
            if let Some(Tag::List(rot)) = nbt.get("Rotation")
                && let Some(Tag::Float(yaw)) = rot.first()
            {
                v.yaw = *yaw;
            }
            if let Some(name) = nbt.get("CustomName").and_then(|t| match t {
                Tag::String(s) => Some(s.clone()),
                _ => None,
            }) {
                v.custom_name = Some(name);
            }
            (
                v.trader == TraderKind::Villager,
                self.villager_type_id(&v.kind),
                self.profession_id(&v.profession),
                v.level,
                v.pos,
                v.yaw,
            )
        };
        if meta.0 {
            self.hub.send_about(
                id,
                play::entity_meta(
                    self.ids.set_entity_data,
                    id,
                    &[
                        (
                            19,
                            play::Meta::VillagerData {
                                kind: meta.1,
                                profession: meta.2,
                                level: meta.3,
                            },
                        ),
                        (20, play::Meta::Bool(true)),
                    ],
                ),
            );
        }
        self.hub.send_about(
            id,
            play::teleport_entity(self.ids.teleport_entity, id, meta.4, meta.5, 0.0, true),
        );
        true
    }

    /// `MerchantMenu.tryMoveItems`: щелчок по сделке возвращает прошлую
    /// оплату в инвентарь и кладёт новую.
    pub(super) fn move_payment(&self, m: MerchantWindow, inv: &mut [Slot], pay: &mut [Slot]) {
        let Some(offer) = m.selected.and_then(|i| self.villager_offer(m.villager, i)) else {
            return;
        };
        for slot in pay.iter_mut().take(2) {
            let Some(mut old) = slot.take() else {
                continue;
            };
            let max = self.max_stack(old.item);
            // `moveItemStackTo(…, 3, 39, true)`: с конца пояса, сначала к таким же.
            for merge in [true, false] {
                for held in inv[9..45].iter_mut().rev() {
                    match held {
                        Some(s) if merge && s.same_kind(&old) && s.count < max => {
                            let n = old.count.min(max - s.count);
                            s.count += n;
                            old.count -= n;
                        }
                        None if !merge && old.count > 0 => {
                            *held = Some(old);
                            old.count = 0;
                        }
                        _ => {}
                    }
                }
            }
            if old.count > 0 {
                *slot = Some(old);
                return;
            }
        }
        let costs = [Some(offer.buy), offer.buy_b];
        for (slot, cost) in costs.into_iter().enumerate() {
            let Some((item, _)) = cost else { continue };
            for held in &mut inv[9..45] {
                let Some(s) = held.filter(|s| pays(s, item, offer.wants[slot])) else {
                    continue;
                };
                let have = pay[slot].map_or(0, |p| p.count);
                if pay[slot].is_some_and(|p| !p.same_kind(&s)) {
                    continue;
                }
                let max = self.max_stack(s.item);
                let n = s.count.min(max - have);
                pay[slot] = Some(Stack {
                    count: have + n,
                    ..s
                });
                *held = (s.count > n).then_some(Stack {
                    count: s.count - n,
                    ..s
                });
                if have + n >= max {
                    break;
                }
            }
        }
    }

    pub(super) fn merchant_match(&self, m: MerchantWindow, slots: &[Slot]) -> Option<usize> {
        // `MerchantContainer.updateSellItem`: если слот 0 пуст, оплата
        // берётся из слота 1 (`stackB` тогда пуст).
        let (a, b) = if slots.first().copied().flatten().is_none() {
            (*slots.get(1)?, None)
        } else {
            (*slots.first()?, *slots.get(1)?)
        };
        let hint = m.selected.unwrap_or(0);
        self.with_offers(m.villager, |offers| {
            let mut idx = merchant_recipe_for(offers, a, b, hint);
            // `updateSellItem`: если сделка не найдена или распродана, ваниль
            // повторяет поиск с переставленными стеками.
            if idx.is_none_or(|i| offers[i].out_of_stock())
                && let Some(swapped) = merchant_recipe_for(offers, b, a, hint)
            {
                idx = Some(swapped);
            }
            idx.filter(|&i| !offers[i].out_of_stock())
        })?
    }

    /// Результат обмена для слота 2 (`MerchantOffer.assemble`).
    pub(super) fn merchant_result(&self, m: MerchantWindow, slots: &[Slot]) -> Slot {
        let idx = self.merchant_match(m, slots)?;
        self.villager_offer(m.villager, idx).map(|o| o.sell)
    }

    /// `MerchantResultSlot.onTake`: `uses += 1`, `Xp += xp`, уровень по
    /// порогам. Возвращает `(сделка, сменился ли уровень)`.
    pub(super) fn notify_trade(
        &self,
        id: i32,
        idx: usize,
        player: Uuid,
        uses: bool,
        reward_exp: bool,
    ) -> Option<(Offer, bool)> {
        if id < 0 {
            // `MinecraftMerchant.processTrade`: опыт падает у покупателя.
            let offer = self.with_offers(id, |offers| {
                let o = offers.get_mut(idx)?;
                o.uses += i32::from(uses);
                Some(*o)
            })??;
            if reward_exp && let Some((pos, _, _)) = self.player_at(player) {
                self.spawn_orbs_with(
                    pos,
                    offer.xp,
                    crate::orbs::REASON_VILLAGER_TRADE,
                    Some(player),
                    None,
                );
            }
            return Some((offer, false));
        }
        let amplifier = self.hero_amplifier(player);
        let mut villagers = self.sim().villagers.lock().unwrap();
        let v = villagers.get_mut(&id)?;
        let offer = *v.offers.get(idx)?;
        if uses && let Some(o) = v.offers.get_mut(idx) {
            o.uses += 1;
        }
        // `Villager.rewardTradeXp`: Xp += xp, затем ровно один уровень при
        // `shouldIncreaseLevel`; у странствующего торговца уровня/опыта нет.
        let wandering = v.trader == TraderKind::Wandering;
        if !wandering {
            // `onReputationEvent(TRADE, lastTradedPlayer)` выполняется в
            // следующем `customServerAiStep`.
            v.last_traded_player = Some(player);
        }
        let leveled = if wandering {
            false
        } else {
            v.xp += offer.xp;
            let leveled = should_increase_level(v.level, v.xp);
            if leveled {
                v.level += 1;
                // `increaseMerchantCareer` -> `updateTrades(level)`: сделки
                // только нового уровня (`VillagerProfession.getTrades`) и
                // пересчёт скидок для текущего торговца.
                // `increaseMerchantCareer`: регенерация на 200 тиков.
                if let Some(id) = self.survival.effects.get("minecraft:regeneration").copied() {
                    v.add_effect(crate::survival::Effect::plain(id, 0, 200));
                }
            }
            leveled
        };
        let pos = v.pos;
        let career = (v.profession.clone(), v.level, v.kind.clone());
        // `AbstractVillager.notifyTrade`: `ambientSoundTime = -interval`.
        v.ambient_timer = -80;
        drop(villagers);
        if leveled {
            let (profession, level, kind) = career;
            let fresh = self.offers_for_levels(&profession, level, level, &kind, pos);
            let fresh = self.acquire_trades(id, fresh);
            if let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&id) {
                v.offers.extend(fresh);
                let reputation = v.reputation(player.as_u128());
                v.update_special_prices(amplifier, reputation);
            }
        }
        // `MerchantMenu.playTradeSound`: `getNotifyTradeSound` (громкость 1.0).
        self.play_sound(
            None,
            notify_trade_sound(wandering),
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        if reward_exp {
            self.spawn_orbs_with(
                [pos[0], pos[1] + 0.5, pos[2]],
                trade_xp_orb(rand::random::<i32>(), leveled),
                crate::orbs::REASON_VILLAGER_TRADE,
                Some(player),
                None,
            );
        }
        Some((offer, leveled))
    }

    /// `AbstractVillager.notifyTradeUpdated`: `entity.villager.yes` при
    /// валидном результате и `entity.villager.no` при пустом; не чаще, чем
    /// через 20 тиков после сброса ambient (`-80 + 20`).
    pub(super) fn notify_trade_updated(&self, id: i32, valid: bool) {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let Some(v) = villagers.get_mut(&id) else {
            return;
        };
        if v.ambient_timer <= -60 {
            return;
        }
        v.ambient_timer = -80;
        let pos = v.pos;
        let pitch = villager_voice_pitch(v);
        let wandering = v.trader == TraderKind::Wandering;
        drop(villagers);
        self.play_sound(
            None,
            trade_updated_sound(wandering, valid),
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            pitch,
        );
    }

    /// `Villager.setTradingPlayer`: открыто/закрыто окно торговли.
    pub(super) fn set_villager_trading(&self, id: i32, player: Option<Uuid>) {
        if id < 0 {
            if let Some(m) = self.merchants.lock().unwrap().get_mut(&id) {
                m.trader = player;
            }
            return;
        }
        if let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&id) {
            v.trading_player = player;
        }
    }

    /// Отключение игрока: сбросить его торговые окна.
    pub(super) fn clear_trading_player(&self, uuid: Uuid) {
        for m in self.merchants.lock().unwrap().values_mut() {
            if m.trader == Some(uuid) {
                m.trader = None;
            }
        }
        for v in self.sim().villagers.lock().unwrap().values_mut() {
            if v.trading_player == Some(uuid) {
                v.trading_player = None;
            }
        }
    }

    /// Таблица сделок в NBT (`Offers.Recipes`).
    fn offers_nbt(&self, v: &Villager) -> Tag {
        let mut recipes = Vec::new();
        for o in &v.offers {
            let mut c = Compound::new();
            let cost = |c, wants| item_cost_nbt(c, wants, &|i| self.item_name(i));
            c.insert("buy".into(), cost(o.buy, o.wants[0]));
            if let Some(b) = o.buy_b {
                c.insert("buyB".into(), cost(b, o.wants[1]));
            }
            c.insert(
                "sell".into(),
                crate::stack_nbt::to_nbt(o.sell, self.item_name(o.sell.item))
                    .map_or(Tag::Compound(Compound::new()), Tag::Compound),
            );
            c.insert("uses".into(), Tag::Int(o.uses));
            c.insert("maxUses".into(), Tag::Int(o.max_uses));
            c.insert("xp".into(), Tag::Int(o.xp));
            c.insert("rewardExp".into(), Tag::Byte(i8::from(o.reward_exp)));
            c.insert("priceMultiplier".into(), Tag::Float(o.price_mul));
            c.insert("demand".into(), Tag::Int(o.demand));
            c.insert("specialPrice".into(), Tag::Int(o.special_price));
            c.insert(
                "Paper.IgnoreDiscounts".into(),
                Tag::Byte(i8::from(o.ignore_discounts)),
            );
            recipes.push(Tag::Compound(c));
        }
        let mut offers = Compound::new();
        offers.insert("Recipes".into(), Tag::List(recipes));
        Tag::Compound(offers)
    }

    /// NBT одного жителя.
    fn villager_to_nbt(&self, v: &Villager) -> Compound {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String(v.trader.entity_name().into()));
        c.insert("UUID".into(), Tag::IntArray(uuid_ints(v.uuid)));
        c.insert(
            "Pos".into(),
            Tag::List(v.pos.into_iter().map(Tag::Double).collect()),
        );
        c.insert(
            "Rotation".into(),
            Tag::List(vec![Tag::Float(v.yaw), Tag::Float(0.0)]),
        );
        if v.trader == TraderKind::Villager {
            let mut data = Compound::new();
            data.insert("type".into(), Tag::String(v.kind.clone()));
            data.insert("profession".into(), Tag::String(v.profession.clone()));
            data.insert("level".into(), Tag::Int(v.level));
            c.insert("VillagerData".into(), Tag::Compound(data));
            c.insert("Xp".into(), Tag::Int(v.xp));
            c.insert("LastRestock".into(), Tag::Long(v.last_restock));
            c.insert("RestocksToday".into(), Tag::Int(v.restocks_today));
            c.insert("LastWorkedAtPoi".into(), Tag::Long(v.last_worked_at));
        } else {
            c.insert("DespawnDelay".into(), Tag::Int(v.despawn_delay));
            if let Some(t) = v.wander_target {
                c.insert("WanderTarget".into(), Tag::IntArray(t.to_vec()));
            }
        }
        c.insert("Offers".into(), self.offers_nbt(v));
        c.insert("Age".into(), Tag::Int(v.age));
        c.insert("FoodLevel".into(), Tag::Byte(v.food_level as i8));
        let inventory: Vec<Tag> = v
            .inventory
            .iter()
            .enumerate()
            .filter_map(|(slot, stack)| {
                let stack = (*stack)?;
                let name = self.item_name(stack.item);
                let mut e = crate::stack_nbt::to_nbt(stack, name)?;
                e.insert("Slot".into(), Tag::Byte(slot as i8));
                Some(Tag::Compound(e))
            })
            .collect();
        if !inventory.is_empty() {
            c.insert("Inventory".into(), Tag::List(inventory));
        }
        if !v.gossips.is_empty() {
            let list: Vec<Tag> = v
                .gossips
                .iter()
                .flat_map(|(&target, values)| {
                    GossipType::ALL.into_iter().filter_map(move |kind| {
                        let value = values[kind.id()];
                        if value == 0 {
                            return None;
                        }
                        let mut e = Compound::new();
                        e.insert(
                            "Target".into(),
                            Tag::IntArray(uuid_ints(Uuid::from_u128(target))),
                        );
                        e.insert("Type".into(), Tag::String(kind.name().into()));
                        e.insert("Value".into(), Tag::Int(value));
                        Some(Tag::Compound(e))
                    })
                })
                .collect();
            c.insert("Gossips".into(), Tag::List(list));
        }
        if let Some(n) = &v.custom_name {
            c.insert("CustomName".into(), Tag::String(n.clone()));
        }
        if v.persistent {
            c.insert("PersistenceRequired".into(), Tag::Byte(1));
        }
        c
    }

    /// NBT жителя по ID (для `data get`).
    pub(super) fn villager_nbt_of(&self, id: i32) -> Option<Compound> {
        let villagers = self.sim().villagers.lock().unwrap();
        villagers.get(&id).map(|v| self.villager_to_nbt(v))
    }

    /// NBT жителя для `entities/*.mca`.
    pub(super) fn villagers_nbt(&self) -> Vec<((i32, i32), Compound)> {
        let villagers = self.sim().villagers.lock().unwrap();
        villagers
            .values()
            .map(|v| {
                (
                    (
                        (v.pos[0].floor() as i32) >> 4,
                        (v.pos[2].floor() as i32) >> 4,
                    ),
                    self.villager_to_nbt(v),
                )
            })
            .collect()
    }

    /// Загрузка жителя или торговца из `entities/*.mca`; `true` — распознан.
    pub(super) fn load_villager(&self, c: &Compound) -> bool {
        let trader = match c.get("id") {
            Some(Tag::String(id)) if id == "minecraft:villager" => TraderKind::Villager,
            Some(Tag::String(id)) if id == "minecraft:wandering_trader" => TraderKind::Wandering,
            _ => return false,
        };
        let Some(Tag::List(pos)) = c.get("Pos") else {
            return false;
        };
        let nums: Vec<f64> = pos
            .iter()
            .filter_map(|t| match t {
                Tag::Double(v) => Some(*v),
                Tag::Float(v) => Some(*v as f64),
                _ => None,
            })
            .collect();
        if nums.len() < 3 {
            return false;
        }
        let mut v = Villager {
            pos: [nums[0], nums[1], nums[2]],
            yaw: 0.0,
            uuid: Uuid::from_u128(rand::random()),
            trader,
            kind: "minecraft:plains".into(),
            profession: if trader == TraderKind::Wandering {
                "minecraft:wandering_trader".into()
            } else {
                "minecraft:farmer".into()
            },
            level: 1,
            xp: 0,
            offers: Vec::new(),
            despawn_delay: 0,
            wander_target: None,
            last_restock: 0,
            restocks_today: 0,
            last_restock_check_day: 0,
            restock_due: false,
            job_site: None,
            potential_job_site: None,
            potential_job_since: 0,
            last_job_check: 0,
            failed_job_pois: std::collections::HashMap::new(),
            custom_name: None,
            persistent: trader == TraderKind::Villager,
            gift_timer: 600,
            gift_wait: None,
            gossips: BTreeMap::new(),
            last_gossip_decay: 0,
            last_traded_player: None,
            health: 20.0,
            effects: Vec::new(),
            activity: Activity::Idle,
            home: None,
            move_target: None,
            move_speed: 0.0,
            move_close: 1,
            path_cooldown: 0,
            walk_deadline: 0,
            walk_target_cell: None,
            sent_pos: play::quantize([nums[0], nums[1], nums[2]]),
            no_ai: false,
            wander_timer: 0,
            last_home_check: 0,
            sleeping: None,
            pose: 0,
            sleep_cooldown: 0,
            doors_to_close: Vec::new(),
            meeting_point: None,
            interaction_target: None,
            last_gossip_time: 0,
            last_hurt_at: None,
            last_hurt_entity: None,
            hurt_time: 0,
            hurt_by: false,
            hurt_entity: None,
            hurt_from: None,
            nearest_hostile: None,
            hurt_scan_at: 0,
            hostile_scan_at: 0,
            panicking: false,
            age: 0,
            tick_count: 0,
            food_level: 0,
            tag_target: None,
            raid_phase: RaidPhase::None,
            hiding_place: None,
            nearest_bed: None,
            jump_left: 0,
            jump_cooldown: 0,
            jump_phase: 0,
            jump_base_y: 0.0,
            jump_target: None,
            jump_reach: 0,
            last_bed_check: 0,
            airborne: false,
            fall_speed: 0.0,
            fallen: 0.0,
            farm_target: None,
            farm_cooldown: 0,
            last_bonemeal: 0,
            cat_target: None,
            cat_timer: 0,
            work_goal: WorkGoal::WorkAtPoi,
            idle_goal: IdleGoal::Stroll,
            meet_goal: MeetGoal::Socialize,
            rest_goal: RestGoal::DoNothing,
            work_active: false,
            work_cooldown: 0,
            last_worked_at: 0,
            pickup_target: None,
            stroll_cooldown: 0,
            farm_valid: Vec::new(),
            farm_deadline: 0,
            bonemeal_holding: false,
            branch_timer: 0,
            look_at: None,
            look_timer: 0,
            player_target: None,
            goal_timer: 0,
            breed_target: None,
            breed_partner: None,
            breed_until: 0,
            courted: None,
            door_node: None,
            door_cooldown: 0,
            inventory: [None; 8],
            show_player: None,
            show_end: 0,
            show_items: Vec::new(),
            show_index: 0,
            show_cycle: 0,
            show_timer: 0,
            show_sent: None,
            show_held: None,
            ambient_timer: 0,
            trading_player: None,
            trading_follow: false,
            last_slept: 0,
            last_woken: 0,
            golem_seen: 0,
            path_from: None,
            path_to: None,
            nav_path: Vec::new(),
            nav_goal: None,
            nav_repath: 0,
            cant_reach_target: None,
            cant_reach_since: 0,
            last_zombie_hit: 0,
            bell_hide_until: 0,
            hide_counter: 0,
            celebrate_until: 0,
            last_home_scan: 0,
            failed_homes: std::collections::HashMap::new(),
        };
        apply_villager_nbt(&mut v, c, |n| self.item_id(n), |i| self.max_stack(i));
        if v.profession == "minecraft:none" {
            v.offers.clear();
        } else if v.offers.is_empty() {
            v.offers = self.offers_for(&v.profession, v.level, &v.kind, v.pos);
        }
        self.sim().villagers_loaded.lock().unwrap().push(v);
        true
    }
}

/// Число из NBT (Int/Float/Double/Long).
fn number(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Int(v) => Some(f64::from(*v)),
        Tag::Float(v) => Some(f64::from(*v)),
        Tag::Double(v) => Some(*v),
        Tag::Long(v) => Some(*v as f64),
        _ => None,
    }
}

/// Три координаты из NBT-списка.
fn list3(tag: Option<&Tag>) -> Option<[f64; 3]> {
    let Tag::List(list) = tag? else {
        return None;
    };
    let mut out = [0.0; 3];
    for (i, tag) in list.iter().take(3).enumerate() {
        out[i] = number(tag)?;
    }
    (list.len() >= 3).then_some(out)
}

/// `Villager.shouldIncreaseLevel`: `VillagerData.canLevelUp(level)` и
/// `Xp >= NEXT_LEVEL_XP_THRESHOLDS[level]` (за сделку — максимум один уровень).
fn should_increase_level(level: i32, xp: i32) -> bool {
    (1..5).contains(&level) && xp >= LEVEL_XP[level as usize]
}

fn item_cost_nbt<'a>(
    (item, count): (i32, i32),
    wants: u32,
    name_of: &dyn Fn(i32) -> &'a str,
) -> Tag {
    let mut c = Compound::new();
    let stack = Stack {
        item,
        count,
        damage: 0,
        extra: wants,
    };
    if wants != 0
        && let Some(components) = crate::stack_nbt::to_nbt(stack, name_of(item))
            .and_then(|mut full| full.remove("components"))
    {
        c.insert("components".into(), components);
    }
    c.insert("id".into(), Tag::String(name_of(item).to_owned()));
    c.insert("count".into(), Tag::Int(count));
    Tag::Compound(c)
}

fn uuid_ints(uuid: Uuid) -> Vec<i32> {
    let u = uuid.as_u128();
    (0..4)
        .rev()
        .map(|i| (u >> (32 * i)) as u32 as i32)
        .collect()
}

fn apply_villager_nbt(
    v: &mut Villager,
    c: &Compound,
    item: impl Fn(&str) -> Option<i32>,
    max_stack: impl Fn(i32) -> i32,
) {
    if let Some(Tag::IntArray(u)) = c.get("UUID")
        && u.len() == 4
    {
        v.uuid = Uuid::from_u128(u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128));
    }
    if let Some(Tag::Compound(data)) = c.get("VillagerData") {
        if let Some(Tag::String(kind)) = data.get("type") {
            v.kind.clone_from(kind);
        }
        if let Some(Tag::String(profession)) = data.get("profession") {
            v.profession.clone_from(profession);
        }
        if let Some(level) = data.get("level").and_then(Tag::as_i64) {
            v.level = (level as i32).clamp(1, 5);
        }
    }
    if let Some(xp) = c.get("Xp").and_then(Tag::as_i64) {
        // `VillagerData.level` — отдельное поле; `Xp` его не пересчитывает.
        v.xp = xp.max(0) as i32;
    }
    if let Some(Tag::Compound(offers)) = c.get("Offers")
        && let Some(Tag::List(recipes)) = offers.get("Recipes")
    {
        let parsed: Vec<Offer> = recipes
            .iter()
            .filter_map(|r| {
                let Tag::Compound(r) = r else { return None };
                let cost = |tag: &Tag| -> Option<((i32, i32), u32)> {
                    let Tag::Compound(c) = tag else { return None };
                    let Tag::String(id) = c.get("id")? else {
                        return None;
                    };
                    let found = item(id)?;
                    let count = c.get("count").and_then(Tag::as_i64).unwrap_or(1) as i32;
                    let wants = if c.contains_key("components") {
                        crate::stack_nbt::from_nbt(c, &item)?.extra
                    } else {
                        0
                    };
                    Some(((found, count), wants))
                };
                let (buy, want_a) = cost(r.get("buy")?)?;
                let (buy_b, want_b) = r.get("buyB").and_then(cost).unzip();
                let sell_tag = r.get("sell")?;
                let Tag::Compound(sell_c) = sell_tag else {
                    return None;
                };
                let sell = crate::stack_nbt::from_nbt(sell_c, &item)?;
                Some(Offer {
                    buy,
                    buy_b,
                    wants: [want_a, want_b.unwrap_or(0)],
                    sell,
                    uses: r.get("uses").and_then(Tag::as_i64).unwrap_or(0) as i32,
                    max_uses: r.get("maxUses").and_then(Tag::as_i64).unwrap_or(4) as i32,
                    xp: r.get("xp").and_then(Tag::as_i64).unwrap_or(1) as i32,
                    price_mul: match r.get("priceMultiplier") {
                        Some(Tag::Float(f)) => *f,
                        Some(Tag::Double(f)) => *f as f32,
                        _ => 0.0,
                    },
                    demand: r.get("demand").and_then(Tag::as_i64).unwrap_or(0) as i32,
                    special_price: r.get("specialPrice").and_then(Tag::as_i64).unwrap_or(0) as i32,
                    max_stack: max_stack(buy.0).max(1),
                    reward_exp: r
                        .get("rewardExp")
                        .and_then(Tag::as_i64)
                        .is_none_or(|v| v != 0),
                    ignore_discounts: r
                        .get("Paper.IgnoreDiscounts")
                        .and_then(Tag::as_i64)
                        .is_some_and(|v| v != 0),
                })
            })
            .collect();
        if !parsed.is_empty() {
            v.offers = parsed;
        }
    }
    if let Some(age) = c.get("Age").and_then(Tag::as_i64) {
        v.age = age as i32;
    }
    if let Some(Tag::Byte(food)) = c.get("FoodLevel") {
        v.food_level = i32::from(*food);
    }
    if let Some(Tag::List(items)) = c.get("Inventory") {
        // `/data merge` заменяет список, а не дополняет его.
        v.inventory = [None; 8];
        for entry in items {
            let Tag::Compound(e) = entry else { continue };
            let Some(slot) = e.get("Slot").and_then(Tag::as_i64) else {
                continue;
            };
            if !(0..8).contains(&slot) {
                continue;
            }
            if let Some(stack) = crate::stack_nbt::from_nbt(e, &item) {
                v.inventory[slot as usize] = Some(stack);
            }
        }
    }
    if let Some(Tag::List(gossips)) = c.get("Gossips") {
        for entry in gossips {
            let Tag::Compound(e) = entry else { continue };
            let Some(Tag::IntArray(target)) = e.get("Target") else {
                continue;
            };
            if target.len() != 4 {
                continue;
            }
            let Some(Tag::String(kind)) = e.get("Type") else {
                continue;
            };
            let Some(kind) = GossipType::from_name(kind) else {
                continue;
            };
            let Some(value) = e.get("Value").and_then(Tag::as_i64) else {
                continue;
            };
            let uuid = ((target[0] as u32 as u128) << 96)
                | ((target[1] as u32 as u128) << 64)
                | ((target[2] as u32 as u128) << 32)
                | (target[3] as u32 as u128);
            v.gossips.entry(uuid).or_insert([0; 5])[kind.id()] =
                (value as i32).clamp(0, kind.max());
        }
    }
    if let Some(Tag::String(n)) = c.get("CustomName") {
        v.custom_name = Some(n.clone());
    }
    if let Some(delay) = c.get("DespawnDelay").and_then(Tag::as_i64) {
        v.despawn_delay = delay.max(0) as i32;
    }
    if let Some(t) = c.get("WanderTarget") {
        let nums = match t {
            Tag::IntArray(a) => (a.len() == 3).then(|| [a[0], a[1], a[2]]),
            Tag::List(list) if list.len() == 3 => {
                let mut out = [0i32; 3];
                let mut ok = true;
                for (dst, item) in out.iter_mut().zip(list) {
                    match item.as_i64() {
                        Some(n) => *dst = n as i32,
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                ok.then_some(out)
            }
            _ => None,
        };
        if let Some(nums) = nums {
            v.wander_target = Some(nums);
        }
    }
    if let Some(last) = c.get("LastRestock").and_then(Tag::as_i64) {
        v.last_restock = last;
    }
    if let Some(n) = c.get("RestocksToday").and_then(Tag::as_i64) {
        v.restocks_today = n as i32;
    }
    if let Some(last) = c.get("LastWorkedAtPoi").and_then(Tag::as_i64) {
        v.last_worked_at = last;
    }
    if let Some(Tag::Byte(p)) = c.get("PersistenceRequired") {
        v.persistent = *p != 0;
    }
    if let Some(Tag::Byte(p)) = c.get("NoAI") {
        v.no_ai = *p != 0;
    }
    if let Some(Tag::List(rot)) = c.get("Rotation")
        && let Some(Tag::Float(yaw)) = rot.first()
    {
        v.yaw = *yaw;
    }
    if let Some(Tag::IntArray(u)) = c.get("UUID")
        && u.len() == 4
    {
        v.uuid = Uuid::from_u128(u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128));
    }
}

/// `ContextIntProvider`: число для `set_random_dyes` и длительности эффекта
/// подозрительного супа.
fn sample_int(provider: &chunkwake_data::trades::IntProvider, rng: &mut impl Rng) -> i32 {
    use chunkwake_data::trades::IntProvider;
    match provider {
        IntProvider::Constant(n) => *n,
        IntProvider::Uniform { min, max } => rng.gen_range(*min..=*max),
        IntProvider::Binomial { n, p } => {
            let mut hits = 0;
            for _ in 0..(*n).max(0) {
                if rng.gen_range(0.0..1.0f32) < *p {
                    hits += 1;
                }
            }
            hits
        }
        IntProvider::Add(list) => list.iter().map(|p| sample_int(p, rng)).sum(),
    }
}

/// `DyedItemColor.applyDyes`: средний цвет красителей и ванильное осветление.
fn mix_dyes(existing: Option<i32>, dyes: &[i32]) -> Option<i32> {
    fn add(rgb: i32, sums: &mut [i32; 3], count: &mut i32, max_sum: &mut i32) {
        let r = (rgb >> 16) & 0xff;
        let g = (rgb >> 8) & 0xff;
        let b = rgb & 0xff;
        sums[0] += r;
        sums[1] += g;
        sums[2] += b;
        *max_sum += r.max(g).max(b);
        *count += 1;
    }
    let (mut sums, mut count, mut max_sum) = ([0i32; 3], 0i32, 0i32);
    if let Some(rgb) = existing {
        add(rgb, &mut sums, &mut count, &mut max_sum);
    }
    for &rgb in dyes {
        add(rgb, &mut sums, &mut count, &mut max_sum);
    }
    if count == 0 {
        return None;
    }
    let avg = [sums[0] / count, sums[1] / count, sums[2] / count];
    let f = max_sum as f32 / count as f32;
    let f1 = avg[0].max(avg[1]).max(avg[2]) as f32;
    let scale = if f1 > 0.0 { f / f1 } else { 0.0 };
    let channel = |c: i32| (c as f32 * scale) as i32;
    Some((channel(avg[0]) << 16) | (channel(avg[1]) << 8) | channel(avg[2]))
}

/// `MobEffect.isInstantaneous`: у мгновенных эффектов длительность в секундах
/// не переводится в тики.
fn is_instant_effect(name: &str) -> bool {
    matches!(
        name,
        "minecraft:instant_health" | "minecraft:instant_damage"
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn dyed_color_mixes_like_vanilla() {
        use chunkwake_data::trades::IntProvider;
        // Один краситель на чистой броне не меняется.
        assert_eq!(super::mix_dyes(None, &[0xB02E26]), Some(0xB02E26));
        // Повторный краситель того же цвета не меняет уже нанесённый.
        assert_eq!(super::mix_dyes(Some(0xB02E26), &[0xB02E26]), Some(0xB02E26));
        // Нет красителей — компонента нет.
        assert_eq!(super::mix_dyes(None, &[]), None);
        // Смесь двух цветов остаётся в 24-битном диапазоне и отличается от
        // обоих исходных.
        let mixed = super::mix_dyes(None, &[0xF9FFFE, 0x1D1D21]).unwrap();
        assert!((0..=0xff).contains(&(mixed >> 16 & 0xff)));
        assert!((0..=0xff).contains(&(mixed >> 8 & 0xff)));
        assert!((0..=0xff).contains(&(mixed & 0xff)));
        assert_ne!(mixed, 0xF9FFFE);
        assert_ne!(mixed, 0x1D1D21);

        let mut rng = rand::thread_rng();
        assert_eq!(super::sample_int(&IntProvider::Constant(3), &mut rng), 3);
        assert_eq!(
            super::sample_int(
                &IntProvider::Add(vec![IntProvider::Constant(1), IntProvider::Constant(2)]),
                &mut rng
            ),
            3
        );
        assert_eq!(
            super::sample_int(&IntProvider::Uniform { min: 2, max: 2 }, &mut rng),
            2
        );
        assert!(super::is_instant_effect("minecraft:instant_health"));
        assert!(!super::is_instant_effect("minecraft:poison"));
    }

    #[test]
    fn trader_flees_eight_blocks_away_from_threats() {
        assert_eq!(
            super::trader_flee_target([0.0, 64.0, 0.0], [4.0, 64.0, 0.0]),
            [-8.0, 64.0, 0.0]
        );
        use crate::mobs::Species;
        assert!(super::trader_avoids(Species::Zombie));
        assert!(super::trader_avoids(Species::Pillager));
        assert!(super::trader_avoids(Species::Vex));
        assert!(!super::trader_avoids(Species::Cow));
    }

    #[test]
    fn wandering_trader_spawner_waits_twenty_four_thousand_ticks() {
        let mut st = WanderState::new();
        let mut attempts = Vec::new();
        for tick in 1..=120_000 {
            if let Some(chance) = wander_check(&mut st) {
                attempts.push((tick, chance));
            }
        }
        assert_eq!(
            attempts,
            [
                (24000, 25),
                (48000, 50),
                (72000, 75),
                (96000, 75),
                (120000, 75)
            ]
        );
        // Успешный спавн сбрасывает шанс, как `setSpawnChance(25)`.
        st.spawn_chance = 25;
        let mut next = None;
        for tick in 1..=24000 {
            if let Some(chance) = wander_check(&mut st) {
                next = Some((tick, chance));
                break;
            }
        }
        assert_eq!(next, Some((24000, 25)));
    }

    #[test]
    fn hero_discount_matches_vanilla() {
        let mut offer = Offer {
            buy: (1, 20),
            buy_b: None,
            wants: [0; 2],
            sell: Stack::new(2, 1),
            uses: 0,
            max_uses: 12,
            xp: 2,
            price_mul: 0.05,
            demand: 0,
            special_price: 0,
            max_stack: 64,
            reward_exp: true,
            ignore_discounts: false,
        };
        offer.apply_special_prices(Some(0), 0);
        // floor(0.3 * 20) = 6.
        assert_eq!(offer.price(), 14);
        offer.apply_special_prices(Some(4), 0);
        // floor((0.3 + 4 * 0.0625) * 20) = 11.
        assert_eq!(offer.price(), 9);
        offer.apply_special_prices(None, 0);
        assert_eq!(offer.price(), 20);
        // Скидка не опускает цену ниже 1.
        let mut cheap = offer;
        cheap.buy.1 = 1;
        cheap.apply_special_prices(Some(0), 0);
        assert_eq!(cheap.price(), 1);
    }

    #[test]
    fn offer_price_clamps_to_item_max_stack() {
        // `getModifiedCostCount`: clamp(1..=getMaxStackSize()) — 16 для жемчуга.
        let mut offer = Offer {
            buy: (1, 10),
            buy_b: None,
            wants: [0; 2],
            sell: Stack::new(2, 1),
            uses: 0,
            max_uses: 12,
            xp: 2,
            price_mul: 0.05,
            demand: 200,
            special_price: 0,
            max_stack: 16,
            reward_exp: true,
            ignore_discounts: false,
        };
        assert_eq!(offer.price(), 16);
        offer.max_stack = 64;
        assert_eq!(offer.price(), 64);
        offer.demand = 0;
        assert_eq!(offer.price(), 10);
    }

    #[test]
    fn gossip_merge_decay_and_reputation() {
        let mut offer = Offer {
            buy: (1, 20),
            buy_b: None,
            wants: [0; 2],
            sell: Stack::new(2, 1),
            uses: 0,
            max_uses: 12,
            xp: 2,
            price_mul: 0.05,
            demand: 0,
            special_price: 0,
            max_stack: 64,
            reward_exp: true,
            ignore_discounts: false,
        };
        // Один трейд: trading = 2, репутация +2, скидка floor(0.1) = 0.
        offer.apply_special_prices(None, 2);
        assert_eq!(offer.price(), 20);
        // Удар по жителю: minor_negative = 25, репутация -25,
        // +floor(25*0.05) = +2 к цене.
        offer.apply_special_prices(None, -25);
        assert_eq!(offer.price(), 22);
        assert_eq!(offer.special_price, 2);

        let mut v = Villager {
            pos: [0.0; 3],
            yaw: 0.0,
            uuid: Uuid::nil(),
            trader: TraderKind::Villager,
            kind: "minecraft:plains".into(),
            profession: "minecraft:farmer".into(),
            level: 1,
            xp: 0,
            offers: vec![offer],
            despawn_delay: 0,
            wander_target: None,
            last_restock: 0,
            restocks_today: 0,
            last_restock_check_day: 0,
            restock_due: false,
            job_site: None,
            potential_job_site: None,
            potential_job_since: 0,
            last_job_check: 0,
            failed_job_pois: std::collections::HashMap::new(),
            custom_name: None,
            persistent: true,
            gift_timer: 600,
            gift_wait: None,
            gossips: BTreeMap::new(),
            last_gossip_decay: 0,
            last_traded_player: None,
            health: 20.0,
            effects: Vec::new(),
            activity: Activity::Idle,
            home: None,
            move_target: None,
            move_speed: 0.0,
            move_close: 1,
            path_cooldown: 0,
            walk_deadline: 0,
            walk_target_cell: None,
            sent_pos: [0; 3],
            no_ai: false,
            wander_timer: 0,
            last_home_check: 0,
            sleeping: None,
            pose: 0,
            sleep_cooldown: 0,
            doors_to_close: Vec::new(),
            meeting_point: None,
            interaction_target: None,
            last_gossip_time: 0,
            last_hurt_at: None,
            last_hurt_entity: None,
            hurt_time: 0,
            hurt_by: false,
            hurt_entity: None,
            hurt_from: None,
            nearest_hostile: None,
            hurt_scan_at: 0,
            hostile_scan_at: 0,
            panicking: false,
            age: 0,
            tick_count: 0,
            food_level: 0,
            tag_target: None,
            raid_phase: RaidPhase::None,
            hiding_place: None,
            nearest_bed: None,
            jump_left: 0,
            jump_cooldown: 0,
            jump_phase: 0,
            jump_base_y: 0.0,
            jump_target: None,
            jump_reach: 0,
            last_bed_check: 0,
            airborne: false,
            fall_speed: 0.0,
            fallen: 0.0,
            farm_target: None,
            farm_cooldown: 0,
            last_bonemeal: 0,
            cat_target: None,
            cat_timer: 0,
            work_goal: WorkGoal::WorkAtPoi,
            idle_goal: IdleGoal::Stroll,
            meet_goal: MeetGoal::Socialize,
            rest_goal: RestGoal::DoNothing,
            work_active: false,
            work_cooldown: 0,
            last_worked_at: 0,
            pickup_target: None,
            stroll_cooldown: 0,
            farm_valid: Vec::new(),
            farm_deadline: 0,
            bonemeal_holding: false,
            branch_timer: 0,
            look_at: None,
            look_timer: 0,
            player_target: None,
            goal_timer: 0,
            breed_target: None,
            breed_partner: None,
            breed_until: 0,
            courted: None,
            door_node: None,
            door_cooldown: 0,
            inventory: [None; 8],
            show_player: None,
            show_end: 0,
            show_items: Vec::new(),
            show_index: 0,
            show_cycle: 0,
            show_timer: 0,
            show_sent: None,
            show_held: None,
            ambient_timer: 0,
            trading_player: None,
            trading_follow: false,
            last_slept: 0,
            last_woken: 0,
            golem_seen: 0,
            path_from: None,
            path_to: None,
            nav_path: Vec::new(),
            nav_goal: None,
            nav_repath: 0,
            cant_reach_target: None,
            cant_reach_since: 0,
            last_zombie_hit: 0,
            bell_hide_until: 0,
            hide_counter: 0,
            celebrate_until: 0,
            last_home_scan: 0,
            failed_homes: std::collections::HashMap::new(),
        };
        let player = Uuid::from_u128(7);
        let target = player.as_u128();
        v.add_gossip(target, GossipType::Trading, 2);
        assert_eq!(v.reputation(target), 2);
        // `MINOR_NEGATIVE` +25 при весе -1.
        v.add_gossip(target, GossipType::MinorNegative, 25);
        assert_eq!(v.reputation(target), 2 - 25);
        // Предел `TRADING` = 25.
        for _ in 0..20 {
            v.add_gossip(target, GossipType::Trading, 2);
        }
        assert_eq!(v.gossips[&target][GossipType::Trading.id()], 25);
        // Спад раз в 24000 тиков: trading 25 -> 23, minor_negative 25 -> 5.
        v.last_gossip_decay = 1;
        v.maybe_decay_gossip(24_001);
        assert_eq!(v.gossips[&target][GossipType::Trading.id()], 23);
        assert_eq!(v.gossips[&target][GossipType::MinorNegative.id()], 5);
        // Повторный спад убирает записи со значением < 2.
        v.maybe_decay_gossip(48_002);
        assert_eq!(v.gossips[&target][GossipType::Trading.id()], 21);
        assert_eq!(v.gossips[&target][GossipType::MinorNegative.id()], 0);
        // `ZOMBIE_VILLAGER_CURED`: major_positive +20 и minor_positive +25.
        let curer = Uuid::from_u128(8);
        v.cured_by(curer.as_u128());
        assert_eq!(
            v.gossips[&curer.as_u128()][GossipType::MajorPositive.id()],
            20
        );
        assert_eq!(
            v.gossips[&curer.as_u128()][GossipType::MinorPositive.id()],
            25
        );
        assert_eq!(v.reputation(curer.as_u128()), 5 * 20 + 25);

        // `restock`/`catchUpDemand` с отменённым `VillagerReplenishTradeEvent`:
        // спрос считается до сброса uses, событие решает судьбу uses.
        v.offers[0].uses = 5;
        v.offers[0].max_uses = 12;
        v.offers[0].demand = 10;
        v.last_restock = 0;
        v.last_restock_check_day = 10;
        v.restocks_today = 0;
        let mut calls = 0;
        restock_trades(
            &mut v,
            11 * 24_000,
            &mut |_, _| {
                calls += 1;
                true
            },
            &mut |_| {},
        );
        assert_eq!(calls, 2, "catchUpDemand + restock");
        assert_eq!(v.offers[0].uses, 5, "отменённое событие не сбрасывает uses");
        assert_eq!(v.offers[0].demand, 4);
        assert_eq!(v.restocks_today, 1);
        assert_eq!(v.last_restock, 11 * 24_000);
        // Разрешённое событие сбрасывает uses и не запускает второй restock.
        v.offers[0].uses = 5;
        v.offers[0].max_uses = 12;
        v.offers[0].demand = 0;
        v.last_restock = 0;
        v.restocks_today = 0;
        restock_trades(&mut v, 11 * 24_000, &mut |_, _| false, &mut |_| {});
        assert_eq!(v.offers[0].uses, 0);
        assert_eq!(v.restocks_today, 0);
    }

    #[test]
    fn replenish_event_payload_has_offer_and_entity() {
        let o = Offer {
            buy: (1, 20),
            buy_b: Some((2, 1)),
            wants: [0; 2],
            sell: Stack::new(3, 1),
            uses: 2,
            max_uses: 12,
            xp: 5,
            price_mul: 0.05,
            demand: 3,
            special_price: -4,
            max_stack: 64,
            reward_exp: true,
            ignore_discounts: true,
        };
        let arg = replenish_event_arg(
            "minecraft:overworld",
            42,
            Uuid::from_u128(7),
            "minecraft:villager",
            [10.5, 64.0, -3.25],
            90.0,
            &o,
            |id| match id {
                1 => "minecraft:wheat",
                2 => "minecraft:emerald",
                3 => "minecraft:bread",
                _ => "?",
            },
        );
        assert_eq!(
            arg,
            "minecraft:overworld\n42 00000000-0000-0000-0000-000000000007 minecraft:villager \
             10.500000 64.000000 -3.250000 90.0000\n\
             2 12 5 0.05 3 -4 1 1\n\
             minecraft:wheat 20\nminecraft:emerald 1\nminecraft:bread 1"
        );
    }

    #[test]
    fn acquire_poi_scan_has_jitter() {
        assert_eq!(next_poi_scan(100, 0), 120);
        assert_eq!(next_poi_scan(100, 19), 139);
        assert_eq!(next_poi_scan(100, 20), 120);
        // Первый скан — 0..19 тиков, затем 20..39.
        assert_eq!(first_poi_scan(100, 0), 100);
        assert_eq!(first_poi_scan(100, 19), 119);
        assert_eq!(first_poi_scan(100, 20), 100);
    }

    #[test]
    fn closest_home_scan_throttle_and_distance() {
        // `lastScanTime` с 0: первый скан не раньше 20-го тика.
        assert!(!home_scan_ready(0, 5));
        assert!(!home_scan_ready(0, 19));
        assert!(home_scan_ready(0, 20));
        assert!(!home_scan_ready(100, 119));
        assert!(home_scan_ready(100, 120));
        // `OK_DISTANCE_SQR = 4` по `BlockPos.distSqr`.
        assert!(!home_distance_ok(4));
        assert!(home_distance_ok(5));
        assert_eq!(block_dist_sqr([0, 64, 0], [2, 64, 0]), 4);
        assert_eq!(block_dist_sqr([0, 64, 0], [1, 65, 1]), 3);
        // `extraPredicate`: закэшированные и 5-й новый дом не берутся.
        assert!(home_cache_accepts(false, 0));
        assert!(home_cache_accepts(false, 3));
        assert!(!home_cache_accepts(false, 4));
        assert!(!home_cache_accepts(true, 0));
    }

    #[test]
    fn poi_ticket_limits_match_poi_types() {
        // `PoiType.maxTickets`: колокол 32, кровать/работа 1.
        assert_eq!(poi_max_tickets("minecraft:meeting"), 32);
        assert_eq!(poi_max_tickets("minecraft:home"), 1);
        assert_eq!(poi_max_tickets("minecraft:farmer"), 1);
        assert_eq!(poi_max_tickets("minecraft:librarian"), 1);
    }

    #[test]
    fn meeting_and_home_approach_thresholds() {
        // `SetWalkTargetFromBlockMemory(MEETING_POINT, …, 6, 100, 200)`.
        assert_eq!(meet_approach(6), 0);
        assert_eq!(meet_approach(7), 1);
        assert_eq!(meet_approach(100), 1);
        assert_eq!(meet_approach(101), 2);
        assert_eq!(block_manhattan([0, 64, 0], [3, 65, 4]), 8);
        // `SetWalkTargetFromBlockMemory(HOME, …, 1, 150, 1200)`.
        assert_eq!(home_approach(1), 0);
        assert_eq!(home_approach(2), 1);
        assert_eq!(home_approach(150), 1);
        assert_eq!(home_approach(151), 2);
    }

    #[test]
    fn breeding_digests_twelve_food() {
        // `Villager.digestFood(12)` после `eatUntilFull`.
        assert_eq!(digest_food(12), 0);
        assert_eq!(digest_food(20), 8);
        assert_eq!(digest_food(0), -12);
    }

    #[test]
    fn walk_speed_uses_behavior_value_or_default() {
        use TraderKind::{Villager, Wandering};
        assert_eq!(walk_modifier(0.0, Villager), 0.5);
        assert_eq!(walk_modifier(0.0, Wandering), 0.35);
        assert_eq!(walk_modifier(0.75, Villager), 0.75);
        // Установившийся ход ванили: прогулка 2.7 блока в секунду, паника 6.1.
        assert!((walk_blocks(Villager, 0.5) - 0.1349).abs() < 1e-3);
        assert!((walk_blocks(Villager, 0.75) - 0.3035).abs() < 1e-3);
        assert!((walk_blocks(Wandering, 0.35) - 0.1296).abs() < 1e-3);
    }

    #[test]
    fn move_to_target_sink_reach_and_stuck_cooldown() {
        // `reachedTarget`: Манхэттен <= closeEnoughDist.
        assert!(walk_target_reached(0, 0));
        assert!(walk_target_reached(9, 9));
        assert!(!walk_target_reached(10, 9));
        // `stop`: `remainingCooldown = random.nextInt(40)`.
        assert_eq!(stuck_path_cooldown(0), 0);
        assert_eq!(stuck_path_cooldown(39), 39);
        assert_eq!(stuck_path_cooldown(40), 0);
        assert_eq!(stuck_path_cooldown(100), 20);
        // `Behavior.endTimestamp`: 150..250 тиков (150 + random(101)).
        assert_eq!(walk_window_end(100, 0), 250);
        assert_eq!(walk_window_end(100, 100), 350);
        assert_eq!(walk_window_end(100, 101), 250);
        // `canStillUse`: смена блока цели останавливает сессию.
        assert!(!walk_target_changed(None, [1, 2, 3]));
        assert!(walk_target_changed(Some([1, 2, 3]), [1, 2, 4]));
        assert!(!walk_target_changed(Some([1, 2, 3]), [1, 2, 3]));
    }

    #[test]
    fn bonemeal_sessions_every_tenth_tick_and_160_cooldown() {
        // `UseBonemeal.checkExtraStartConditions`.
        assert!(!bonemeal_ready(11, 0));
        assert!(bonemeal_ready(10, 0));
        assert!(bonemeal_ready(100, 0));
        assert!(!bonemeal_ready(160, 10));
        assert!(bonemeal_ready(170, 10));
    }

    #[test]
    fn farm_action_delay_matches_vanilla() {
        assert_eq!(farm_action_delay(WorkGoal::Harvest), 20);
        assert_eq!(farm_action_delay(WorkGoal::UseBonemeal), 40);
        assert_eq!(farm_action_delay(WorkGoal::WorkAtPoi), 20);
        // `timeWorkedSoFar`: 200 тиков Harvest, 80 — UseBonemeal.
        assert_eq!(farm_session_ticks(WorkGoal::Harvest), 200);
        assert_eq!(farm_session_ticks(WorkGoal::UseBonemeal), 80);
        assert_eq!(farm_session_ticks(WorkGoal::WorkAtPoi), 200);
        // `HarvestFarmland.start`: `gameTime > nextOkStartTime` (строго);
        // `UseBonemeal.tick`: `gameTime >= nextWorkCycleTime`.
        assert!(!farm_work_ready(0, 0, WorkGoal::Harvest));
        assert!(!farm_work_ready(20, 20, WorkGoal::Harvest));
        assert!(farm_work_ready(21, 20, WorkGoal::Harvest));
        assert!(farm_work_ready(20, 20, WorkGoal::UseBonemeal));
        assert!(!farm_work_ready(19, 20, WorkGoal::UseBonemeal));
    }

    #[test]
    fn farm_targets_are_sampled_uniformly() {
        assert_eq!(random_target(&[]), None);
        let one = [[1, 64, 2]];
        assert_eq!(random_target(&one), Some([1, 64, 2]));
        // `validFarmlandAroundVillager.remove(aboveFarmlandPos)`.
        let mut valid = vec![[1, 64, 2], [2, 64, 2], [3, 64, 2]];
        drop_farm_target(&mut valid, [2, 64, 2]);
        assert_eq!(valid, vec![[1, 64, 2], [3, 64, 2]]);
        drop_farm_target(&mut valid, [9, 64, 9]);
        assert_eq!(valid.len(), 2);
    }

    #[test]
    fn bonemeal_holds_item_only_during_session() {
        assert!(bonemeal_should_hold(
            WorkGoal::UseBonemeal,
            Activity::Work,
            true
        ));
        // Сессия кончилась (`timeWorkedSoFar >= 80`).
        assert!(!bonemeal_should_hold(
            WorkGoal::UseBonemeal,
            Activity::Work,
            false
        ));
        // `stop` при смене активности.
        assert!(!bonemeal_should_hold(
            WorkGoal::UseBonemeal,
            Activity::Idle,
            true
        ));
        assert!(!bonemeal_should_hold(
            WorkGoal::Harvest,
            Activity::Work,
            true
        ));
    }

    #[test]
    fn home_scan_and_sleep_cooldowns_match_vanilla() {
        // `lastScanTime = now + nextInt(20)` — следующий скан через 20..40.
        assert_eq!(next_home_scan(100, 0), 100);
        assert_eq!(next_home_scan(100, 19), 119);
        // `SleepInBed`: после `LAST_WOKEN` 100 тиков нельзя лечь.
        assert!(sleep_allowed(0, 50));
        assert!(!sleep_allowed(100, 101));
        assert!(!sleep_allowed(100, 199));
        assert!(sleep_allowed(100, 200));
        // `SleepInBed.start`: `gameTime > nextOkStartTime` (строго).
        assert!(!sleep_start_ready(140, 140));
        assert!(sleep_start_ready(141, 140));
    }

    #[test]
    fn yield_jobsite_only_to_free_professional_neighbor() {
        let site = [10, 64, 10];
        // Профессия принимает точку, нет potential/job, путь есть.
        assert!(receiver_wants_jobsite(true, false, None, site, true));
        // Профессия не принимает тип точки.
        assert!(!receiver_wants_jobsite(false, false, None, site, true));
        // У получателя уже есть POTENTIAL_JOB_SITE.
        assert!(!receiver_wants_jobsite(true, true, None, site, true));
        // Нет job, но путь недостижим.
        assert!(!receiver_wants_jobsite(true, false, None, site, false));
        // `JOB_SITE` совпадает с точкой — достаточно (путь не нужен).
        assert!(receiver_wants_jobsite(true, false, Some(site), site, false));
        // `JOB_SITE` другой — не подходит.
        assert!(!receiver_wants_jobsite(
            true,
            false,
            Some([0, 64, 0]),
            site,
            true
        ));
    }

    #[test]
    fn potential_job_times_out_after_1200_ticks() {
        // `since = 0` — поведение ещё не стартовало, таймаута нет.
        assert!(!potential_job_expired(0, 5000));
        assert!(!potential_job_expired(100, 1299));
        // `gameTime > endTimestamp`: ровно 1200 ещё не таймаут.
        assert!(!potential_job_expired(100, 1300));
        assert!(potential_job_expired(100, 1301));
    }

    /// `WorkAtPoi` держит жителя у блока 60 тиков, а не до конца смены.
    #[test]
    fn work_at_poi_times_out() {
        assert!(!work_shift_over(160, 100));
        assert!(work_shift_over(161, 100));
    }

    /// Цель прогулки не считается дорогой к работе, клетка у блока — считается.
    #[test]
    fn walk_target_beside_the_job_block_is_kept() {
        let site = [9, -60, 4];
        assert!(beside_job([8.5, -60.0, 4.5], site));
        assert!(beside_job([9.5, -59.0, 4.5], site));
        assert!(!beside_job([8.5, -60.0, 3.5], site));
        assert!(!beside_job([-3.2, -60.0, 1.0], site));
    }

    #[test]
    fn potential_job_walk_only_in_idle_work_play() {
        // `GoToPotentialJobSite.checkExtraStartConditions`.
        assert!(potential_job_walk_allowed(Activity::Idle));
        assert!(potential_job_walk_allowed(Activity::Work));
        assert!(potential_job_walk_allowed(Activity::Play));
        assert!(!potential_job_walk_allowed(Activity::Meet));
        assert!(!potential_job_walk_allowed(Activity::Rest));
    }

    #[test]
    fn job_retry_grows_linearly_and_expires() {
        // `JitteredLinearRetry`: 40 + random(40), рост до 400.
        let mut retry = JobRetry::new(100);
        assert!((40..80).contains(&retry.delay));
        assert_eq!(retry.next, 100 + i64::from(retry.delay));
        assert!(retry.still_valid(100));
        assert!(retry.still_valid(499));
        assert!(!retry.still_valid(500));
        assert!(!retry.should_retry(100));
        assert!(retry.should_retry(retry.next));
        let before = retry.delay;
        retry.mark_attempt(retry.next);
        assert!(retry.delay >= before + 40 && retry.delay <= 400);
        for _ in 0..20 {
            retry.mark_attempt(retry.next);
        }
        assert_eq!(retry.delay, 400);
    }

    #[test]
    fn reset_profession_only_for_initial_levels() {
        assert!(should_reset_profession("minecraft:farmer", 0, 1));
        assert!(!should_reset_profession("minecraft:none", 0, 1));
        assert!(!should_reset_profession("minecraft:nitwit", 0, 1));
        assert!(!should_reset_profession("minecraft:farmer", 1, 1));
        assert!(!should_reset_profession("minecraft:farmer", 0, 2));
    }

    #[test]
    fn profession_assignment_only_for_unemployed() {
        assert!(should_assign_profession("minecraft:none"));
        assert!(!should_assign_profession("minecraft:farmer"));
        assert!(!should_assign_profession("minecraft:librarian"));
    }

    #[test]
    fn look_weights_match_full_look_behavior() {
        assert_eq!(look_category_weight(crate::mobs::Category::Creature), 1);
        assert_eq!(look_category_weight(crate::mobs::Category::Monster), 1);
        assert_eq!(look_category_weight(crate::mobs::Category::WaterAmbient), 1);
        assert_eq!(look_category_weight(crate::mobs::Category::Ambient), 0);
    }

    #[test]
    fn composter_bread_and_fill_rules() {
        assert_eq!(bread_from_wheat(0, 9), 3);
        assert_eq!(bread_from_wheat(36, 9), 3);
        assert_eq!(bread_from_wheat(37, 9), 0);
        assert_eq!(bread_from_wheat(0, 8), 2);
        assert_eq!(compost_chance("minecraft:wheat_seeds"), Some(0.3));
        assert_eq!(compost_chance("minecraft:wheat"), Some(0.5));
        assert_eq!(compost_chance("minecraft:stone"), None);
        // `Compostable`: уровень 0 — всегда +1, иначе шанс процента.
        assert!(composter_raises(0, 0.0, 0.99));
        assert!(composter_raises(1, 0.3, 0.29));
        assert!(!composter_raises(1, 0.3, 0.3));
    }

    #[test]
    fn composter_keeps_ten_of_each_seed_and_caps_budget() {
        // Первые 10 семян типа остаются в инвентаре.
        assert_eq!(compost_amount(0, 10, 20), 0);
        assert_eq!(compost_amount(0, 15, 20), 5);
        // Сумма по слотам: 6 + 6 → избыток 2.
        assert_eq!(compost_amount(6, 6, 20), 2);
        // Бюджет 20 попыток на всю сессию.
        assert_eq!(compost_amount(0, 50, 20), 20);
        assert_eq!(compost_amount(0, 50, 5), 5);
    }

    #[test]
    fn plantable_seeds_map_to_crops() {
        assert_eq!(
            plantable_crop("minecraft:wheat_seeds"),
            Some(("minecraft:wheat_seeds", "minecraft:wheat"))
        );
        assert_eq!(
            plantable_crop("minecraft:carrot"),
            Some(("minecraft:carrot", "minecraft:carrots"))
        );
        assert_eq!(
            plantable_crop("minecraft:potato"),
            Some(("minecraft:potato", "minecraft:potatoes"))
        );
        assert_eq!(
            plantable_crop("minecraft:beetroot_seeds"),
            Some(("minecraft:beetroot_seeds", "minecraft:beetroots"))
        );
        assert_eq!(plantable_crop("minecraft:bone_meal"), None);
    }

    #[test]
    fn composter_produce_drops_above_the_block() {
        // `Vec3.atLowerCornerWithOffset(pos, 0.5, 1.01, 0.5)`.
        let p = composter_produce_origin([10, 64, 10], 0.5, 0.5);
        assert!((p[0] - 10.5).abs() < 1e-9);
        assert!((p[1] - 65.01).abs() < 1e-9);
        assert!((p[2] - 10.5).abs() < 1e-9);
        // `offsetRandomXZ(0.7)`: (roll - 0.5) * 0.7 → ±0.35.
        let p = composter_produce_origin([10, 64, 10], 0.0, 1.0);
        assert!((p[0] - (10.5 - 0.35)).abs() < 1e-9);
        assert!((p[2] - (10.5 + 0.35)).abs() < 1e-9);
    }

    #[test]
    fn hurt_by_lives_for_forty_ticks_after_damage() {
        // `LivingEntity.getLastDamageSource(40)`: `gameTime - stamp <= 40`.
        assert!(hurt_by_present(500, Some(460)));
        assert!(hurt_by_present(500, Some(480)));
        assert!(!hurt_by_present(501, Some(460)));
        assert!(!hurt_by_present(40, None));
    }

    #[test]
    fn villager_calms_down_when_the_attacker_walks_away() {
        let me = [0.0, 64.0, 0.0];
        assert!(still_scared(me, true, None, None));
        assert!(still_scared(me, false, Some([15.0, 64.0, 0.0]), None));
        assert!(still_scared(me, false, None, Some([6.0, 64.0, 0.0])));
        assert!(!still_scared(me, false, None, Some([6.1, 64.0, 0.0])));
        assert!(!still_scared(me, false, None, None));
    }

    #[test]
    fn raid_victory_celebrates_for_600_ticks() {
        assert_eq!(celebrate_window(1000), 1600);
        // `TriggerGate.triggerOneShuffled`: 5/7 — `MoveToSkySeeingSpot`,
        // 2/7 — `VillageBoundRandomStroll`.
        assert!(victory_first_goal(0));
        assert!(victory_first_goal(4));
        assert!(!victory_first_goal(5));
        assert!(!victory_first_goal(6));
        assert!(victory_first_goal(7));
    }

    #[test]
    fn locate_hiding_place_prefers_close_home() {
        // `LocateHidingPlace.create(32, speed, 2)`: поиск — 3 блока, приём < 2.
        assert_eq!(hiding_search_radius(2), 3);
        assert_eq!(hiding_search_radius(1), 2);
        let pos = [0.5, 64.0, 0.5];
        // Дом (1,64,0): центр (1.5,64.5,0.5) → √1.25 ≈ 1.118 < 2.
        assert!(hiding_near_enough(pos, [1, 64, 0], 2.0));
        // Дом (2,64,0): √4.25 ≈ 2.06 > 2 — уже случайный выбор.
        assert!(!hiding_near_enough(pos, [2, 64, 0], 2.0));
        // Рейдовый пакет: closeEnough 1.
        assert!(hiding_near_enough(pos, [0, 64, 0], 1.0));
        assert!(!hiding_near_enough(pos, [1, 64, 0], 1.0));
    }

    #[test]
    fn ring_bell_uses_5_percent_and_block_distance() {
        // `RingBell`: `nextFloat() > 0.95`.
        assert!(ring_bell_roll(0.951));
        assert!(!ring_bell_roll(0.95));
        assert!(!ring_bell_roll(0.0));
        // `BlockPos.closerThan(…, 3.0)`: по координатам блоков, строго меньше 3.
        assert!(block_closer_than([0, 64, 0], [2, 64, 1], 3.0));
        assert!(!block_closer_than([0, 64, 0], [3, 64, 0], 3.0));
        assert!(!block_closer_than([0, 64, 0], [0, 67, 0], 3.0));
        assert!(block_closer_than([0, 64, 0], [0, 66, 0], 3.0));
    }

    #[test]
    fn pre_raid_bell_walk_params_match_package() {
        // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.75, 2, 150, 200)`.
        assert_eq!(PRE_RAID_CLOSE, 2);
        assert_eq!(PRE_RAID_MAX_DISTANCE, 150);
        assert_eq!(PRE_RAID_MAX_TIME, 200);
        // Цель достигнута по Манхэттену блоков.
        assert!(block_manhattan([10, 64, 10], [12, 64, 10]) <= PRE_RAID_CLOSE);
        assert!(block_manhattan([10, 64, 10], [11, 65, 10]) <= PRE_RAID_CLOSE);
        assert!(block_manhattan([10, 64, 10], [13, 64, 10]) > PRE_RAID_CLOSE);
        // Вне 150 блоков — `getPosTowards(15, 7)`.
        assert!(block_manhattan([0, 64, 0], [151, 64, 0]) > PRE_RAID_MAX_DISTANCE);
    }

    #[test]
    fn closer_to_center_counts_from_block_center() {
        // Центр колокола (0.5, 64.5, 0.5).
        assert!(closer_to_center_than([0.5, 64.5, 0.5], [0, 64, 0], 1.0));
        assert!(closer_to_center_than([3.5, 64.5, 0.5], [0, 64, 0], 4.0));
        assert!(!closer_to_center_than([4.5, 64.5, 0.5], [0, 64, 0], 4.0));
        // По Y отсчёт от `y + 0.5`, а не от `y`.
        assert!(closer_to_center_than([0.5, 64.0, 0.5], [0, 64, 0], 0.6));
        assert!(!closer_to_center_than([0.5, 64.0, 0.5], [0, 64, 0], 0.4));
    }

    #[test]
    fn show_trades_session_lasts_400_to_1600_ticks() {
        // `endTimestamp = now + 400 + nextInt(1201)`.
        assert_eq!(show_trades_end(1000, 0) - 1000, 400);
        assert_eq!(show_trades_end(1000, 600) - 1000, 1000);
        assert_eq!(show_trades_end(1000, 1200) - 1000, 1600);
        assert_eq!(show_trades_end(0, 600), 1000);
    }

    #[test]
    fn gift_throw_uses_vanilla_item_physics() {
        // `getEyeY() - 0.3` = `y + 1.62 - 0.3`.
        let origin = thrown_item_origin([1.0, 64.0, 2.0]);
        assert!((origin[0] - 1.0).abs() < 1e-9);
        assert!((origin[1] - 65.32).abs() < 1e-9);
        assert!((origin[2] - 2.0).abs() < 1e-9);
        // `normalize(target - position) * 0.3`: (3, 0, 4) → len 5.
        let vel = throw_item_velocity([0.0, 64.0, 0.0], [3.0, 64.0, 4.0]);
        assert!((vel[0] - 0.18).abs() < 1e-9);
        assert!(vel[1].abs() < 1e-9);
        assert!((vel[2] - 0.24).abs() < 1e-9);
    }

    #[test]
    fn gifts_and_trades_only_in_work_meet_idle() {
        assert!(trades_and_gifts_active(Activity::Work));
        assert!(trades_and_gifts_active(Activity::Meet));
        assert!(trades_and_gifts_active(Activity::Idle));
        assert!(!trades_and_gifts_active(Activity::Play));
        assert!(!trades_and_gifts_active(Activity::Rest));
    }

    #[test]
    fn was_hurt_recently_is_ten_ticks() {
        // `LivingEntity.hurtTime = 10`, затем декремент каждый тик.
        assert!(was_hurt_recently(100, 110));
        assert!(was_hurt_recently(109, 110));
        assert!(!was_hurt_recently(110, 110));
        assert!(!was_hurt_recently(111, 110));
        // `LookAndFollowTradingPlayerSink` использует именно это, а не
        // 100-тиковый `HURT_BY`.
        assert!(trading_follow_allowed(16.0, false, false));
        assert!(!trading_follow_allowed(16.0, false, true));
    }

    #[test]
    fn set_look_and_interact_range_is_four_blocks() {
        // `SetLookAndInteract.create(PLAYER, 4)`: `interactionRangeSqr = 4 * 4`.
        assert!(look_and_interact_near(0.0, true));
        assert!(look_and_interact_near(16.0, true));
        assert!(!look_and_interact_near(16.0 + 1e-9, true));
        // `NEAREST_VISIBLE_LIVING_ENTITIES` уже отфильтрован по видимости.
        assert!(!look_and_interact_near(1.0, false));
    }

    #[test]
    fn bed_jump_uses_living_entity_physics() {
        // `jump()` → 0.42, дальше гравитация 0.08 с drag 0.98.
        assert!((bed_jump_offset(1) - 0.42).abs() < 1e-9);
        assert!((bed_jump_offset(2) - 0.7532).abs() < 1e-9);
        // Вершина ≈ 1.2522 блока (а не 0.42), приземление на 12-м тике.
        let peak = (1..=12).map(bed_jump_offset).fold(f64::MIN, f64::max);
        assert!((peak - 1.252203).abs() < 1e-6, "{peak}");
        assert!(bed_jump_offset(11) > 0.0);
        assert!(bed_jump_offset(12) <= 0.0);
        assert_eq!(bed_jump_land_tick(), 12);
    }

    #[test]
    fn jump_on_bed_counts_reach_and_cooldown_match_vanilla() {
        // `start`: `remainingJumps = 3 + nextInt(4)`, `reach = 100`.
        assert_eq!(initial_bed_jumps(0), 3);
        assert_eq!(initial_bed_jumps(3), 6);
        assert_eq!(initial_bed_jumps(4), 3);
        assert_eq!(JUMP_ON_BED_REACH, 100);
        // `JumpControl.jump()` ставит `remainingCooldownUntilNextJump = 5`.
        assert_eq!(JUMP_ON_BED_COOLDOWN, 5);
        // `tiredOfWalking` — не на кровати и таймер кончился.
        assert!(jump_on_bed_tired(false, 0, 5));
        assert!(!jump_on_bed_tired(false, 1, 0));
        // `tiredOfJumping` — на кровати и прыжки кончились.
        assert!(jump_on_bed_tired(true, 0, 0));
        assert!(!jump_on_bed_tired(true, 100, 1));
    }

    #[test]
    fn motion_blocking_ignores_plants_and_counts_fluids() {
        // `blocksMotion()` = флаг SOLID: камень, стекло, листва.
        assert!(motion_blocking_state(true, "minecraft:stone", false));
        assert!(motion_blocking_state(true, "minecraft:glass", false));
        // Жидкости и waterlogged-блоки перекрывают столбец.
        assert!(motion_blocking_state(false, "minecraft:water", false));
        assert!(motion_blocking_state(false, "minecraft:lava", false));
        assert!(motion_blocking_state(false, "minecraft:oak_stairs", true));
        // Растения и факелы движения не блокируют — небо над ними видно.
        assert!(!motion_blocking_state(
            false,
            "minecraft:short_grass",
            false
        ));
        assert!(!motion_blocking_state(false, "minecraft:torch", false));
        assert!(!motion_blocking_state(false, "minecraft:air", false));
    }

    #[test]
    fn swim_uses_vanilla_gate_and_chance() {
        // `LivingEntity.getFluidJumpThreshold` = 0.4.
        assert!(!swim_gate(0.4, false));
        assert!(swim_gate(0.41, false));
        assert!(!swim_gate(0.0, false));
        // `isInLava` включает `Swim` даже без воды.
        assert!(swim_gate(0.0, true));
        // `Swim.create(0.8f)`: `nextFloat() < 0.8`.
        assert!(swim_should_jump(0.0));
        assert!(swim_should_jump(0.799));
        assert!(!swim_should_jump(0.8));
        // `jumpInLiquid` даёт +0.04 по Y, но не выше поверхности.
        assert!((swim_impulse(64.0, 66.0) - 64.04).abs() < 1e-9);
        assert!((swim_impulse(65.98, 66.0) - 66.0).abs() < 1e-9);
        assert!((swim_impulse(66.0, 66.0) - 66.0).abs() < 1e-9);
    }

    #[test]
    fn wanted_items_follow_tag_and_profession() {
        let none = "minecraft:none";
        let farmer = "minecraft:farmer";
        // `#minecraft:villager_picks_up` = plantable seeds + bread/wheat/beetroot.
        for item in [
            "minecraft:bread",
            "minecraft:wheat",
            "minecraft:beetroot",
            "minecraft:wheat_seeds",
            "minecraft:carrot",
            "minecraft:potato",
            "minecraft:torchflower_seeds",
            "minecraft:pitcher_pod",
        ] {
            assert!(villager_wants_item(item, none), "{item}");
        }
        // `requestedItems` фермера: костная мука только у него.
        assert!(!villager_wants_item("minecraft:bone_meal", none));
        assert!(villager_wants_item("minecraft:bone_meal", farmer));
        assert!(!villager_wants_item("minecraft:stone", none));
        assert!(!villager_wants_item("minecraft:diamond", none));
    }

    #[test]
    fn pickup_reach_and_sensor_boxes_match_vanilla() {
        let feet = [0.0, 64.0, 0.0];
        // `ITEM_PICKUP_REACH = (1, 0, 1)`; житель 0.6×1.95, предмет 0.25.
        assert!(villager_in_reach(feet, [1.2, 64.0, 0.0]));
        assert!(!villager_in_reach(feet, [1.5, 64.0, 0.0]));
        assert!(villager_in_reach(feet, [0.0, 65.9, 0.0]));
        assert!(!villager_in_reach(feet, [0.0, 66.2, 0.0]));
        // `NearestItemSensor`: inflate(32, 16, 32) + `closerThan(32)`.
        assert!(villager_sees_item(feet, [30.0, 70.0, 0.0]));
        assert!(!villager_sees_item(feet, [0.0, 81.0, 0.0]));
        assert!(!villager_sees_item(feet, [33.0, 64.0, 0.0]));
    }

    #[test]
    fn gift_throw_uses_block_distance() {
        // `isWithinThrowingDistance`: блок-расстояние строго меньше 5.
        assert!(block_closer_than([0, 64, 0], [4, 64, 0], 5.0));
        assert!(!block_closer_than([0, 64, 0], [5, 64, 0], 5.0));
        assert!(block_closer_than([0, 64, 0], [3, 65, 3], 5.0));
        assert!(!block_closer_than([0, 64, 0], [4, 65, 3], 5.0));
    }

    #[test]
    fn work_start_sets_last_worked_memory() {
        assert_eq!(work_started_at(1234), 1234);
        assert_eq!(work_started_at(0), 0);
        // `gameTime - lastCheck >= 300`, затем `nextInt(2) == 0`; провал
        // ролла не сдвигает паузу. `lastCheck = 0` — первый старт не раньше 300.
        assert!(!work_start_ready(299, 0, 0));
        assert!(work_start_ready(300, 0, 0));
        assert!(work_start_ready(1300, 1000, 0));
        assert!(!work_start_ready(1299, 1000, 0));
        assert!(!work_start_ready(1300, 1000, 1));
    }

    #[test]
    fn restock_budget_resets_on_timeout_or_new_day() {
        // `now > lastRestock + 12000`.
        assert!(!restock_reset(12_000, 0, 0, 0));
        assert!(restock_reset(12_001, 0, 0, 0));
        // Первый вызов (lastRestockCheckDay == 0) не сбрасывает.
        assert!(!restock_reset(100, 50, 0, 7));
        // Новый день сбрасывает бюджет.
        assert!(restock_reset(100, 50, 3, 4));
        assert!(!restock_reset(100, 50, 4, 4));
    }

    #[test]
    fn restock_catch_up_demand_and_offer_demand() {
        // `catchUpDemand`: `2 - numberOfRestocksToday`.
        assert_eq!(catch_up_passes(0), 2);
        assert_eq!(catch_up_passes(1), 1);
        assert_eq!(catch_up_passes(2), 0);
        assert_eq!(catch_up_passes(3), 0);
        // `MerchantOffer.updateDemand`: demand + uses - (maxUses - uses).
        assert_eq!(restock_demand(5, 12, 12), 17);
        assert_eq!(restock_demand(10, 0, 4), 6);
        // Paper `preventNegativeVillagerDemand`.
        assert_eq!(restock_demand(0, 3, 12), 0);
    }

    #[test]
    fn work_at_poi_uses_block_center_strict_distance() {
        let site = [10, 64, 10];
        // Центр блока `(10.5, 64.5, 10.5)`; ровно 1.73 — ещё не ближе.
        assert!(closer_to_center_than([10.5 + 1.72, 64.5, 10.5], site, 1.73));
        assert!(!closer_to_center_than(
            [10.5 + 1.73, 64.5, 10.5],
            site,
            1.73
        ));
        // Низ блока больше не считается: на `y = 64.0` при `dy = 0.5`.
        assert!(closer_to_center_than([10.5, 64.0, 10.5], site, 1.73));
        assert!(closer_to_center_than([10.5, 65.0, 10.5], site, 1.73));
    }

    #[test]
    fn reset_raid_status_only_without_raid() {
        // `SetRaidStatus`/`ResetRaidStatus`: `nextInt(20) == 0`.
        assert!(brain_roll_20(0));
        assert!(brain_roll_20(20));
        assert!(!brain_roll_20(19));
        assert!(reset_raid_status(0, true));
        assert!(reset_raid_status(20, true));
        assert!(!reset_raid_status(19, true));
        assert!(!reset_raid_status(0, false));
    }

    #[test]
    fn sleep_can_still_use_matches_vanilla() {
        let bed = [10, 64, 10];
        // Позиция спящего: центр кровати, `y = bedY + 0.6875`.
        assert!(sleep_can_still_use([10.5, 64.6875, 10.5], bed, true, true));
        // `y > bedY + 0.4` строго.
        assert!(!sleep_can_still_use([10.5, 64.4, 10.5], bed, true, true));
        assert!(sleep_can_still_use([10.5, 64.41, 10.5], bed, true, true));
        // `closerToCenterThan(1.14)` строго.
        assert!(sleep_can_still_use(
            [10.5 + 1.13, 64.5, 10.5],
            bed,
            true,
            true
        ));
        assert!(!sleep_can_still_use(
            [10.5 + 1.14, 64.5, 10.5],
            bed,
            true,
            true
        ));
        // Нужны REST и дом.
        assert!(!sleep_can_still_use(
            [10.5, 64.6875, 10.5],
            bed,
            false,
            true
        ));
        assert!(!sleep_can_still_use(
            [10.5, 64.6875, 10.5],
            bed,
            true,
            false
        ));
    }

    #[test]
    fn rest_active_excludes_panic_raid_and_hide() {
        // `Brain.isActive(REST)`: активность вытесняется PANIC/RAID/HIDE.
        assert!(rest_active(Activity::Rest, false, false, false));
        assert!(!rest_active(Activity::Rest, true, false, false));
        assert!(!rest_active(Activity::Rest, false, true, false));
        assert!(!rest_active(Activity::Rest, false, false, true));
        assert!(!rest_active(Activity::Idle, false, false, false));
    }

    #[test]
    fn hidden_state_expires_and_clears() {
        assert_eq!(bell_hide_until(100), 400);
        assert!(!hidden_state_expired(0, 500));
        assert!(!hidden_state_expired(300, 299));
        assert!(hidden_state_expired(300, 300));
        assert!(hidden_state_expired(300, 301));
        // `SetHiddenState`: `counter > 300 || heard + 300 <= now`.
        assert!(!hidden_state_should_end(0, 300, 100));
        assert!(!hidden_state_should_end(300, 300, 100));
        assert!(hidden_state_should_end(301, 300, 100));
        assert!(hidden_state_should_end(0, 300, 300));
        // `SetHiddenState.create(15, 3)`: укрытие ближе 3 блоков.
        assert!(block_closer_than([0, 64, 0], [2, 64, 2], 3.0));
        assert!(!block_closer_than([0, 64, 0], [3, 64, 0], 3.0));
        // 15 блоков больше не считается «рядом».
        assert!(!block_closer_than([0, 64, 0], [10, 64, 10], 3.0));
    }

    #[test]
    fn trading_follow_checks_range_water_and_hurt() {
        assert!(trading_follow_allowed(16.0, false, false));
        assert!(!trading_follow_allowed(16.01, false, false));
        assert!(!trading_follow_allowed(4.0, true, false));
        assert!(!trading_follow_allowed(4.0, false, true));
    }

    #[test]
    fn panic_away_only_within_six_blocks() {
        // `Vec3.closerThan(threat, 6.0)`: строго меньше 6².
        assert!(panic_away_ready(35.99));
        assert!(!panic_away_ready(36.0));
        assert!(!panic_away_ready(36.01));
        assert!(panic_away_ready(0.0));
    }

    #[test]
    fn stroll_to_poi_uses_ten_and_six_block_ranges() {
        // `closerToCenterThan`: строго меньше 10² и 6².
        assert!(poi_stroll_ready(99.0, 100.0, 0, 1));
        assert!(!poi_stroll_ready(100.0, 100.0, 0, 1));
        assert!(poi_stroll_ready(35.0, 36.0, 0, 1));
        assert!(!poi_stroll_ready(36.0, 36.0, 0, 1));
    }

    #[test]
    fn stroll_around_poi_checks_range_and_cooldown() {
        // `gameTime > lastStroll`: ровно на кулдауне ещё нельзя.
        assert!(!poi_stroll_ready(15.0, 16.0, 100, 100));
        assert!(poi_stroll_ready(15.0, 16.0, 100, 101));
        assert!(!poi_stroll_ready(16.0, 16.0, 100, 101));
        assert!(!poi_stroll_ready(15.0, 16.0, 101, 100));
    }

    #[test]
    fn village_bound_stroll_moves_toward_village() {
        let target = [10, 0, 0];
        let passable = |p: [i32; 3]| p[1] == 0 && p[0] > 0 && p[0] < 10;
        let vals = [15.0 / 21.0, 7.0 / 15.0, 10.0 / 21.0];
        let mut i = 0;
        let mut rng = || {
            let v = vals[i % vals.len()];
            i += 1;
            v
        };
        assert_eq!(
            stroll_towards([0, 0, 0], target, 10, 7, passable, &mut rng),
            Some([5.5, 0.0, 0.5])
        );
        assert_eq!(
            stroll_towards([0, 0, 0], target, 10, 7, |_| false, || 0.5),
            None
        );
    }

    #[test]
    fn village_bound_stroll_box_scales_with_params() {
        // Паника: `VillageBoundRandomStroll(0.75, 2, 2)` — смещения до ±2.
        let p = stroll_towards([0, 0, 0], [10, 0, 0], 2, 2, |_| true, || 0.99).unwrap();
        assert_eq!(p, [2.5, 2.0, 2.5]);
        // Обычная прогулка: 10×7 — смещение 10 по X.
        let p = stroll_towards([0, 0, 0], [20, 0, 0], 10, 7, |_| true, || 0.99).unwrap();
        assert_eq!(p, [10.5, 7.0, 10.5]);
    }

    #[test]
    fn village_towards_moves_closer_to_the_target() {
        let target = [10, 0, 0];
        let passable = |p: [i32; 3]| p[1] == 0 && p[0] > 0 && p[0] < 10;
        let vals = [20.0 / 31.0, 7.0 / 15.0, 15.0 / 31.0];
        let mut i = 0;
        let mut rng = || {
            let v = vals[i % vals.len()];
            i += 1;
            v
        };
        assert_eq!(
            village_towards([0, 0, 0], target, passable, &mut rng),
            Some([5.5, 0.0, 0.5])
        );
        assert_eq!(village_towards([0, 0, 0], target, |_| false, || 0.5), None);
        // Нет точки строго ближе — берётся точка на том же расстоянии
        // (как `sectionsToVillage` при равенстве).
        let vals = [25.0 / 31.0, 7.0 / 15.0, 25.0 / 31.0];
        let mut i = 0;
        let mut rng = || {
            let v = vals[i % vals.len()];
            i += 1;
            v
        };
        assert_eq!(
            village_towards([0, 0, 0], target, |p| p[1] == 0, &mut rng),
            Some([10.5, 0.0, 10.5])
        );
    }

    #[test]
    fn away_from_target_requires_more_distance() {
        let pos = [0.0, 64.0, 0.0];
        let threat = [2.0, 64.0, 0.0];
        assert!(away_from_target([5.0, 64.0, 0.0], pos, threat));
        assert!(!away_from_target([1.0, 64.0, 0.0], pos, threat));
        assert!(!away_from_target(pos, pos, threat));
    }

    #[test]
    fn sky_spot_requires_sky_and_no_taller_terrain() {
        // `hasNoBlocksAbove`: canSeeSky && heightmapY <= entity.getY().
        assert!(sky_spot_ok(true, 64, 64.0));
        assert!(sky_spot_ok(true, 64, 64.5));
        assert!(!sky_spot_ok(true, 65, 64.9));
        assert!(!sky_spot_ok(false, 63, 64.0));
    }

    #[test]
    fn offspring_kind_matches_vanilla_thresholds() {
        // `getBreedOffspring`: 50% биом, 25% родитель, 25% партнёр.
        assert_eq!(
            offspring_kind(
                0.0,
                "minecraft:desert",
                "minecraft:plains",
                "minecraft:taiga"
            ),
            "minecraft:desert"
        );
        assert_eq!(
            offspring_kind(
                0.499,
                "minecraft:desert",
                "minecraft:plains",
                "minecraft:taiga"
            ),
            "minecraft:desert"
        );
        assert_eq!(
            offspring_kind(
                0.5,
                "minecraft:desert",
                "minecraft:plains",
                "minecraft:taiga"
            ),
            "minecraft:plains"
        );
        assert_eq!(
            offspring_kind(
                0.749,
                "minecraft:desert",
                "minecraft:plains",
                "minecraft:taiga"
            ),
            "minecraft:plains"
        );
        assert_eq!(
            offspring_kind(
                0.75,
                "minecraft:desert",
                "minecraft:plains",
                "minecraft:taiga"
            ),
            "minecraft:taiga"
        );
        assert_eq!(
            offspring_kind(
                0.999,
                "minecraft:desert",
                "minecraft:plains",
                "minecraft:taiga"
            ),
            "minecraft:taiga"
        );
    }

    #[test]
    fn inside_brownian_requires_cover_and_a_standable_cell() {
        let base = [0, 64, 0];
        assert_eq!(
            PlayPlan::inside_brownian_target(base, |_| true, |_| true, |n| n - 1),
            None
        );
        let target =
            PlayPlan::inside_brownian_target(base, |p| p[0] != 0.5, |c| c == base, |n| n - 1);
        assert_eq!(target, Some([0.5, 64.0, 0.5]));
        assert_eq!(
            PlayPlan::inside_brownian_target(base, |p| p[0] != 0.5, |_| false, |n| n - 1),
            None
        );
        // `loadedAndEntityCanStandOn`: достаточно опоры на уровне ног —
        // берётся первая подходящая клетка в перестановке.
        let target =
            PlayPlan::inside_brownian_target(base, |p| p[0] != 0.5, |c| c[1] == 64, |n| n - 1);
        assert_eq!(target, Some([0.5, 64.0, -0.5]));
    }

    #[test]
    fn poi_competitor_wins_by_xp_and_ties_to_competitor() {
        assert_eq!(poi_competitor_winner(1, 10, &[(2, 5)]), 1);
        assert_eq!(poi_competitor_winner(1, 10, &[(2, 20)]), 2);
        assert_eq!(poi_competitor_winner(1, 10, &[(2, 10)]), 2);
        assert_eq!(poi_competitor_winner(1, 10, &[(2, 5), (3, 7), (4, 3)]), 1);
    }

    #[test]
    fn bell_alert_reaches_32_blocks() {
        assert!(bell_alert_range([0.0, 0.0, 0.0], [30.0, 0.0, 0.0]));
        assert!(bell_alert_range([0.0, 0.0, 0.0], [0.0, 0.0, 30.0]));
        // `closerToCenterThan` строго меньше 32.
        assert!(!bell_alert_range([0.0, 0.0, 0.0], [32.0, 0.0, 0.0]));
        assert!(!bell_alert_range([0.0, 0.0, 0.0], [32.1, 0.0, 0.0]));
    }

    #[test]
    fn zombie_infection_chance_matches_difficulty() {
        assert_eq!(zombie_infection_chance(0), 0.0);
        assert_eq!(zombie_infection_chance(1), 0.0);
        assert_eq!(zombie_infection_chance(2), 0.5);
        assert_eq!(zombie_infection_chance(3), 1.0);
    }

    #[test]
    fn fallback_towards_picks_a_closer_point_in_front() {
        let target = [10, 0, 0];
        let passable = |p: [i32; 3]| p[1] == 0 && p[0] > 0 && p[0] < 10;
        let vals = [20.0 / 31.0, 7.0 / 15.0, 15.0 / 31.0];
        let mut i = 0;
        let mut rng = || {
            let v = vals[i % vals.len()];
            i += 1;
            v
        };
        let p = fallback_towards([0, 0, 0], target, passable, &mut rng, 15, 7).unwrap();
        assert_eq!(p, [5.5, 0.0, 0.5]);
        // Точки позади цели не выбираются.
        assert_eq!(
            fallback_towards([0, 0, 0], [-10, 0, 0], passable, || 0.5, 15, 7),
            None
        );
        assert_eq!(
            fallback_towards([0, 0, 0], target, |_| false, || 0.5, 15, 7),
            None
        );
        // `SetWalkTargetFromBlockMemory` 15×7, `MoveToTargetSink` 10×7.
        assert_eq!(fallback_radius(true), (15, 7));
        assert_eq!(fallback_radius(false), (10, 7));
    }

    #[test]
    fn unreachable_walk_target_expires_after_1000_ticks() {
        // `gameTime - since > maxTimeToReach` (по умолчанию 1000).
        assert!(!cant_reach_expired(0, 5000, 1000));
        assert!(!cant_reach_expired(100, 1099, 1000));
        assert!(!cant_reach_expired(100, 1100, 1000));
        assert!(cant_reach_expired(100, 1101, 1000));
        // JOB_SITE/HOME — 1200, MEETING_POINT — 200.
        assert!(!cant_reach_expired(100, 1300, 1200));
        assert!(cant_reach_expired(100, 1301, 1200));
        assert!(!cant_reach_expired(100, 300, 200));
        assert!(cant_reach_expired(100, 301, 200));
    }

    #[test]
    fn interact_with_villager_range_is_eight_blocks_squared() {
        // `InteractWith.of(VILLAGER, 8, ...)`: `distanceToSqr <= 64`.
        assert!(interact_with_villager_ok(64.0, true));
        assert!(!interact_with_villager_ok(64.1, true));
        assert!(!interact_with_villager_ok(1.0, false));
    }

    #[test]
    fn trade_target_must_stay_visible_in_sensor_box() {
        let from = [0.0, 64.0, 0.0];
        // `NEAREST_VISIBLE_LIVING_ENTITIES`: бокс 16 и видимость.
        assert!(trade_target_visible(from, [0.0, 64.0, 16.0], true));
        assert!(!trade_target_visible(from, [0.0, 64.0, 16.1], true));
        assert!(!trade_target_visible(from, [0.0, 64.0, 0.0], false));
    }

    #[test]
    fn poi_competitor_uses_sensor_box() {
        // `NearestLivingEntitySensor`: `FOLLOW_RANGE = 16` по всем осям.
        let a = [0.0, 64.0, 0.0];
        assert!(sensor_near(a, [16.0, 80.0, 16.0]));
        assert!(!sensor_near(a, [16.1, 64.0, 0.0]));
        assert!(!sensor_near(a, [0.0, 80.1, 0.0]));
        assert!(!sensor_near(a, [0.0, 64.0, 16.1]));
        assert!(sensor_near(a, [0.0, 48.0, 0.0]));
    }

    #[test]
    fn poi_competitor_tie_goes_to_later_sensor_entry() {
        // `NEAREST_LIVING_ENTITIES` отсортирован по дистанции; при равном
        // `Xp` побеждает более далёкий (позже в списке).
        assert_eq!(poi_competitor_winner(1, 10, &[(2, 10), (3, 10)]), 3);
        assert_eq!(poi_competitor_winner(1, 10, &[(2, 20), (3, 15)]), 2);
        assert_eq!(poi_competitor_winner(1, 30, &[(2, 20), (3, 15)]), 1);
    }

    #[test]
    fn trade_xp_orb_matches_reward_trade_xp() {
        // `3 + nextInt(4)`, +5 при повышении уровня.
        for roll in 0..8 {
            assert_eq!(trade_xp_orb(roll, false), 3 + roll % 4);
            assert_eq!(trade_xp_orb(roll, true), 8 + roll % 4);
        }
    }

    #[test]
    fn trade_increases_at_most_one_level_per_trade() {
        // `shouldIncreaseLevel`: порог текущего уровня, 5 — максимум.
        assert!(!should_increase_level(1, 9));
        assert!(should_increase_level(1, 10));
        assert!(!should_increase_level(2, 69));
        assert!(should_increase_level(2, 70));
        assert!(should_increase_level(4, 250));
        assert!(!should_increase_level(5, 10_000));
        // Даже огромный запас опыта поднимает только на один уровень.
        assert!(should_increase_level(1, 10_000));
    }

    #[test]
    fn ignore_discounts_keeps_price_and_trade_sounds_follow_trader() {
        let mut offer = Offer {
            buy: (1, 20),
            buy_b: None,
            wants: [0; 2],
            sell: Stack::new(2, 1),
            uses: 0,
            max_uses: 12,
            xp: 2,
            price_mul: 0.05,
            demand: 0,
            special_price: 0,
            max_stack: 64,
            reward_exp: true,
            ignore_discounts: true,
        };
        offer.apply_special_prices(Some(4), -25);
        assert_eq!(offer.special_price, 0);
        assert_eq!(offer.price(), 20);
        assert_eq!(
            notify_trade_sound(true),
            "minecraft:entity.wandering_trader.yes"
        );
        assert_eq!(
            trade_updated_sound(true, false),
            "minecraft:entity.wandering_trader.no"
        );
        assert_eq!(
            trade_updated_sound(false, true),
            "minecraft:entity.villager.yes"
        );
    }

    #[test]
    fn merchant_recipe_hint_and_take_slot_order() {
        let mk = |buy: (i32, i32), buy_b: Option<(i32, i32)>| Offer {
            buy,
            buy_b,
            wants: [0; 2],
            sell: Stack::new(9, 1),
            uses: 0,
            max_uses: 12,
            xp: 1,
            price_mul: 0.0,
            demand: 0,
            special_price: 0,
            max_stack: 64,
            reward_exp: true,
            ignore_discounts: false,
        };
        let first = mk((1, 5), None);
        let second = mk((2, 3), None);
        let offers = [first, second];
        let pay_first = Some(Stack::new(1, 5));
        let pay_second = Some(Stack::new(2, 3));
        // hint 0 — первая подходящая; hint > 0 проверяется только сам.
        assert_eq!(merchant_recipe_for(&offers, pay_first, None, 0), Some(0));
        assert_eq!(merchant_recipe_for(&offers, pay_second, None, 1), Some(1));
        assert_eq!(merchant_recipe_for(&offers, pay_first, None, 1), None);
        // `MerchantOffer.take`: оплата может лежать во втором слоте.
        let mut s0 = None;
        let mut s1 = Some(Stack::new(1, 5));
        assert!(!first.take(&mut s0, &mut s1));
        assert!(first.take(&mut s1, &mut s0));
        assert!(s1.is_none());
        // Цена B — сырое `ItemCost.count()` без скидок/спроса.
        let two_cost = mk((1, 5), Some((2, 3)));
        let mut a = Some(Stack::new(1, 5));
        let mut b = Some(Stack::new(2, 2));
        assert!(!two_cost.take(&mut a, &mut b));
        b = Some(Stack::new(2, 3));
        assert!(two_cost.take(&mut a, &mut b));
        assert!(a.is_none() && b.is_none());
    }

    #[test]
    fn trade_with_villager_gives_other_requested_items() {
        // `figureOutWhatIAmWillingToTrade` = other.requestedItems \ self.requestedItems.
        let farmer = PlayPlan::requested_items("minecraft:farmer");
        assert!(!farmer.is_empty());
        // Фермер не отдаёт то, что просит сам.
        assert!(PlayPlan::willing_to_trade("minecraft:farmer", "minecraft:farmer").is_empty());
        assert!(PlayPlan::willing_to_trade("minecraft:farmer", "minecraft:librarian").is_empty());
        // Не-фермер отдаёт фермеру его requestedItems.
        assert_eq!(
            PlayPlan::willing_to_trade("minecraft:librarian", "minecraft:farmer"),
            farmer.to_vec()
        );
    }

    #[test]
    fn acquire_poi_blocks_babies_only_with_ticket() {
        // `AcquirePoi`: `requiresFreeTicket && isBaby` → отказ.
        assert!(acquire_poi_allowed(false, true));
        assert!(!acquire_poi_allowed(true, true));
        assert!(acquire_poi_allowed(true, false));
        assert!(acquire_poi_allowed(false, false));
    }

    #[test]
    fn poi_walk_params_match_goal_packages() {
        let site = [10, 64, 10];
        let p = poi_walk_params(Some(site), None, None, [11, 64, 10], Activity::Work)
            .expect("job site");
        assert_eq!((p.max_distance, p.max_time), (100, 1200));
        let p = poi_walk_params(None, Some(site), None, site, Activity::Rest).expect("home");
        assert_eq!((p.max_distance, p.max_time), (150, 1200));
        // Meet: 6/100/200; pre-raid: 2/150/200.
        let p =
            poi_walk_params(None, None, Some(site), [10, 64, 11], Activity::Meet).expect("bell");
        assert_eq!((p.max_distance, p.max_time), (100, 200));
        let p = poi_walk_params(None, None, Some(site), [10, 64, 11], Activity::Work)
            .expect("bell pre-raid");
        assert_eq!((p.max_distance, p.max_time), (150, 200));
        assert!(poi_walk_params(None, None, None, site, Activity::Idle).is_none());
    }

    #[test]
    fn walk_step_raises_to_a_free_block() {
        let feet = [2, 64, 0];
        assert_eq!(PlayPlan::step_up_y(feet, |_| false), Some(64.0));
        // Блок в клетке ног, над ним и над головой свободно — шаг наверх.
        assert_eq!(PlayPlan::step_up_y(feet, |p| p == feet), Some(65.0));
        // Нет места над головой — прохода нет.
        assert_eq!(
            PlayPlan::step_up_y(feet, |p| p == feet || p == [2, 66, 0]),
            None
        );
        // Занята клетка на уровне ног — прохода нет.
        assert_eq!(
            PlayPlan::step_up_y(feet, |p| p == feet || p == [2, 65, 0]),
            None
        );
    }

    #[test]
    fn astar_walks_around_a_wall() {
        // Стена по x=2, z=-1..=1; проход только через z=±2.
        let passable = |p: [i32; 3]| p[1] == 64 && !(p[0] == 2 && p[2].abs() <= 1);
        let path = find_path([0, 64, 0], [4, 64, 0], passable).expect("path");
        assert_eq!(path.last(), Some(&[4, 64, 0]));
        assert!(path.iter().all(|&p| passable(p)));
        assert!(!path.iter().any(|p| p[0] == 2 && p[2].abs() <= 1));
        assert!(path.iter().any(|p| p[2].abs() >= 2), "{path:?}");
        assert!(path.len() >= 6, "{path:?}");
    }

    #[test]
    fn astar_gives_up_on_a_closed_wall() {
        let passable = |p: [i32; 3]| p[1] == 64 && p[0] != 2;
        assert_eq!(find_path([0, 64, 0], [4, 64, 0], passable), None);
    }

    #[test]
    fn panic_threat_prefers_nearest_hostile() {
        let hostile = [3.0, 64.0, 0.0];
        let hurt = [4.0, 64.0, 0.0];
        assert_eq!(panic_threat(Some(hostile), Some(hurt)), Some(hostile));
        assert_eq!(panic_threat(None, Some(hurt)), Some(hurt));
        assert_eq!(panic_threat(None, None), None);
        // `VillagerPanicTrigger.canStillUse`.
        assert!(panic_trigger_active(true, None));
        assert!(panic_trigger_active(false, Some(hostile)));
        assert!(!panic_trigger_active(false, None));
    }

    #[test]
    fn villager_hostiles_match_the_sensor_table() {
        use crate::mobs::Species;
        assert_eq!(villager_hostile_range(Species::Zombie), Some(8.0));
        assert_eq!(villager_hostile_range(Species::ZombieVillager), Some(8.0));
        assert_eq!(villager_hostile_range(Species::Drowned), Some(8.0));
        assert_eq!(villager_hostile_range(Species::Vex), Some(8.0));
        assert_eq!(villager_hostile_range(Species::Vindicator), Some(10.0));
        assert_eq!(villager_hostile_range(Species::Evoker), Some(12.0));
        assert_eq!(villager_hostile_range(Species::Illusioner), Some(12.0));
        assert_eq!(villager_hostile_range(Species::Ravager), Some(12.0));
        assert_eq!(villager_hostile_range(Species::Husk), Some(8.0));
        assert_eq!(villager_hostile_range(Species::Zoglin), Some(10.0));
        assert_eq!(villager_hostile_range(Species::Pillager), Some(15.0));
        // Не из таблицы — не угроза (крипер и скелет жителей не пугают).
        assert_eq!(villager_hostile_range(Species::Creeper), None);
        assert_eq!(villager_hostile_range(Species::Skeleton), None);
        assert_eq!(villager_hostile_range(Species::Witch), None);
    }

    #[test]
    fn nearest_hostile_uses_per_type_range_and_line_of_sight() {
        use crate::mobs::Species;
        let pos = [0.0, 64.0, 0.0];
        let threats = [
            (Species::Skeleton, [1.0, 64.0, 0.0]),
            (Species::Zombie, [7.0, 64.0, 0.0]),
            (Species::Pillager, [14.0, 64.0, 0.0]),
        ];
        assert_eq!(
            nearest_hostile(pos, &threats, |_| true),
            Some([7.0, 64.0, 0.0])
        );
        // Скелет игнорируется даже вплотную; у зомби граница 8 включительно.
        let near = [
            (Species::Skeleton, [1.0, 64.0, 0.0]),
            (Species::Zombie, [8.0, 64.0, 0.0]),
        ];
        assert_eq!(
            nearest_hostile(pos, &near, |_| true),
            Some([8.0, 64.0, 0.0])
        );
        // Невидимая цель не попадает в `NEAREST_HOSTILE`.
        assert_eq!(
            nearest_hostile(pos, &[(Species::Zombie, [7.0, 64.0, 0.0])], |_| false),
            None
        );
    }

    #[test]
    fn requested_items_farmer_only() {
        assert_eq!(
            PlayPlan::requested_items("minecraft:farmer"),
            &[
                "minecraft:wheat",
                "minecraft:wheat_seeds",
                "minecraft:beetroot_seeds",
                "minecraft:bone_meal"
            ]
        );
        assert!(PlayPlan::requested_items("minecraft:librarian").is_empty());
    }

    #[test]
    fn door_cooldown_is_per_node() {
        let door = [3, 64, 3];
        let now = 100;
        let cooldown_node = Some(door);
        assert!(cooldown_node == Some(door) && now < 120);
        assert!(!(cooldown_node == Some([4, 64, 3]) && now < 120));
        assert!(!(cooldown_node == Some(door) && 140 < 120));
    }

    #[test]
    fn other_villager_path_keeps_door_open() {
        let door = [3, 64, 3];
        let center = [3.5, 64.0, 3.5];
        let paths = vec![
            (1, [3.5, 64.0, 3.5], [3, 64, 3], [4, 64, 3]),
            (2, [5.0, 64.0, 3.5], [4, 64, 3], [5, 64, 3]),
        ];
        // Для жителя 2 другой (id 1) идёт через дверь.
        assert!(other_villager_on_door(2, door, center, &paths));
        assert!(!other_villager_on_door(1, door, center, &paths));
        let far = vec![(1, [10.0, 64.0, 3.5], [3, 64, 3], [4, 64, 3])];
        assert!(!other_villager_on_door(2, door, center, &far));
    }

    #[test]
    fn goal_stack_orders_by_priority_and_falls_back() {
        use Goal::*;
        // Активная цель по расписанию + `Idle` как запасная.
        assert_eq!(
            goals_for(Activity::Rest, true, true, true),
            vec![Rest, Idle]
        );
        assert_eq!(goals_for(Activity::Rest, false, true, true), vec![Idle]);
        assert_eq!(
            goals_for(Activity::Work, true, true, true),
            vec![Work, Idle]
        );
        assert_eq!(goals_for(Activity::Work, true, false, true), vec![Idle]);
        assert_eq!(
            goals_for(Activity::Meet, true, true, true),
            vec![Meet, Idle]
        );
        assert_eq!(goals_for(Activity::Meet, true, true, false), vec![Idle]);
        assert_eq!(goals_for(Activity::Idle, true, true, true), vec![Idle]);
        assert!(Rest.priority() > Work.priority());
        assert!(Work.priority() > Meet.priority());
        assert!(Meet.priority() > Idle.priority());
    }

    #[test]
    fn look_yaw_matches_minecraft_axes() {
        assert!((look_yaw([0.0; 3], [0.0, 0.0, 1.0]) - 0.0).abs() < 0.001);
        assert!((look_yaw([0.0; 3], [1.0, 0.0, 0.0]) + 90.0).abs() < 0.001);
        assert!((look_yaw([0.0; 3], [-1.0, 0.0, 0.0]) - 90.0).abs() < 0.001);
        assert!((look_yaw([0.0; 3], [0.0, 0.0, -1.0]).abs() - 180.0).abs() < 0.001);
    }

    #[test]
    fn validate_job_and_meeting_poi_missing() {
        // Потерянный POI в 16 блоках стирается; claim снимает `note_poi`.
        assert_eq!(
            validate_poi(4.0, false, false, false, false),
            PoiValidation::Erase
        );
        // Дальше 16 память не трогается даже при потере блока.
        assert_eq!(
            validate_poi(17.0 * 17.0, false, false, false, false),
            PoiValidation::Keep
        );
    }

    #[test]
    fn validate_poi_matches_vanilla() {
        assert_eq!(
            validate_poi(400.0, true, false, false, false),
            PoiValidation::Keep
        );
        assert_eq!(
            validate_poi(16.5 * 16.5, false, false, false, false),
            PoiValidation::Keep
        );
        // Ровно 16 — уже не `closerToCenterThan`, память не трогаем.
        assert_eq!(
            validate_poi(16.0 * 16.0, false, false, false, false),
            PoiValidation::Keep
        );
        // `!exists`: только erase, без `PoiManager.release` (claim снимет
        // изменение блока через `note_poi`).
        assert_eq!(
            validate_poi(4.0, false, false, false, false),
            PoiValidation::Erase
        );
        assert_eq!(
            validate_poi(4.0, true, true, false, false),
            PoiValidation::EraseAndRelease
        );
        assert_eq!(
            validate_poi(4.0, true, true, false, true),
            PoiValidation::Erase
        );
        assert_eq!(
            validate_poi(4.0, true, true, true, false),
            PoiValidation::Keep
        );
    }

    #[test]
    fn bed_occupancy_uses_villager_aabb() {
        let bed = [10, 64, 10];
        // Стоит внутри блока кровати.
        assert!(villager_touches_block([10.5, 64.0, 10.5], bed));
        // Спит: позиция `bedY + 0.6875`.
        assert!(villager_touches_block([10.5, 64.6875, 10.5], bed));
        // Стоит рядом, AABB (полуширина 0.3) задевает куб.
        assert!(villager_touches_block([11.1, 64.0, 10.5], bed));
        // Дальше — не задевает.
        assert!(!villager_touches_block([11.4, 64.0, 10.5], bed));
        // Стоит на кровати (ноги на y+1) — ровно касается, не пересекает.
        assert!(!villager_touches_block([10.5, 65.0, 10.5], bed));
        // Стоит под кроватью — тело пересекает куб.
        assert!(villager_touches_block([10.5, 63.0, 10.5], bed));
    }

    #[test]
    fn meet_rest_weights_match_vanilla() {
        assert_eq!(meet_weights().iter().map(|(_, w)| w).sum::<u32>(), 4);
        assert_eq!(rest_weights().iter().map(|(_, w)| w).sum::<u32>(), 9);
        assert_eq!(weighted_pick(&meet_weights(), 1), Some(MeetGoal::Stroll));
        assert_eq!(weighted_pick(&meet_weights(), 2), Some(MeetGoal::Socialize));
        assert_eq!(
            weighted_pick(&rest_weights(), 0),
            Some(RestGoal::ClosestHome)
        );
        assert_eq!(weighted_pick(&rest_weights(), 8), Some(RestGoal::DoNothing));
    }

    #[test]
    fn run_one_weights_match_vanilla() {
        let farmer = work_weights("minecraft:farmer");
        assert_eq!(farmer.iter().map(|(_, w)| w).sum::<u32>(), 25);
        assert_eq!(weighted_pick(&farmer, 24), Some(WorkGoal::UseBonemeal));
        let other = work_weights("minecraft:librarian");
        assert_eq!(other.iter().map(|(_, w)| w).sum::<u32>(), 31);
        assert_eq!(idle_weights().iter().map(|(_, w)| w).sum::<u32>(), 8);
        // play-RunOne: InteractVillager 2, Cat 1, Stroll 1, Look 1,
        // JumpBed 2, DoNothing 2 (getIdlePackage/getPlayPackage).
        assert_eq!(play_weights().iter().map(|(_, w)| w).sum::<u32>(), 9);
        assert_eq!(weighted_pick(&play_weights(), 4), Some(IdleGoal::Look));
        assert_eq!(
            weighted_pick(&idle_weights(), 0),
            Some(IdleGoal::InteractVillager)
        );
        assert_eq!(weighted_pick(&idle_weights(), 7), Some(IdleGoal::DoNothing));
    }

    #[test]
    fn do_nothing_ranges_match_activity_packages() {
        // Idle `DoNothing(30, 60)`, play/rest `DoNothing(20, 40)`.
        assert_eq!(do_nothing_ticks(Activity::Idle, 0), 30);
        assert_eq!(do_nothing_ticks(Activity::Idle, 30), 60);
        assert_eq!(do_nothing_ticks(Activity::Play, 0), 20);
        assert_eq!(do_nothing_ticks(Activity::Play, 20), 40);
        assert_eq!(do_nothing_ticks(Activity::Rest, 0), 20);
        assert_eq!(do_nothing_ticks(Activity::Meet, 0), 20);
    }

    #[test]
    fn crop_ages_match_vanilla() {
        assert_eq!(PlayPlan::crop_max_age("minecraft:wheat"), Some(7));
        assert_eq!(PlayPlan::crop_max_age("minecraft:carrots"), Some(7));
        assert_eq!(PlayPlan::crop_max_age("minecraft:beetroots"), Some(3));
        assert_eq!(PlayPlan::crop_max_age("minecraft:air"), None);
    }

    #[test]
    fn raid_phase_follows_raid_state() {
        assert_eq!(raid_phase(0, 0, 300, 0), RaidPhase::PreRaid);
        assert_eq!(raid_phase(1, 3, 0, 0), RaidPhase::Raid);
        assert_eq!(raid_phase(1, 0, 300, 0), RaidPhase::PreRaid);
        assert_eq!(raid_phase(2, 0, 0, 0), RaidPhase::Raid);
        assert_eq!(raid_phase(2, 1, 0, 5), RaidPhase::Victory);
        assert_eq!(raid_phase(3, 2, 0, 0), RaidPhase::Raid);
    }

    #[test]
    fn baby_schedule_matches_timeline() {
        use Activity::*;
        assert_eq!(Activity::at_baby(0), Rest);
        assert_eq!(Activity::at_baby(10), Idle);
        assert_eq!(Activity::at_baby(2999), Idle);
        assert_eq!(Activity::at_baby(3000), Play);
        assert_eq!(Activity::at_baby(5999), Play);
        assert_eq!(Activity::at_baby(6000), Idle);
        assert_eq!(Activity::at_baby(9999), Idle);
        assert_eq!(Activity::at_baby(10_000), Play);
        assert_eq!(Activity::at_baby(11_999), Play);
        assert_eq!(Activity::at_baby(12_000), Rest);
    }

    #[test]
    fn villager_schedule_matches_timeline() {
        use Activity::*;
        assert_eq!(Activity::at(0), Rest);
        assert_eq!(Activity::at(9), Rest);
        assert_eq!(Activity::at(10), Idle);
        assert_eq!(Activity::at(1999), Idle);
        assert_eq!(Activity::at(2000), Work);
        assert_eq!(Activity::at(8999), Work);
        assert_eq!(Activity::at(9000), Meet);
        assert_eq!(Activity::at(10999), Meet);
        assert_eq!(Activity::at(11000), Idle);
        assert_eq!(Activity::at(12_000), Rest);
        assert_eq!(Activity::at(23_999), Rest);
        assert_eq!(Activity::at(24_010), Idle);
    }

    #[test]
    fn enchant_level_uses_highest_cost_range() {
        let def = chunkwake_data::enchanting::EnchantDef {
            id: 1,
            name: "minecraft:sharpness".into(),
            max_level: 5,
            min_base: 1,
            min_step: 11,
            max_base: 21,
            max_step: 11,
            ..Default::default()
        };
        // `getAvailableEnchantmentResults` идёт от max_level вниз.
        assert_eq!(enchant_level_for_cost(&def, 1), Some(1));
        assert_eq!(enchant_level_for_cost(&def, 21), Some(2));
        assert_eq!(enchant_level_for_cost(&def, 32), Some(3));
        assert_eq!(enchant_level_for_cost(&def, 65), Some(5));
        assert_eq!(enchant_level_for_cost(&def, 66), None);
    }

    #[test]
    fn random_enchant_cost_matches_vanilla() {
        // `2 + nextInt(5 + level*10) + 3*level`.
        assert_eq!(random_enchant_cost(1, 0), 5);
        assert_eq!(random_enchant_cost(1, 14), 19);
        assert_eq!(random_enchant_cost(19, 194), 253);
    }

    #[test]
    fn select_enchantments_picks_levels_within_bounds() {
        use rand::SeedableRng;
        let item = "minecraft:diamond_boots";
        let def = chunkwake_data::enchanting::EnchantDef {
            id: 7,
            name: "minecraft:protection".into(),
            max_level: 4,
            weight: 10,
            min_base: 1,
            min_step: 0,
            max_base: 100,
            max_step: 0,
            primary: HashSet::from([item.to_owned()]),
            ..Default::default()
        };
        let defs = [def];
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        for _ in 0..50 {
            let rolls = select_enchantments(&defs, &[], item, 10, 10, &mut rng);
            assert!(!rolls.is_empty(), "нет чар при cost 10");
            for &(id, level) in &rolls {
                assert_eq!(id, 7);
                assert!((1..=4).contains(&level), "уровень вне 1..=4: {level}");
            }
        }
    }

    #[test]
    fn golem_conditions_match_vanilla() {
        // `LAST_SLEPT` живёт 24000 тиков.
        assert!(!golem_spawn_conditions_met(0, 0));
        assert!(golem_spawn_conditions_met(1_000, 24_999));
        assert!(!golem_spawn_conditions_met(1_000, 25_000));
    }

    #[test]
    fn voice_pitch_matches_baby_and_adult() {
        // `Mob.getVoicePitch`: малыш 1.5 ± 0.2, взрослый 1.0 ± 0.2.
        for _ in 0..64 {
            let p = voice_pitch(false);
            assert!((0.8..1.2).contains(&p), "adult pitch {p}");
        }
        for _ in 0..64 {
            let p = voice_pitch(true);
            assert!((1.3..1.7).contains(&p), "baby pitch {p}");
        }
    }

    #[test]
    fn work_sounds_match_professions() {
        // `VillagerProfession.bootstrap`: `SoundEvents.VILLAGER_WORK_*`
        // у всех 13 профессий с рабочим блоком; none/nitwit — без звука.
        for short in [
            "armorer",
            "butcher",
            "cartographer",
            "cleric",
            "farmer",
            "fisherman",
            "fletcher",
            "leatherworker",
            "librarian",
            "mason",
            "shepherd",
            "toolsmith",
            "weaponsmith",
        ] {
            assert_eq!(
                work_sound(&format!("minecraft:{short}")),
                Some(format!("minecraft:entity.villager.work_{short}")),
                "{short}"
            );
        }
        assert_eq!(work_sound("minecraft:none"), None);
        assert_eq!(work_sound("minecraft:nitwit"), None);
    }

    #[test]
    fn gift_tables_match_professions() {
        assert_eq!(
            gift_table("minecraft:farmer", false),
            "minecraft:gameplay/hero_of_the_village/farmer_gift"
        );
        assert_eq!(
            gift_table("minecraft:none", false),
            "minecraft:gameplay/hero_of_the_village/unemployed_gift"
        );
        // `Villager.isBaby()` → `BuiltInLootTables.BABY_VILLAGER_GIFT`.
        assert_eq!(
            gift_table("minecraft:farmer", true),
            "minecraft:gameplay/hero_of_the_village/baby_gift"
        );
    }
    use super::*;
}
