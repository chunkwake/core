//! Патрули и рейды.

use super::*;

/// `PatrollingMonster.registerGoals`: `LongDistancePatrolGoal(0.7, 0.595)`.
pub(super) fn patrol() -> Goal {
    Goal::Patrol {
        speed: 0.7,
        leader_speed: 0.595,
        cooldown_until: 0,
    }
}

/// `Raider.HoldGroundAttackGoal.canUse`: патрульный разбойник вне рейда с
/// целью, ещё не агрессивный, и обидчик не игрок.
pub(super) fn hold_ground_eligible(m: &Mob, players: &[Prey]) -> bool {
    m.species.is_raider()
        && m.patrolling
        && m.raider_raid_id.is_none()
        && m.target.is_some()
        && !m.aggressive
        && m.last_hurt_by
            .is_none_or(|(uuid, _)| !players.iter().any(|p| p.uuid == uuid))
}

/// `Raider.HoldGroundAttackGoal.tick`: держать дистанцию 10 блоков, смотреть
/// на цель и изредка подавать ambient-звук; в 10 блоках — перейти в атаку.
pub(super) fn hold_ground_tick(radius_sqr: f64, m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.target else {
        return;
    };
    let Some(p) = c.player(target).or_else(|| c.prey(target)) else {
        return;
    };
    if dist2(m.pos, p.pos) > radius_sqr {
        m.look_ctl.set(p.eye(), 30.0, 30.0);
        if c.next_int(50) == 0 {
            m.out.push(Out::RaiderAmbient);
        }
    } else {
        m.aggressive = true;
    }
}

/// `LongDistancePatrolGoal.canUse` (`canContinueToUse` тот же): патрульный
/// без цели, с точкой пути и вне перерыва после неудачного пути.
pub(super) fn patrol_can_use(m: &Mob, cooldown_until: u32) -> bool {
    m.patrolling
        && m.target.is_none()
        && m.patrol_target.is_some()
        && m.tick_count >= cooldown_until
}

/// `PatrollingMonster.findPatrolTarget`: точка в ±500 блоках по X и Z.
pub fn find_patrol_target(m: &mut Mob, c: &mut Ctx) {
    let b = block_of(m.pos);
    let dx = -500 + c.next_int(1000);
    let dz = -500 + c.next_int(1000);
    m.patrol_target = Some([b[0] + dx, b[1], b[2] + dz]);
}

pub(super) fn block_of(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]
}

/// `Heightmap.Types.MOTION_BLOCKING_NO_LEAVES` у столбца рядом с `near`:
/// первый воздух над твёрдым блоком или жидкостью, листва не в счёт.
/// ИИ видит только клетки, поэтому столбец ищется в ±64 блоках от моба.
pub(super) fn column_top(c: &Ctx, x: i32, z: i32, near: i32) -> i32 {
    let blocks = |y: i32| {
        let cell = path::cell(c.w, [x, y, z]);
        cell.kind != path::PathType::Leaves
            && (cell.has(path::Cell::SOLID)
                || matches!(cell.kind, path::PathType::Water | path::PathType::Lava))
    };
    let mut y = near;
    if blocks(y) {
        while y < near + 64 && blocks(y) {
            y += 1;
        }
        return y;
    }
    while y > c.w.min_y && y > near - 64 {
        if blocks(y - 1) {
            return y;
        }
        y -= 1;
    }
    near
}

