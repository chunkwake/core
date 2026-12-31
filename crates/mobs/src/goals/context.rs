//! Контекст цели: случайность, видимость, точки прогулки.

use super::*;

/// Всё, что цели читают из мира за тик.
pub struct Ctx<'c, 'a, 's, 'r, 'e> {
    pub w: &'c World<'a, 's, 'r>,
    pub s: &'c mut Senses<'e>,
}

impl Ctx<'_, '_, '_, '_, '_> {
    pub(super) fn next_float(&mut self) -> f32 {
        (self.s.rand)() as f32
    }

    pub(super) fn next_double(&mut self) -> f64 {
        (self.s.rand)()
    }

    pub(super) fn next_int(&mut self, n: i32) -> i32 {
        if n <= 0 {
            return 0;
        }
        (((self.s.rand)() * f64::from(n)) as i32).min(n - 1)
    }

    pub(super) fn player(&self, uuid: u128) -> Option<Prey> {
        self.s.players.iter().find(|p| p.uuid == uuid).copied()
    }

    /// Игрок, которого можно атаковать (`TargetingConditions.forCombat`).
    pub(super) fn player_target(&self, uuid: u128) -> Option<Prey> {
        self.player(uuid)
            .filter(|_| !self.s.untouchable.contains(&uuid))
    }

    pub(super) fn prey(&self, uuid: u128) -> Option<Prey> {
        self.s
            .prey
            .iter()
            .chain(self.s.grudges)
            .chain(self.s.trusted_hurts.iter().map(|h| &h.attacker))
            .find(|p| p.uuid == uuid && !self.s.untouchable.contains(&uuid))
            .copied()
    }

    /// Любой живой рядом: игрок, сосед, добыча или обидчик.
    pub(super) fn anyone(&self, uuid: u128) -> Option<Prey> {
        self.player(uuid)
            .or_else(|| self.s.crowd.iter().find(|p| p.uuid == uuid).copied())
            .or_else(|| self.s.victim(uuid))
    }

    pub(super) fn kin(&self, id: i32) -> Option<Kin> {
        self.s.kin.iter().find(|k| k.id == id).copied()
    }

    pub(super) fn info(&self, p: [i32; 3]) -> CellInfo {
        self.w.info.map_or_else(CellInfo::default, |f| f(p))
    }

    /// `Mob.hasLineOfSight`: от глаз до глаз.
    pub(super) fn sees(&self, m: &Mob, p: &Prey) -> bool {
        if m.species == Species::Ravager && (m.ravager_stun_tick > 0 || m.ravager_roar_tick > 0) {
            return false;
        }
        (self.s.sight)(m.eye(), p.eye())
    }
}

/// `lookForWater`: ближайшая вода по шагам не дальше `reach` блоков, если
/// клетка моба свободна.
pub(crate) fn near_water(m: &Mob, w: &World, reach: i32) -> Option<[f64; 3]> {
    let b = m.pos.map(|v| v.floor() as i32);
    if !(w.shape)(b).is_empty() {
        return None;
    }
    let mut best: Option<(i32, [i32; 3])> = None;
    for y in -1..=1i32 {
        for x in -reach..=reach {
            for z in -reach..=reach {
                let p = [b[0] + x, b[1] + y, b[2] + z];
                let d = x.abs() + y.abs() + z.abs();
                if best.is_none_or(|(far, _)| d < far) && (w.water)(p) {
                    best = Some((d, p));
                }
            }
        }
    }
    best.map(|(_, p)| p.map(f64::from))
}

/// `AxolotlAi`: на суше аксолотль ползёт на 0.15, что бы ни делал; к паре
/// (`AnimalMakeLove`) — всегда на 0.2.
pub(super) fn ashore_speed(m: &Mob, water: bool, speed: f64) -> f64 {
    if m.species == Species::Axolotl && !water && speed > 0.2 {
        f64::from(0.15f32)
    } else {
        speed
    }
}

/// `navigation.moveTo(x, y, z | entity, reach, speed)`.
pub fn move_to(m: &mut Mob, c: &mut Ctx, to: [f64; 3], reach: i32, speed: f64) -> bool {
    let water = crate::in_water(m, c.w);
    let speed = ashore_speed(m, water, speed);
    let walk = crate::walker(m, c.w, c.s.difficulty, water);
    let found = m.nav.path_to(c.w, &walk, to, reach, m.follow_range());
    m.nav.move_to(c.w, &walk, found, speed)
}

