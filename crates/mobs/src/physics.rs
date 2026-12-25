//! Столкновения и движение.

use super::*;

pub(super) const EPS: f64 = 1e-7;

/// Есть ли хоть одна коробка в области `lo..hi` — [`colliders_into`] без
/// списка: выход на первой (поиск пути спрашивает только «пусто ли»).
pub(super) fn any_collider(lo: [f64; 3], hi: [f64; 3], w: &World) -> bool {
    let r = |v: f64| (v - EPS).floor() as i32;
    for x in r(lo[0])..=r(hi[0] + 2.0 * EPS) {
        for y in r(lo[1]) - 1..=r(hi[1] + 2.0 * EPS) {
            for z in r(lo[2])..=r(hi[2] + 2.0 * EPS) {
                for b in (w.shape)([x, y, z]) {
                    if b[3] + x as f64 > lo[0]
                        && b[0] + (x as f64) < hi[0]
                        && b[4] + y as f64 > lo[1]
                        && b[1] + (y as f64) < hi[1]
                        && b[5] + z as f64 > lo[2]
                        && b[2] + (z as f64) < hi[2]
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Коробки блоков, задевающих область `lo..hi`, в мировых координатах, в
/// готовый буфер (он очищается): без аллокации на каждый шаг моба. Снизу
/// берётся лишний слой: забор и стена выше своего блока.
pub(super) fn colliders_into(lo: [f64; 3], hi: [f64; 3], w: &World, out: &mut Vec<[f64; 6]>) {
    out.clear();
    let r = |v: f64| (v - EPS).floor() as i32;
    for x in r(lo[0])..=r(hi[0] + 2.0 * EPS) {
        for y in r(lo[1]) - 1..=r(hi[1] + 2.0 * EPS) {
            for z in r(lo[2])..=r(hi[2] + 2.0 * EPS) {
                for b in (w.shape)([x, y, z]) {
                    let a = [
                        b[0] + x as f64,
                        b[1] + y as f64,
                        b[2] + z as f64,
                        b[3] + x as f64,
                        b[4] + y as f64,
                        b[5] + z as f64,
                    ];
                    if a[3] > lo[0]
                        && a[0] < hi[0]
                        && a[4] > lo[1]
                        && a[1] < hi[1]
                        && a[5] > lo[2]
                        && a[2] < hi[2]
                    {
                        out.push(a);
                    }
                }
            }
        }
    }
}

/// Буферы `collide_move` (thread-local, переиспользуются).
pub(super) type CollideScratch = (Vec<[f64; 6]>, Vec<[f64; 6]>, Vec<f32>);

thread_local! {
    pub(super) static COLLIDE_SCRATCH: std::cell::RefCell<CollideScratch> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
}

/// `Shapes.collide`: сколько коробка `lo..hi` пройдёт по оси `axis` на `d`.
pub(super) fn collide(
    lo: [f64; 3],
    hi: [f64; 3],
    axis: usize,
    mut d: f64,
    boxes: &[[f64; 6]],
) -> f64 {
    if d == 0.0 {
        return 0.0;
    }
    let (o1, o2) = ((axis + 1) % 3, (axis + 2) % 3);
    for b in boxes {
        let overlaps = |o: usize| b[o + 3] - EPS > lo[o] && b[o] + EPS < hi[o];
        if !overlaps(o1) || !overlaps(o2) {
            continue;
        }
        if d > 0.0 && b[axis] >= hi[axis] - EPS {
            d = d.min(b[axis] - hi[axis]);
        } else if d < 0.0 && b[axis + 3] <= lo[axis] + EPS {
            d = d.max(b[axis + 3] - lo[axis]);
        }
    }
    d
}

/// `Entity.collideWithShapes`: оси по `Direction.axisStepOrder` — Y, затем
/// большая из X и Z.
pub(super) fn collide_all(
    lo: [f64; 3],
    hi: [f64; 3],
    mv: [f64; 3],
    boxes: &[[f64; 6]],
) -> [f64; 3] {
    let order = if mv[0].abs() < mv[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    };
    let mut done = [0.0; 3];
    for axis in order {
        let l = [lo[0] + done[0], lo[1] + done[1], lo[2] + done[2]];
        let h = [hi[0] + done[0], hi[1] + done[1], hi[2] + done[2]];
        done[axis] = collide(l, h, axis, mv[axis], boxes);
    }
    done
}

/// `Entity.collide` с подъёмом на ступень `step`.
pub(super) fn collide_move(
    pos: [f64; 3],
    half: f64,
    h: f64,
    mv: [f64; 3],
    on_ground: bool,
    step: f64,
    w: &World,
) -> [f64; 3] {
    COLLIDE_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        let (first, boxes, heights) = &mut *scratch;
        collide_move_in(pos, half, h, mv, on_ground, step, w, first, boxes, heights)
    })
}

/// Тело [`collide_move`] с буферами вызывающего.
#[allow(clippy::too_many_arguments)]
pub(super) fn collide_move_in(
    pos: [f64; 3],
    half: f64,
    h: f64,
    mv: [f64; 3],
    on_ground: bool,
    step: f64,
    w: &World,
    first: &mut Vec<[f64; 6]>,
    boxes: &mut Vec<[f64; 6]>,
    heights: &mut Vec<f32>,
) -> [f64; 3] {
    let lo = [pos[0] - half, pos[1], pos[2] - half];
    let hi = [pos[0] + half, pos[1] + h, pos[2] + half];
    let span = |a: [f64; 3], b: [f64; 3], m: [f64; 3]| {
        let l = [
            a[0] + m[0].min(0.0),
            a[1] + m[1].min(0.0),
            a[2] + m[2].min(0.0),
        ];
        let u = [
            b[0] + m[0].max(0.0),
            b[1] + m[1].max(0.0),
            b[2] + m[2].max(0.0),
        ];
        (l, u)
    };
    let (l, u) = span(lo, hi, mv);
    colliders_into(l, u, w, first);
    let got = collide_all(lo, hi, mv, first);
    let landed = got[1] != mv[1] && mv[1] < 0.0;
    if step <= 0.0 || !(landed || on_ground) || (got[0] == mv[0] && got[2] == mv[2]) {
        return got;
    }
    let shift = if landed { got[1] } else { 0.0 };
    let glo = [lo[0], lo[1] + shift, lo[2]];
    let ghi = [hi[0], hi[1] + shift, hi[2]];
    let (mut l, u) = span(glo, ghi, [mv[0], step, mv[2]]);
    if !landed {
        l[1] -= 1.0e-5f32 as f64;
    }
    colliders_into(l, u, w, boxes);
    // `collectCandidateStepUpHeights`: верхние и нижние грани коробок от пола.
    let skip = got[1] as f32;
    heights.clear();
    for b in boxes.iter() {
        for y in [b[1], b[4]] {
            let rel = (y - glo[1]) as f32;
            if rel >= 0.0 && rel != skip && rel as f64 <= step && !heights.contains(&rel) {
                heights.push(rel);
            }
        }
    }
    heights.sort_by(f32::total_cmp);
    let flat = got[0] * got[0] + got[2] * got[2];
    for &h in heights.iter() {
        let up = collide_all(glo, ghi, [mv[0], h as f64, mv[2]], boxes);
        if up[0] * up[0] + up[2] * up[2] > flat {
            return [up[0], up[1] + shift, up[2]];
        }
    }
    got
}

/// `LivingEntity.getFrictionInfluencedSpeed`: на обычном блоке (`friction` 0.6,
/// `friction_modifier` 1.0 → `f = 0.6`) это `speed * 0.216 / f³`, то есть `speed`.
/// На скользком блоке (лёд, `f` больше 0.6) скорость выше.
pub(super) fn friction_speed(speed: f64, friction: f64) -> f64 {
    if friction > 0.6 {
        speed * 0.21600002 / (friction * friction * friction)
    } else {
        speed
    }
}

/// Поза бриза вне стрельбы: `BreezeAi.SlideToTargetSink` скользит, пока у
/// навигации есть путь (`Slide.checkExtraStartConditions`: на земле и не в
/// воде), в воздухе — `LONG_JUMPING`, иначе `STANDING`.
pub fn breeze_pose(on_ground: bool, in_water: bool, path_done: bool) -> u8 {
    if !on_ground {
        POSE_LONG_JUMPING
    } else if !in_water && !path_done {
        POSE_SLIDING
    } else {
        POSE_STANDING
    }
}

pub(super) fn in_water(m: &Mob, w: &World) -> bool {
    (w.water)([
        m.pos[0].floor() as i32,
        (m.pos[1] + 0.1).floor() as i32,
        m.pos[2].floor() as i32,
    ])
}

/// `Entity.isInLiquid`: вода или лава в клетке ног. Для `CubeMobFloatGoal` и
/// `CubeMobRandomDirectionGoal` ваниль проверяет именно жидкость, а не только воду.
pub(super) fn in_liquid(m: &Mob, w: &World) -> bool {
    if in_water(m, w) {
        return true;
    }
    let p = [
        m.pos[0].floor() as i32,
        (m.pos[1] + 0.1).floor() as i32,
        m.pos[2].floor() as i32,
    ];
    w.cell.is_some_and(|f| f(p).kind == path::PathType::Lava)
}

/// Один тик движения (`LivingEntity.travel` + `Entity.move`): `forward` — ускорение вдоль `yaw`.
/// Возвращает, упёрся ли моб по горизонтали.
pub fn travel(m: &mut Mob, forward: f64, w: &World) -> bool {
    if m.sulfur_filled() {
        return sulfur::travel_filled(m, forward, w);
    }
    // `Bat.tick`: спящая прижата к потолку и не движется.
    if m.species == Species::Bat && m.bat_resting {
        m.vel = [0.0; 3];
        m.pos[1] = m.pos[1].floor() + 1.0 - m.size().1;
        m.on_ground = false;
        return false;
    }
    let water = in_water(m, w);
    let lava = !water
        && w.cell.is_some_and(|f| {
            f([
                m.pos[0].floor() as i32,
                (m.pos[1] + 0.1).floor() as i32,
                m.pos[2].floor() as i32,
            ])
            .kind
                == path::PathType::Lava
        });
    // `moveRelative(amount, (xxa, 0, zza))`: в воде 0.02; на земле
    // `getFrictionInfluencedSpeed` — скорость моба (`Mob.setSpeed` ставит и
    // `zza`, поэтому на земле ускорение — скорость в квадрате: корова с
    // `movement_speed` 0.2 разгоняется на 0.04 за тик); в воздухе 0.02.
    // `Phantom.travel` → `travelFlying(input, 0.2f)`: в воздухе 0.2,
    // в воде и лаве 0.02.
    let amount = if m.species == Species::Phantom {
        if water || lava { 0.02 } else { 0.2 }
    } else if water && m.species.is_nautilus() {
        m.move_speed
    } else if water {
        0.02
    } else if m.on_ground {
        friction_speed(m.move_speed, GROUND_FRICTION)
    } else {
        AIR_ACCEL
    };
    let (mut ix, mut iy, mut iz) = (m.xxa, m.yya, forward);
    let l2 = ix * ix + iy * iy + iz * iz;
    if l2 >= 1.0e-7 {
        if l2 > 1.0 {
            let l = l2.sqrt();
            ix /= l;
            iy /= l;
            iz /= l;
        }
        ix *= amount;
        iy *= amount;
        iz *= amount;
        // `Entity.getInputVector`: угол во float и табличные `Mth.sin`/`Mth.cos`.
        let yaw = f64::from(m.yaw * 0.017453292f32);
        let (sin, cos) = (
            f64::from(chunkwake_worldgen::carver::sin(yaw)),
            f64::from(chunkwake_worldgen::carver::cos(yaw)),
        );
        m.vel[0] += ix * cos - iz * sin;
        m.vel[1] += iy;
        m.vel[2] += iz * cos + ix * sin;
    }
    // `handleOnClimbable`: паук на стене не разгоняется и не падает быстро.
    let climb = m.species == Species::Spider && m.climbing;
    if climb && !water {
        m.vel[0] = m.vel[0].clamp(-0.15, 0.15);
        m.vel[2] = m.vel[2].clamp(-0.15, 0.15);
        m.vel[1] = m.vel[1].max(-0.15);
    }

    let (wd, h) = m.size();
    let half = wd / 2.0;
    let want = m.vel;
    let [dx, dy, dz] = if m.no_physics {
        want
    } else {
        collide_move(m.pos, half, h, want, m.on_ground, STEP, w)
    };
    m.pos = [m.pos[0] + dx, m.pos[1] + dy, m.pos[2] + dz];
    m.on_ground = want[1] < 0.0 && dy != want[1];
    let blocked = (dx - want[0]).abs() > EPS || (dz - want[2]).abs() > EPS;
    if (dy - want[1]).abs() > EPS {
        m.vel[1] = 0.0;
    }
    if (dx - want[0]).abs() > EPS {
        m.vel[0] = 0.0;
    }
    if (dz - want[2]).abs() > EPS {
        m.vel[2] = 0.0;
    }
    // Лезет вверх, пока упирается (или прыгает).
    if climb && (blocked || (m.jump && !water)) {
        m.vel[1] = 0.2;
    }
    if m.species == Species::Phantom {
        // `LivingEntity.travelFlying`: гравитации нет, сопротивление 0.91
        // в воздухе, 0.8 в воде и 0.5 в лаве.
        let drag = if water {
            0.8
        } else if lava {
            0.5
        } else {
            0.91
        };
        m.vel = m.vel.map(|v| v * drag);
    } else if water && m.species.is_nautilus() {
        // `AbstractNautilus.travelInWater`: нейтральная плавучесть и сопротивление 0.9.
        m.vel = m.vel.map(|v| v * 0.9);
    } else if water {
        // Всплывают сами только с `FloatGoal` (прыжок в жидкости, `tick`).
        m.vel = [m.vel[0] * 0.8, m.vel[1] * 0.8 - 0.02, m.vel[2] * 0.8];
    } else {
        let f = if m.on_ground {
            GROUND_FRICTION
        } else {
            AIR_FRICTION
        };
        // `Allay.travel` -> `LivingEntity.travelFlying`: gravity is never
        // applied, even when the allay has no active MoveTo control.
        if m.species != Species::Allay {
            // `getEffectiveGravity`: без гравитации сопротивление остаётся.
            let pull = if m.no_gravity {
                0.0
            } else {
                m.attr("minecraft:gravity", GRAVITY)
            };
            m.vel[1] = (m.vel[1] - pull) * AIR_DRAG;
        }
        // Курица планирует (`Chicken.aiStep`).
        if m.species == Species::Chicken && !m.on_ground && m.vel[1] < 0.0 {
            m.vel[1] *= 0.6;
        }
        m.vel[0] *= f;
        m.vel[2] *= f;
    }
    // `Bat.tick`: вертикальная скорость гаснет после `travel`.
    if m.species == Species::Bat {
        m.vel[1] *= 0.6;
    }
    blocked
}

pub(super) fn wrap(a: f32) -> f32 {
    let mut a = a % 360.0;
    if a >= 180.0 {
        a -= 360.0;
    }
    if a < -180.0 {
        a += 360.0;
    }
    a
}

pub fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// `TropicalFish.packVariant`: `Pattern | baseColor << 16 | patternColor << 24`.
pub fn tropical_variant(pattern: u8, base_color: u8, pattern_color: u8) -> i32 {
    i32::from(pattern) | (i32::from(base_color) << 16) | (i32::from(pattern_color) << 24)
}

/// `Mob.createNavigation`: рыбы и светящийся спрут ходят
/// `WaterBoundPathNavigation`, паук — `WallClimberNavigation`, остальные —
/// `GroundPathNavigation`.
pub(super) fn navigation_for(species: Species) -> Navigation {
    match species {
        Species::Cod
        | Species::Nautilus
        | Species::ZombieNautilus
        | Species::Salmon
        | Species::GlowSquid
        | Species::Squid
        | Species::TropicalFish
        | Species::Pufferfish
        | Species::Guardian
        | Species::ElderGuardian
        | Species::Tadpole => Navigation::water(false),
        Species::Dolphin => Navigation::water(true),
        Species::Bat | Species::Phantom | Species::Ghast | Species::Allay => Navigation::flying(),
        Species::Bee => Navigation::flying(),
        Species::Drowned => Navigation::amphibious(),
        Species::Axolotl => Navigation::amphibious(),
        _ => Navigation::new(matches!(species, Species::Spider | Species::CaveSpider)),
    }
}

/// Моб для поиска пути.
pub fn walker(m: &Mob, w: &World, difficulty: u8, in_water: bool) -> path::Walker {
    let (width, height) = m.size();
    let animal = m.species.is_animal();
    let aquatic = matches!(
        m.species,
        Species::Cod
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::Salmon
            | Species::GlowSquid
            | Species::Squid
            | Species::Dolphin
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Guardian
            | Species::ElderGuardian
    );
    path::Walker {
        pos: m.pos,
        width,
        height,
        on_ground: m.on_ground,
        in_water,
        step: m.step_height() as f32,
        max_fall: path::max_fall_distance(m.target.is_some(), m.health, m.max_health(), difficulty),
        speed: m.move_speed as f32,
        can_float: m.species.can_float(),
        can_open_doors: m.can_break_doors,
        can_pass_doors: true,
        can_walk_over_fences: false,
        malus: if aquatic {
            path::WATER_MALUS
        } else if matches!(m.species, Species::Drowned | Species::Axolotl) {
            path::AMPHIBIOUS_MALUS
        } else if m.species == Species::Strider {
            path::STRIDER_MALUS
        } else if animal {
            path::ANIMAL_MALUS
        } else {
            &[]
        },
        min_y: w.min_y,
    }
}