/// `LongDistancePatrolGoal.tick`: когда путь кончился — лидер у цели берёт
/// новую, иначе шаг на 10 блоков к цели с уводом вбок (`yRot(90) × 0.4`);
/// лидер раздаёт точку спутникам в 16 блоках. Без спутников патруль
/// распадается. Неудачный путь — случайный шаг и перерыв 200 тиков.
pub(super) fn patrol_tick(
    speed: f64,
    leader_speed: f64,
    cooldown_until: &mut u32,
    m: &mut Mob,
    c: &mut Ctx,
) {
    if !m.nav.is_done() {
        return;
    }
    let leader = m.patrol_leader;
    let reach = m.size().0 / 2.0 + 16.0;
    let (_, h) = m.size();
    let me = c.s.entity_id;
    let companions =
        c.s.kin
            .iter()
            .filter(|k| {
                k.id != me
                    && k.species.is_raider()
                    && (k.pos[0] - m.pos[0]).abs() <= reach
                    && (k.pos[2] - m.pos[2]).abs() <= reach
                    && k.pos[1] <= m.pos[1] + h + 16.0
                    && k.pos[1] >= m.pos[1] - 16.0 - k.species.size().1
            })
            .count();
    if m.patrolling && companions == 0 {
        m.patrolling = false;
        return;
    }
    let Some(t) = m.patrol_target else {
        return;
    };
    let center = [
        f64::from(t[0]) + 0.5,
        f64::from(t[1]) + 0.5,
        f64::from(t[2]) + 0.5,
    ];
    if leader && dist2(center, m.pos) < 100.0 {
        find_patrol_target(m, c);
        return;
    }
    let target = [
        f64::from(t[0]) + 0.5,
        f64::from(t[1]),
        f64::from(t[2]) + 0.5,
    ];
    let dir = [
        m.pos[0] - target[0],
        m.pos[1] - target[1],
        m.pos[2] - target[2],
    ];
    // `Vec3.yRot(90°)`: x' = x·cos + z·sin, z' = z·cos − x·sin (в float).
    let (cos, sin) = (
        f64::from(std::f32::consts::FRAC_PI_2.cos()),
        f64::from(std::f32::consts::FRAC_PI_2.sin()),
    );
    let rot = [
        dir[0] * cos + dir[2] * sin,
        dir[1],
        dir[2] * cos - dir[0] * sin,
    ];
    let aim = [
        rot[0] * 0.4 + target[0],
        rot[1] * 0.4 + target[1],
        rot[2] * 0.4 + target[2],
    ];
    let v = [aim[0] - m.pos[0], aim[1] - m.pos[1], aim[2] - m.pos[2]];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let n = if len < 1.0e-5 {
        [0.0; 3]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    };
    let dest = block_of([
        n[0] * 10.0 + m.pos[0],
        n[1] * 10.0 + m.pos[1],
        n[2] * 10.0 + m.pos[2],
    ]);
    let near = block_of(m.pos)[1];
    let bp = [dest[0], column_top(c, dest[0], dest[2], near), dest[2]];
    let to = [f64::from(bp[0]), f64::from(bp[1]), f64::from(bp[2])];
    if !move_to(m, c, to, 1, if leader { leader_speed } else { speed }) {
        // `moveRandomly`: точка в ±8 блоках на высоте столбца.
        let b = block_of(m.pos);
        let x = b[0] - 8 + c.next_int(16);
        let z = b[2] - 8 + c.next_int(16);
        let y = column_top(c, x, z, b[1]);
        move_to(m, c, [f64::from(x), f64::from(y), f64::from(z)], 1, speed);
        *cooldown_until = m.tick_count + 200;
    } else if leader {
        m.out.push(Out::PatrolTarget(bp));
    }
}

/// `Raider.ALLOWED_ITEMS` / `is_ominous_banner`: белое знамя с именем
/// `block.minecraft.ominous_banner` и без задержки подбора.
pub(super) fn is_ominous_banner_stack(stack: &crate::Stack) -> bool {
    chunkwake_protocol::components::get(stack.extra)
        .custom_name
        .as_deref()
        .is_some_and(|name| name.contains("block.minecraft.ominous_banner"))
}

/// `Raider.ObtainRaidLeaderBannerGoal.cannotPickUpBanner`.
pub(super) fn cannot_pick_up_banner(m: &Mob) -> bool {
    !crate::can_be_patrol_leader(m.species)
        || !m.raider_raid_ongoing
        || m.raider_raid_has_leader
        || m.equipment[5].as_ref().is_some_and(is_ominous_banner_stack)
}