/// `DoorInteractGoal`: расстояние по горизонтали до центра двери.
pub(super) fn door_flat_dist2(pos: [f64; 3], door: [i32; 3]) -> f64 {
    let dx = pos[0] - (f64::from(door[0]) + 0.5);
    let dz = pos[2] - (f64::from(door[2]) + 0.5);
    dx * dx + dz * dz
}

/// `doorPos.closerToCenterThan(mob.position(), 2.0)`.
pub(super) fn door_close(pos: [f64; 3], door: [i32; 3]) -> bool {
    let dx = pos[0] - (f64::from(door[0]) + 0.5);
    let dy = pos[1] - (f64::from(door[1]) + 0.5);
    let dz = pos[2] - (f64::from(door[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < 4.0
}

/// `DoorBlock.isWoodenDoor` для закрытой двери: тип клетки пути.
pub(super) fn wooden_door_closed(w: &World, p: [i32; 3]) -> bool {
    path::cell(w, p).kind == path::PathType::DoorWoodClosed
}

pub(super) fn door_open(w: &World, p: [i32; 3]) -> bool {
    path::cell(w, p).kind == path::PathType::DoorOpen
}

/// `BreakDoorGoal.validDifficulties`: зомби ломают двери на сложной,
/// поборник — ещё и на нормальной.
pub(super) fn door_difficulty(species: Species, difficulty: u8) -> bool {
    difficulty == 3 || species == Species::Vindicator && difficulty == 2
}

/// `DoorInteractGoal.canUse`: деревянная дверь на пути или перед мобом,
/// открытая или нет.
pub(super) fn door_ahead(m: &Mob, w: &World) -> Option<[i32; 3]> {
    if !m.horizontal_collision {
        return None;
    }
    let wooden = |p| wooden_door_closed(w, p) || door_open(w, p);
    let path = m.nav.path.as_ref().filter(|p| !p.is_done())?;
    let nodes = path.nodes.iter().take(path.next + 2);
    let above = |n: [i32; 3]| [n[0], n[1] + 1, n[2]];
    nodes
        .map(|n| above(n.0))
        .filter(|&d| door_flat_dist2(m.pos, d) <= 2.25)
        .chain([above(m.pos.map(|v| v.floor() as i32))])
        .find(|&d| wooden(d))
}

/// `BreakDoorGoal.canUse`/`DoorInteractGoal.canUse`.
pub(super) fn break_door_can_use(g: &mut BreakDoor, m: &Mob, c: &mut Ctx) -> bool {
    // `VindicatorBreakDoorGoal`: только в набеге и не на каждой проверке.
    let allowed = if m.species == Species::Vindicator {
        m.raider_raid_active && c.next_int(reduced(10)) == 0
    } else {
        m.can_break_doors
    };
    if !allowed
        || !door_difficulty(m.species, c.s.difficulty)
        || !c.s.mob_griefing
        || !m.horizontal_collision
    {
        return false;
    }
    let Some(path) = m.nav.path.as_ref().filter(|p| !p.is_done()) else {
        return false;
    };
    g.door = None;
    for node in path.nodes.iter().take(path.next + 2) {
        let n = node.0;
        // Ванильный `DoorInteractGoal` берёт блок над узлом пути.
        let door = [n[0], n[1] + 1, n[2]];
        if door_flat_dist2(m.pos, door) > 2.25 || !wooden_door_closed(c.w, door) {
            continue;
        }
        g.door = Some(door);
        return true;
    }
    // `blockPosition().above()`.
    let b = m.pos.map(|v| v.floor() as i32);
    let door = [b[0], b[1] + 1, b[2]];
    if wooden_door_closed(c.w, door) {
        g.door = Some(door);
        return true;
    }
    false
}

// --- Случайные точки (`RandomPos`, `DefaultRandomPos`, `LandRandomPos`) ----

/// `getWalkTargetValue`.
pub(super) fn walk_value(m: &Mob, c: &Ctx, p: [i32; 3]) -> f64 {
    if m.species == Species::HappyGhast {
        return crate::ghast::walk_value(c.w, p);
    }
    if m.species == Species::Bee {
        let air = path::cell(c.w, p).has(path::Cell::AIR);
        return if air { 10.0 } else { 0.0 };
    }
    let info = c.info(p);
    if m.species == Species::Turtle && !m.turtle_has_egg && info.water {
        return 10.0;
    }
    // `Guardian.getWalkTargetValue`.
    if matches!(m.species, Species::Guardian | Species::ElderGuardian) && (c.w.water)(p) {
        return 10.0 + f64::from(info.brightness - 0.5);
    }
    if m.species == Species::Turtle && info.sand_below {
        return 10.0;
    }
    // `Silverfish.getWalkTargetValue`: блок-хозяин под точкой притягивает.
    if m.species == Species::Silverfish && c.info([p[0], p[1] - 1, p[2]]).silverfish_host {
        return 10.0;
    }
    if m.species.is_animal() {
        if c.info([p[0], p[1] - 1, p[2]]).grass_block {
            10.0
        } else {
            f64::from(info.brightness - 0.5)
        }
    } else if m.species.is_monster() {
        f64::from(-(info.brightness - 0.5))
    } else {
        0.0
    }
}

/// `Fox.FoxEatBerriesGoal.isValidTarget`: спелый куст (`age >= 2`) или
/// светящиеся ягоды на пещерной лиане.
pub(super) fn berry_valid(c: &Ctx, p: [i32; 3]) -> bool {
    let info = c.info(p);
    info.sweet_berry_age.is_some_and(|age| age >= 2) || info.glow_berries
}

/// `MoveToBlockGoal.findNearestBlock`: ближайшее кольцо вокруг моба, сначала
/// `y - 1`, затем `y` (у лисы `searchRange = 12`, `verticalSearchRange = 1`).
pub(super) fn find_berry(m: &Mob, c: &Ctx, search: i32, vertical: i32) -> Option<[i32; 3]> {
    let base = m.pos.map(|v| v.floor() as i32);
    for vy in 0..=vertical {
        let y = base[1] + vy - 1;
        for radius in 0..=search {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius {
                        continue;
                    }
                    let p = [base[0] + dx, y, base[2] + dz];
                    if berry_valid(c, p) {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// `Fox.canMove`: не спит, не сидит и не лежит лицом вниз.
pub(super) fn fox_can_move(m: &Mob) -> bool {
    !m.fox_flag(crate::FOX_SLEEPING)
        && !m.fox_flag(crate::FOX_SITTING)
        && !m.fox_flag(crate::FOX_FACEPLANTED)
}

/// `Fox.FoxSearchForItemsGoal.canUse`: предмет без задержки подбора в кубе
/// `boundingBox.inflate(8, 8, 8)`.
pub(super) fn fox_item_target(m: &Mob, c: &Ctx) -> Option<i32> {
    c.s.items
        .iter()
        .filter(|i| i.pickup_delay == 0)
        .filter(|i| {
            (i.pos[0] - m.pos[0]).abs() <= 8.0
                && (i.pos[1] - m.pos[1]).abs() <= 8.0
                && (i.pos[2] - m.pos[2]).abs() <= 8.0
        })
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|i| i.id)
}

/// `Rabbit.RaidGardenGoal.isValidTarget`: морковь максимального возраста.
pub(super) fn find_carrot(m: &Mob, c: &Ctx, search: i32, vertical: i32) -> Option<[i32; 3]> {
    let base = m.pos.map(|v| v.floor() as i32);
    for vy in 0..=vertical {
        let y = base[1] + vy - 1;
        for radius in 0..=search {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius {
                        continue;
                    }
                    let p = [base[0] + dx, y, base[2] + dz];
                    if c.info(p).carrot_age == Some(7) {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// `BlockPos.closerToCenterThan(pos, d)`.
pub(super) fn closer_to_block(pos: [f64; 3], p: [i32; 3], d: f64) -> bool {
    let dx = pos[0] - (f64::from(p[0]) + 0.5);
    let dy = pos[1] - (f64::from(p[1]) + 0.5);
    let dz = pos[2] - (f64::from(p[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `BlockPos.closerToCenterThan(mob.position(), 2.0)` для `blockPos.above()`.
pub(super) fn closer_to_above(pos: [f64; 3], p: [i32; 3], d: f64) -> bool {
    let dx = pos[0] - (f64::from(p[0]) + 0.5);
    let dy = pos[1] - (f64::from(p[1]) + 1.5);
    let dz = pos[2] - (f64::from(p[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `Fox.FoxEatBerriesGoal.pickSweetBerries`/`pickGlowBerry`.
pub(super) fn eat_berries(m: &mut Mob, c: &mut Ctx, p: [i32; 3]) {
    let info = c.info(p);
    if let Some(age) = info.sweet_berry_age {
        let mut count = 1 + c.next_int(2) + i32::from(age == 3);
        let mouth = m.equipment[0].is_none();
        if mouth {
            count -= 1;
        }
        m.out.push(Out::FoxEatBerries {
            pos: p,
            glow: false,
            count,
            mouth,
        });
    } else if info.glow_berries {
        m.out.push(Out::FoxEatBerries {
            pos: p,
            glow: true,
            count: 1,
            mouth: false,
        });
    }
}

/// `RandomPos.generateRandomDirection`.
pub(super) fn random_dir(c: &mut Ctx, h: i32, v: i32) -> [i32; 3] {
    let x = c.next_int(2 * h + 1) - h;
    let y = c.next_int(2 * v + 1) - v;
    let z = c.next_int(2 * h + 1) - h;
    [x, y, z]
}

/// `RandomPos.generateRandomPosTowardDirection` без дома: `BlockPos.containing`.
///
/// `reach` — размах поиска: у моба с домом точку сдвигает к дому.
pub(super) fn toward(m: &Mob, c: &mut Ctx, reach: f64, d: [i32; 3]) -> [i32; 3] {
    let mut to: [f64; 3] = std::array::from_fn(|i| f64::from(d[i]) + m.pos[i]);
    if let Some((home, _)) = m.home.filter(|_| reach > 1.0) {
        for i in [0, 2] {
            let shift = c.next_double() * reach / 2.0;
            to[i] += if m.pos[i] > f64::from(home[i]) {
                -shift
            } else {
                shift
            };
        }
    }
    to.map(|v| v.floor() as i32)
}

/// `GoalUtils.mobRestricted` и `isRestricted`: моб, который дома или рядом с
/// ним, точек вне дома не берёт.
fn strays(m: &Mob, reach: f64, p: [i32; 3]) -> bool {
    m.home.is_some_and(|(home, radius)| {
        let far = f64::from(radius) + reach + 1.0;
        dist2(home.map(|v| f64::from(v) + 0.5), m.pos) < far * far
            && !m.within_home(p.map(|v| f64::from(v) + 0.5))
    })
}

/// Проверки `DefaultRandomPos` для точки `d` от моба.
fn default_spot(m: &Mob, c: &mut Ctx, reach: f64, d: [i32; 3]) -> Option<[i32; 3]> {
    let p = toward(m, c, reach, d);
    (!outside(c, p) && !strays(m, reach, p) && stable(m, c, p) && !has_malus(m, c, p)).then_some(p)
}

/// `GoalUtils.isOutsideLimits`.
pub(super) fn outside(c: &Ctx, p: [i32; 3]) -> bool {
    p[1] < c.w.min_y || p[1] >= c.w.min_y + 384
}

/// `PathNavigation.isStableDestination`: под точкой цельный блок, у
/// `AmphibiousPathNavigation` — что угодно, кроме воздуха, а водной навигации
/// нужно только, чтобы не был цельным сам блок.
pub(super) fn stable(m: &Mob, c: &Ctx, p: [i32; 3]) -> bool {
    let below = [p[0], p[1] - 1, p[2]];
    match m.nav.kind {
        path::NavKind::Water { .. } => !path::cell(c.w, p).has(path::Cell::RENDERS),
        // `TurtlePathNavigation`: в дальнем плавании — только вода.
        path::NavKind::Amphibious if m.turtle_travel.is_some() => (c.w.water)(p),
        path::NavKind::Amphibious => {
            !(c.w.shape)(below).is_empty()
                || (c.w.water)(below)
                || c.w.cell.is_some() && !path::cell(c.w, below).has(path::Cell::AIR)
        }
        _ => path::cell(c.w, below).has(path::Cell::RENDERS),
    }
}

/// `GoalUtils.hasMalus`.
pub(crate) fn has_malus(m: &Mob, c: &Ctx, p: [i32; 3]) -> bool {
    let walk = crate::walker(m, c.w, c.s.difficulty, false);
    let kind = path::type_static(c.w, &walk, p);
    // Штрафы `AmphibiousNodeEvaluator` живут только пока строится путь.
    if m.nav.kind == path::NavKind::Amphibious
        && matches!(kind, path::PathType::Walkable | path::PathType::WaterBorder)
    {
        return kind.malus() != 0.0;
    }
    walk.malus(kind) != 0.0
}

/// `RandomPos.generateRandomPos`: 10 попыток, лучшая по `getWalkTargetValue`.
pub(crate) fn generate(
    m: &Mob,
    c: &mut Ctx,
    mut next: impl FnMut(&Mob, &mut Ctx) -> Option<[i32; 3]>,
) -> Option<[f64; 3]> {
    let mut best = f64::NEG_INFINITY;
    let mut found = None;
    for _ in 0..10 {
        if let Some(p) = next(m, c) {
            let v = walk_value(m, c, p);
            if v > best {
                best = v;
                found = Some(p);
            }
        }
    }
    found.map(|p| {
        [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]),
            f64::from(p[2]) + 0.5,
        ]
    })
}

/// `DefaultRandomPos.getPos`.
pub fn default_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32) -> Option<[f64; 3]> {
    generate(m, c, |m, c| {
        let d = random_dir(c, h, v);
        default_spot(m, c, f64::from(h), d)
    })
}

/// `DefaultRandomPos.getPosAway`: 10 случайных точек в секторе ±90° от
/// направления «прочь от угрозы», лучшая по `getWalkTargetValue`.
pub(super) fn pos_away(m: &Mob, c: &mut Ctx, h: i32, v: i32, from: [f64; 3]) -> Option<[f64; 3]> {
    let dir = [m.pos[0] - from[0], m.pos[2] - from[2]];
    generate(m, c, |m, c| {
        // `RandomPos.generateRandomDirectionWithinRadians(rand, 0, h, 0, v,
        // dir.x, dir.z, PI / 2)`.
        let theta = path::atan2(dir[1], dir[0]) - std::f64::consts::FRAC_PI_2;
        let theta = theta + (c.next_double() * 2.0 - 1.0) * std::f64::consts::FRAC_PI_2;
        let dist = c.next_double().sqrt() * f64::from(h) * std::f64::consts::SQRT_2;
        let dx = -dist * theta.sin();
        let dz = dist * theta.cos();
        if dx.abs() > f64::from(h) || dz.abs() > f64::from(h) {
            return None;
        }
        let y = c.next_int(2 * v + 1) - v;
        default_spot(
            m,
            c,
            f64::from(h),
            [dx.floor() as i32, y, dz.floor() as i32],
        )
    })
}

/// `DefaultRandomPos.getPosTowards`: 10 точек в ±h/v в секторе ±max_xz
/// радиан от направления к точке; лучшая по `getWalkTargetValue`.
pub(crate) fn pos_towards(
    m: &Mob,
    c: &mut Ctx,
    h: i32,
    v: i32,
    towards: [f64; 3],
    max_xz_radians_from_dir: f64,
) -> Option<[f64; 3]> {
    let dir = [towards[0] - m.pos[0], towards[2] - m.pos[2]];
    generate(m, c, |m, c| {
        let d = dir_within(c, h, v, dir, max_xz_radians_from_dir)?;
        default_spot(m, c, f64::from(h), d)
    })
}

/// `LandRandomPos.getPosTowards`: как [`pos_towards`], но точка выталкивается
/// из блоков вверх и не бывает в воде.
pub(super) fn land_towards(
    m: &Mob,
    c: &mut Ctx,
    h: i32,
    v: i32,
    towards: [f64; 3],
) -> Option<[f64; 3]> {
    let dir = [towards[0] - m.pos[0], towards[2] - m.pos[2]];
    generate(m, c, |m, c| {
        let d = dir_within(c, h, v, dir, std::f64::consts::FRAC_PI_2)?;
        land_cell(m, c, f64::from(h), d)
    })
}

/// `WaterAvoidingRandomFlyingGoal.getPosition`: зависнуть над землёй в той
/// стороне, куда моб смотрит, а нет земли — точка в воздухе.
pub(super) fn fly_pos(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let view = -m.yaw.to_radians();
    fly_along(m, c, [f64::from(view.sin()), f64::from(view.cos())])
}

/// То же в секторе ±90° от направления `dir`.
pub(super) fn fly_along(m: &Mob, c: &mut Ctx, dir: [f64; 2]) -> Option<[f64; 3]> {
    let hover = generate(m, c, |m, c| {
        let d = dir_within(c, 8, 7, dir, std::f64::consts::FRAC_PI_2)?;
        let mut p = toward(m, c, 8.0, d);
        // `FlyingPathNavigation.isStableDestination`: сам блок — опора.
        // У навигации пчелы — любой блок под точкой.
        let steady = if m.species == Species::Bee {
            !path::cell(c.w, [p[0], p[1] - 1, p[2]]).has(path::Cell::AIR)
        } else {
            crate::full_block((c.w.shape)(p))
        };
        if outside(c, p) || strays(m, 8.0, p) || !steady {
            return None;
        }
        let max = c.w.min_y + 383;
        let above = c.next_int(3) + 1;
        let solid = |p: [i32; 3]| path::cell(c.w, p).has(path::Cell::SOLID);
        if solid(p) {
            while p[1] <= max && solid(p) {
                p[1] += 1;
            }
            let floor = p[1];
            while p[1] <= max && p[1] - floor < above && !solid([p[0], p[1] + 1, p[2]]) {
                p[1] += 1;
            }
        }
        (!(c.w.water)(p) && !has_malus(m, c, p)).then_some(p)
    });
    hover.or_else(|| {
        let spot = crate::ghast::AirSpot {
            h: 8,
            v: 4,
            lift: -2,
            dir,
            spread: std::f64::consts::FRAC_PI_2,
            dry: false,
        };
        crate::ghast::air_spot(m, c, &spot)
    })
}

/// `RandomPos.generateRandomDirectionWithinRadians`.
fn dir_within(c: &mut Ctx, h: i32, v: i32, dir: [f64; 2], spread: f64) -> Option<[i32; 3]> {
    let center = dir[1].atan2(dir[0]) - std::f64::consts::FRAC_PI_2;
    let theta = center + (2.0 * c.next_double() - 1.0) * spread;
    let dist = c.next_double().sqrt() * f64::from(h) * std::f64::consts::SQRT_2;
    let (x, z) = (-dist * theta.sin(), dist * theta.cos());
    if x.abs() > f64::from(h) || z.abs() > f64::from(h) {
        return None;
    }
    let y = c.next_int(2 * v + 1) - v;
    Some([x.floor() as i32, y, z.floor() as i32])
}

/// `LandRandomPos.movePosUpOutOfSolid` вместе с проверками точки.
pub(super) fn land_cell(m: &Mob, c: &mut Ctx, reach: f64, d: [i32; 3]) -> Option<[i32; 3]> {
    let mut p = toward(m, c, reach, d);
    if outside(c, p) || strays(m, reach, p) || !stable(m, c, p) {
        return None;
    }
    let max = c.w.min_y + 383;
    while p[1] <= max && path::cell(c.w, p).has(path::Cell::SOLID) {
        p[1] += 1;
    }
    (!(c.w.water)(p) && !has_malus(m, c, p)).then_some(p)
}

/// `LandRandomPos.getPos`.
pub fn land_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32) -> Option<[f64; 3]> {
    generate(m, c, |m, c| {
        let d = random_dir(c, h, v);
        land_cell(m, c, f64::from(h), d)
    })
}

/// `BehaviorUtils.getRandomSwimmablePos`: `DefaultRandomPos.getPos`, пока
/// точка не окажется в воде; после десяти повторов сойдёт и последняя.
pub fn swim_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32) -> Option<[f64; 3]> {
    let mut pos = default_pos(m, c, h, v)?;
    for _ in 0..10 {
        if (c.w.water)(pos.map(|v| v.floor() as i32)) {
            break;
        }
        pos = default_pos(m, c, h, v)?;
    }
    Some(pos)
}

/// `RandomStroll.getTargetSwimPos` мобов с «мозгом»: всё более дальние точки
/// в одну сторону, пока там вода.
pub(super) fn brain_swim_pos(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    const TIERS: [[i32; 2]; 6] = [[1, 1], [3, 3], [5, 5], [6, 5], [7, 7], [10, 7]];
    let mut last: Option<[f64; 3]> = None;
    for [h, v] in TIERS {
        let next = match last {
            None => swim_pos(m, c, h, v),
            Some(p) => {
                let d: [f64; 3] = std::array::from_fn(|i| p[i] - m.pos[i]);
                let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
                let k = [h, v, h].map(f64::from);
                (len > 1.0e-5).then(|| std::array::from_fn(|i| m.pos[i] + d[i] / len * k[i]))
            }
        };
        match next.filter(|p| (c.w.water)(p.map(|v| v.floor() as i32))) {
            Some(p) => last = Some(p),
            None => return last,
        }
    }
    last
}

// --- Сами цели ------------------------------------------------------------

/// `isInFluidDeeperThan(WATER, getFluidJumpThreshold)`.
pub fn deep_water(m: &Mob, w: &World) -> bool {
    if let Some(deep) = m.deep {
        return deep;
    }
    let threshold = m.float_threshold();
    (w.water)([
        m.pos[0].floor() as i32,
        (m.pos[1] + threshold).floor() as i32,
        m.pos[2].floor() as i32,
    ])
}