/// `ObtainRaidLeaderBannerGoal.canUse`: ближайшее доступное знамя в
/// `boundingBox.inflate(follow_range, 8, follow_range)`.
pub(super) fn ominous_banner_near(m: &Mob, c: &Ctx) -> Option<i32> {
    let range = m.follow_range();
    let (w, h) = m.size();
    c.s.items
        .iter()
        .filter(|i| i.ominous_banner && i.pickup_delay == 0)
        .filter(|i| {
            (i.pos[0] - m.pos[0]).abs() <= range + w / 2.0 + 0.125
                && (i.pos[2] - m.pos[2]).abs() <= range + w / 2.0 + 0.125
                && i.pos[1] <= m.pos[1] + h + 8.0
                && i.pos[1] + 0.25 >= m.pos[1] - 8.0
        })
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|i| i.id)
}

/// `ObtainRaidLeaderBannerGoal.tick`: поднять знамя в 1.414 блока.
pub(super) fn obtain_banner_tick(item: Option<i32>, m: &mut Mob, c: &mut Ctx) {
    let Some(id) = item else { return };
    let Some(item) = c.s.items.iter().find(|i| i.id == id) else {
        return;
    };
    if dist2(m.pos, item.pos) < 1.414 * 1.414 {
        m.out.push(Out::RaidBannerPickup(id));
    }
}

/// `PathfindToRaidGoal.tick`: раз в 20 тиков зовёт соседних разбойников,
/// при простое навигации идёт к центру рейда (15×4, ±90°).
pub(super) fn raid_pathfind_tick(speed: f64, next_recruit: &mut u32, m: &mut Mob, c: &mut Ctx) {
    let Some(center) = m.raider_raid_center else {
        return;
    };
    if m.tick_count >= *next_recruit {
        *next_recruit = m.tick_count.saturating_add(20);
        m.out.push(Out::RaidRecruit);
    }
    if m.nav.is_done() {
        let center = [
            f64::from(center[0].floor() as i32) + 0.5,
            f64::from(center[1].floor() as i32),
            f64::from(center[2].floor() as i32) + 0.5,
        ];
        if let Some(dest) = pos_towards(m, c, 15, 4, center, std::f64::consts::FRAC_PI_2) {
            move_to(m, c, dest, 1, speed);
        }
    }
}

/// `Raider.RaiderMoveThroughVillageGoal.canUse`: рейд активен и не окончен,
/// нет цели и есть непосещённый дом (`minecraft:home`) в 48 блоках.
pub(super) fn raid_move_village_can_use(
    m: &Mob,
    c: &mut Ctx,
    poi: &mut Option<[i32; 3]>,
    visited: &mut Vec<[i32; 3]>,
    stuck: &mut bool,
) -> bool {
    if visited.len() > 2 {
        visited.remove(0);
    }
    if !m.raider_raid_ongoing || m.target.is_some() {
        return false;
    }
    let base = block_of(m.pos);
    let homes: Vec<[i32; 3]> = m
        .raid_homes
        .iter()
        .copied()
        .filter(|h| !visited.contains(h))
        .filter(|h| {
            let dx = i64::from(h[0] - base[0]);
            let dy = i64::from(h[1] - base[1]);
            let dz = i64::from(h[2] - base[2]);
            dx * dx + dy * dy + dz * dz <= 48 * 48
        })
        .collect();
    if homes.is_empty() {
        return false;
    }
    let pick = c.next_int(homes.len() as i32) as usize;
    *poi = Some(homes[pick]);
    *stuck = false;
    true
}

/// `Raider.RaiderMoveThroughVillageGoal.tick`: при конце пути — новая точка
/// в 16×7 (или 8×7) в секторе ±18°/±90° к дому; иначе застревает.
pub(super) fn raid_move_village_tick(
    speed: f64,
    poi: Option<[i32; 3]>,
    stuck: &mut bool,
    m: &mut Mob,
    c: &mut Ctx,
) {
    let Some(p) = poi else { return };
    if !m.nav.is_done() {
        return;
    }
    let center = [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]),
        f64::from(p[2]) + 0.5,
    ];
    let dest = match pos_towards(m, c, 16, 7, center, std::f64::consts::PI / 10.0) {
        Some(d) => Some(d),
        None => pos_towards(m, c, 8, 7, center, std::f64::consts::FRAC_PI_2),
    };
    match dest {
        Some(dest) => {
            move_to(m, c, dest, 1, speed);
        }
        None => *stuck = true,
    }
}
