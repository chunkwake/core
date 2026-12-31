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

/// `Entity.checkSupportingBlock`: блок, на котором стоит тело `width` с
/// ногами в `pos`. Из нескольких берётся ближайший к ногам.
pub fn support(pos: [f64; 3], width: f64, w: &World) -> Option<[i32; 3]> {
    let half = width / 2.0;
    let cell = |v: f64| v.floor() as i32;
    let (x, y, z) = (cell(pos[0]), cell(pos[1]), cell(pos[2]));
    let (x0, x1) = (cell(pos[0] - half), cell(pos[0] + half));
    let (z0, z1) = (cell(pos[2] - half), cell(pos[2] + half));
    let holds = |c: [i32; 3]| {
        (w.shape)(c).iter().any(|b| {
            let at = |i: usize, axis: usize| b[i] + f64::from(c[axis]);
            at(1, 1) < pos[1]
                && at(4, 1) > pos[1] - 1.0e-6
                && at(0, 0) < pos[0] + half
                && at(3, 0) > pos[0] - half
                && at(2, 2) < pos[2] + half
                && at(5, 2) > pos[2] - half
        })
    };
    // Колонка под центром всегда ближе соседних. Ровно на границе клеток
    // блок своей клетки ноги держать не может.
    if pos[1] - f64::from(y) >= 1.0e-6 && holds([x, y, z]) {
        return Some([x, y, z]);
    }
    if holds([x, y - 1, z]) {
        return Some([x, y - 1, z]);
    }
    let mut best: Option<(f64, [i32; 3])> = None;
    for y in y - 2..=y {
        for z in z0..=z1 {
            for x in x0..=x1 {
                let c = [x, y, z];
                let far: f64 = (0..3)
                    .map(|i| (f64::from(c[i]) + 0.5 - pos[i]).powi(2))
                    .sum();
                // При равенстве ваниль оставляет больший `BlockPos`: Y, Z, X.
                if best.is_none_or(|(d, _)| far <= d) && holds(c) {
                    best = Some((far, c));
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

/// `Entity.getOnPos(down)`: клетка на `down` ниже ног в колонке опоры.
pub fn on_cell(pos: [f64; 3], width: f64, down: f64, w: &World) -> [i32; 3] {
    on_cell_of(support(pos, width, w), pos, down, w)
}

/// То же по уже найденной опоре: она одна на все `down`.
pub fn on_cell_of(hold: Option<[i32; 3]>, pos: [f64; 3], down: f64, w: &World) -> [i32; 3] {
    let plain = [pos[0], pos[1] - down, pos[2]].map(|v| v.floor() as i32);
    match hold {
        // Забор, ограда и калитка выше блока: опора — они сами.
        Some(c) if down <= 0.5 && (w.shape)(c).iter().any(|b| b[4] > 1.0) => c,
        Some(c) => [c[0], plain[1], c[2]],
        None => plain,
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

pub(super) fn in_water(m: &Mob, w: &World) -> bool {
    if let Some((water, _)) = m.wet {
        return water;
    }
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

/// `Entity.isFree`: рамка в `pos` не задевает ни блоков, ни воды.
pub fn is_free(pos: [f64; 3], half: f64, h: f64, w: &World) -> bool {
    let lo = [pos[0] - half, pos[1], pos[2] - half];
    let hi = [pos[0] + half, pos[1] + h, pos[2] + half];
    if any_collider(lo, hi, w) {
        return false;
    }
    let [a, b] = [lo.map(|v| v.floor() as i32), hi.map(|v| v.ceil() as i32)];
    !(a[0]..b[0]).any(|x| (a[1]..b[1]).any(|y| (a[2]..b[2]).any(|z| (w.water)([x, y, z]))))
}

/// `LivingEntity.getFluidFallingAdjustedMovement`: в воде тонут медленно.
fn sink(vy: f64, gravity: f64, falling: bool) -> f64 {
    let step = gravity / 16.0;
    if gravity == 0.0 {
        vy
    } else if falling && (vy - 0.005).abs() >= 0.003 && (vy - step).abs() < 0.003 {
        -0.003
    } else {
        vy - step
    }
}

/// `PowderSnowBlock.FALLING_COLLISION_SHAPE`: упавшего с высоты больше 2.5
/// блока рыхлый снег один тик держит на 0.9 — внутри него моб ещё не считается.
pub fn perched_on_snow(m: &Mob, fall: f64) -> bool {
    m.on_ground && fall > 2.5 && (m.pos[1] - m.pos[1].floor() - f64::from(0.9f32)).abs() < 1.0e-6
}

/// `Block.entityInside` и `stepOn` блоков, меняющих движение, после шага
/// моба: вязнет, сползает по мёду, несётся пузырями. `true` — высота
/// падения сброшена.
pub fn block_contact(m: &mut Mob, w: &World) -> bool {
    let Some(surface) = w.surface else {
        return false;
    };
    // `getOldDeltaY`/`getNewDeltaY`: скорость до трения и тяжести тика.
    let old_dy = |vy: f64| vy / f64::from(0.98f32) + 0.08;
    let new_dy = |vy: f64| (vy - 0.08) * f64::from(0.98f32);
    if m.on_ground {
        let on = surface([m.pos[0], m.pos[1] - 0.2, m.pos[2]].map(|v| v.floor() as i32));
        if on.grip == Grip::Slime && m.vel[1].abs() < 0.1 {
            let k = 0.4 + m.vel[1].abs() * 0.2;
            m.vel[0] *= k;
            m.vel[2] *= k;
        }
    }
    let (width, h) = m.size();
    let half = width / 2.0 - 1.0e-5;
    let a = [m.pos[0] - half, m.pos[1] + 1.0e-5, m.pos[2] - half].map(|v| v.floor() as i32);
    let b = [m.pos[0] + half, m.pos[1] + h - 1.0e-5, m.pos[2] + half].map(|v| v.floor() as i32);
    let feet = m.pos.map(|v| v.floor() as i32);
    let mut reset = false;
    for x in a[0]..=b[0] {
        for y in a[1]..=b[1] {
            for z in a[2]..=b[2] {
                let p = [x, y, z];
                match surface(p).grip {
                    Grip::None | Grip::Slime => {}
                    Grip::Web => {
                        m.stuck = [0.25, f64::from(0.05f32), 0.25];
                        reset = true;
                    }
                    Grip::Berries => {
                        if !matches!(m.species, Species::Fox | Species::Bee) {
                            m.stuck = [f64::from(0.8f32), 0.75, f64::from(0.8f32)];
                            reset = true;
                        }
                    }
                    Grip::Snow => {
                        if surface(feet).grip == Grip::Snow && m.species != Species::Frostbite {
                            m.stuck = [f64::from(0.9f32), 1.5, f64::from(0.9f32)];
                            reset = true;
                        }
                    }
                    Grip::Honey => {
                        let reach = 0.4375 + width / 2.0;
                        let near = |v: f64, c: i32| (f64::from(c) + 0.5 - v).abs() + 1.0e-7 > reach;
                        let vy = old_dy(m.vel[1]);
                        if !m.on_ground
                            && m.pos[1] <= f64::from(y) + 0.9375 - 1.0e-7
                            && vy < -0.08
                            && (near(m.pos[0], x) || near(m.pos[2], z))
                        {
                            if vy < -0.13 {
                                let k = -0.05 / vy;
                                m.vel[0] *= k;
                                m.vel[2] *= k;
                            }
                            m.vel[1] = new_dy(-0.05);
                            reset = true;
                        }
                    }
                    Grip::Bubbles { drag } => {
                        let up = [x, y + 1, z];
                        let above = (w.shape)(up).is_empty() && !(w.water)(up);
                        m.vel[1] = bubble_push(m.vel[1], drag, above);
                        reset |= !above;
                    }
                }
            }
        }
    }
    reset
}

/// Один тик движения (`LivingEntity.travel` + `Entity.move`): `forward` — ускорение вдоль `yaw`.
/// Возвращает, упёрся ли моб по горизонтали.
pub fn travel(m: &mut Mob, forward: f64, w: &World) -> bool {
    if m.sulfur_filled() {
        return sulfur::travel_filled(m, forward, w);
    }
    // `Squid.travel`: только перенос, скорость считает `squid::after_move`.
    if matches!(m.species, Species::Squid | Species::GlowSquid) {
        let (wd, h) = m.size();
        let mut want = m.vel;
        let stuck = std::mem::take(&mut m.stuck);
        if stuck != [0.0; 3] {
            want = std::array::from_fn(|i| want[i] * stuck[i]);
            m.vel = [0.0; 3];
        }
        let got = collide_move(m.pos, wd / 2.0, h, want, m.on_ground, STEP, w);
        m.pos = std::array::from_fn(|i| m.pos[i] + got[i]);
        m.on_ground = want[1] < 0.0 && got[1] != want[1];
        for i in 0..3 {
            if (got[i] - want[i]).abs() > EPS {
                m.vel[i] = 0.0;
            }
        }
        return (got[0] - want[0]).abs() > EPS || (got[2] - want[2]).abs() > EPS;
    }
    // `Bat.tick`: спящая прижата к потолку и не движется.
    if m.species == Species::Bat && m.bat_resting {
        m.vel = [0.0; 3];
        m.pos[1] = m.pos[1].floor() + 1.0 - m.size().1;
        m.on_ground = false;
        return false;
    }
    // `HappyGhast.canSimulateMovement`: под управлением летит клиент.
    if m.species == Species::HappyGhast && m.steered() {
        m.vel = [0.0; 3];
        return false;
    }
    let water = in_water(m, w);
    let lava = !water
        && m.wet.map(|(_, lava)| lava).unwrap_or_else(|| {
            w.cell.is_some_and(|f| {
                f([
                    m.pos[0].floor() as i32,
                    (m.pos[1] + 0.1).floor() as i32,
                    m.pos[2].floor() as i32,
                ])
                .kind
                    == path::PathType::Lava
            })
        });
    // `moveRelative(amount, (xxa, 0, zza))`: в воде 0.02; на земле
    // `getFrictionInfluencedSpeed` — скорость моба (`Mob.setSpeed` ставит и
    // `zza`, поэтому на земле ускорение — скорость в квадрате: корова с
    // `movement_speed` 0.2 разгоняется на 0.04 за тик); в воздухе 0.02.
    // `Phantom.travel` → `travelFlying(input, 0.2f)`: в воздухе 0.2,
    // в воде и лаве 0.02.
    // `getBlockPosBelowThatAffectsMyMovement`.
    let under = |pos: [f64; 3], dy: f64, column: Option<[i32; 2]>| {
        let [x, y, z] = [pos[0], pos[1] - dy, pos[2]].map(|v| v.floor() as i32);
        let [x, z] = column.unwrap_or([x, z]);
        w.surface.map_or(Surface::PLAIN, |f| f([x, y, z]))
    };
    let grip = if m.on_ground {
        f64::from(under(m.pos, 0.500001, m.column).friction)
    } else {
        1.0
    };
    // Лавомерка по лаве ходит (`canStandOnFluid`), вязнут в ней остальные.
    // `travelFlying`: ни земли, ни тяжести, только сопротивление среды.
    let floats = matches!(
        m.species,
        Species::Phantom | Species::Ghast | Species::HappyGhast | Species::Allay
    );
    let bogged = lava && !floats && m.species != Species::Strider;
    let gravity = if m.no_gravity || floats {
        0.0
    } else {
        m.attr("minecraft:gravity", GRAVITY)
    };
    // `getEffectiveGravity`: медленное падение только вниз.
    let slow_falling = m.slow_falling;
    let pull = move |vy: f64| {
        if slow_falling && vy <= 0.0 {
            gravity.min(0.01)
        } else {
            gravity
        }
    };
    let swims = swim_drive(m).filter(|_| water);
    let amount = if m.species == Species::Phantom {
        if water || lava { 0.02 } else { 0.2 }
    } else if m.species == Species::Ghast {
        AIR_ACCEL
    } else if m.species == Species::HappyGhast {
        m.flying_speed() * 5.0 / 3.0
    } else if m.species == Species::Allay {
        // `travelFlying(input, getSpeed())`.
        if water || lava { 0.02 } else { m.move_speed }
    } else if let Some(drive) = swims {
        drive
    } else if water || bogged {
        0.02
    } else if m.on_ground {
        friction_speed(m.move_speed, grip)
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
    let old_y = m.pos[1];
    let falling = m.vel[1] <= 0.0;
    // `Entity.move`: вязкий блок прошлого тика режет шаг и гасит скорость.
    let mut want = m.vel;
    let stuck = std::mem::take(&mut m.stuck);
    if stuck != [0.0; 3] && !m.no_physics {
        want = std::array::from_fn(|i| want[i] * stuck[i]);
        m.vel = [0.0; 3];
    }
    let [dx, dy, dz] = if m.no_physics {
        want
    } else {
        collide_move(m.pos, half, h, want, m.on_ground, STEP, w)
    };
    m.pos = [m.pos[0] + dx, m.pos[1] + dy, m.pos[2] + dz];
    m.on_ground = want[1] < 0.0 && dy != want[1];
    // Стоящий остаётся на прежней опоре: искать её заново незачем.
    if !m.on_ground {
        m.column = None;
    } else if w.surface.is_some() && (dx != 0.0 || dz != 0.0 || dy != 0.0 || m.column.is_none()) {
        m.column = support(m.pos, wd, w).map(|c| [c[0], c[2]]);
    }
    let blocked = (dx - want[0]).abs() > EPS || (dz - want[2]).abs() > EPS;
    if (dy - want[1]).abs() > EPS {
        // `restituteMovementAfterCollisions`: слизь и кровать подбрасывают.
        let g = pull(m.vel[1]);
        // Стоящего прижимает только тяжесть тика: отскакивать нечему.
        let bounce = if m.on_ground && -want[1] > g {
            f64::from(under(m.pos, 0.2, m.column).bounce)
        } else {
            0.0
        };
        m.vel[1] = if bounce > 0.0 {
            let part = dy / want[1];
            (part * g - m.vel[1]) * (1.0 + part * (AIR_DRAG - 1.0)) * bounce
        } else {
            0.0
        };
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
    // `getBlockSpeedFactor`: песок душ и мёд — под ногами или блоком ниже.
    if !m.no_physics && (m.vel[0] != 0.0 || m.vel[2] != 0.0) {
        let k = match under(m.pos, 0.0, None).speed {
            1.0 if !water => under(m.pos, 0.500001, m.column).speed,
            k => k,
        };
        if k != 1.0 {
            m.vel[0] *= f64::from(k);
            m.vel[2] *= f64::from(k);
        }
    }
    if floats {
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
    } else if swims.is_some() {
        // `travelInWater` пловцов: нейтральная плавучесть и сопротивление 0.9.
        m.vel = m.vel.map(|v| v * 0.9);
        // Рыба, головастик и дельфин без цели потихоньку тонут.
        let sinks = match m.species {
            Species::Tadpole | Species::Dolphin => true,
            Species::Guardian | Species::ElderGuardian => !m.guardian_moving,
            Species::Turtle => !m.turtle_going_home || !m.near_home(20.0),
            s => s.is_schooling_fish(),
        };
        if sinks && m.target.is_none() {
            m.vel[1] -= 0.005;
        }
    } else if water || bogged {
        // `travelInWater`/`travelInLava`. Всплывают сами только с `FloatGoal`
        // (прыжок в жидкости, `tick`).
        if water {
            // `getWaterSlowDown`.
            let k = f64::from(match m.species {
                Species::PolarBear => 0.98f32,
                Species::SkeletonHorse => 0.96,
                _ => 0.8,
            });
            m.vel = [m.vel[0] * k, m.vel[1] * f64::from(0.8f32), m.vel[2] * k];
            m.vel[1] = sink(m.vel[1], pull(m.vel[1]), falling);
        } else {
            // Мелкая лава держит по высоте слабее.
            let deep = crate::goals::deep_water(m, w)
                || (w.cell.is_some_and(|f| {
                    let y = (m.pos[1] + m.float_threshold()).floor() as i32;
                    f([m.pos[0].floor() as i32, y, m.pos[2].floor() as i32]).kind
                        == path::PathType::Lava
                }));
            let up = if deep { 0.5 } else { f64::from(0.8f32) };
            m.vel = [m.vel[0] * 0.5, m.vel[1] * up, m.vel[2] * 0.5];
            let g = pull(m.vel[1]);
            if !deep {
                m.vel[1] = sink(m.vel[1], g, falling);
            }
            m.vel[1] -= g / 4.0;
        }
        // `jumpOutOfFluid`: у берега выпрыгивает тот, кто всплывает сам.
        let lifts = m.jump || m.swims || m.steered();
        let ahead = [
            m.pos[0] + m.vel[0],
            old_y + m.vel[1] + f64::from(0.6f32),
            m.pos[2] + m.vel[2],
        ];
        if lifts && blocked && is_free(ahead, half, h, w) {
            m.vel[1] = f64::from(0.3f32);
        }
    } else {
        // `setDiscardFriction`: в дальнем прыжке воздух не тормозит.
        let leaps = m.pose == POSE_LONG_JUMPING
            && matches!(m.species, Species::Frog | Species::Goat | Species::Breeze);
        let f = if leaps {
            1.0
        } else {
            f64::from(grip as f32 * 0.91f32)
        };
        // Без гравитации сопротивление остаётся; `omnidirectionalAirMover`
        // тормозит и по высоте.
        let drag = match m.species {
            _ if leaps => 1.0,
            Species::Parrot | Species::Bee => f64::from(0.91f32),
            _ => AIR_DRAG,
        };
        let vy = m.vel[1];
        m.vel[1] = drag
            * match m.levitation {
                Some(level) => vy + (0.05 * (f64::from(level) + 1.0) - vy) * 0.2,
                None => vy - pull(vy),
            };
        // Курица и попугай планируют (`aiStep`, `calculateFlapping`).
        if matches!(m.species, Species::Chicken | Species::Parrot) && !m.on_ground && m.vel[1] < 0.0
        {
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

/// Тяга `travelInWater` у вида со своим плаванием: рыба и ныряющий утопленник
/// гребут на 0.01, остальные — на скорость от `SmoothSwimmingMoveControl`.
fn swim_drive(m: &Mob) -> Option<f64> {
    if m.swims || m.species.is_schooling_fish() || m.species == Species::Tadpole {
        return Some(f64::from(0.01f32));
    }
    if matches!(
        m.species,
        Species::Guardian | Species::ElderGuardian | Species::Turtle
    ) {
        return Some(f64::from(0.1f32));
    }
    (m.species.is_nautilus()
        || matches!(
            m.species,
            Species::Frog | Species::Axolotl | Species::Dolphin
        ))
    .then_some(m.move_speed)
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
/// Узор 0..=11 — порядок `Pattern`; его номер — форма тела в младшем байте
/// (первые шесть малые, дальше крупные) и номер узора формы во втором.
pub fn tropical_variant(pattern: u8, base_color: u8, pattern_color: u8) -> i32 {
    let pattern = i32::from(pattern / 6) | (i32::from(pattern % 6) << 8);
    pattern | (i32::from(base_color) << 16) | (i32::from(pattern_color) << 24)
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
        Species::Bat | Species::Phantom | Species::Ghast | Species::Wither | Species::Parrot => {
            Navigation::flying()
        }
        Species::Allay | Species::Bee | Species::HappyGhast => Navigation::flying().needing(48.0),
        Species::Llama | Species::TraderLlama => Navigation::new(false).needing(40.0),
        Species::Fox => Navigation::new(false).needing(32.0),
        Species::CopperGolem => Navigation::new(false).needing(48.0),
        Species::Drowned => Navigation::amphibious(),
        Species::Axolotl | Species::Frog | Species::Turtle => Navigation::amphibious(),
        _ => Navigation::new(matches!(species, Species::Spider | Species::CaveSpider)),
    }
}

/// Моб для поиска пути.
pub fn walker(m: &Mob, w: &World, difficulty: u8, in_water: bool) -> path::Walker {
    // Всадник прокладывает путь ногами скакуна.
    if let Some(steed) = &m.steed {
        return steed.walker;
    }
    own_walker(m, w.min_y, difficulty, in_water)
}

pub(crate) fn own_walker(m: &Mob, min_y: i32, difficulty: u8, in_water: bool) -> path::Walker {
    let (width, height) = m.size();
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
        frog: m.species == Species::Frog,
        malus: malus(m.species),
        min_y,
    }
}

/// `setPathfindingMalus` из конструкторов видов. У `Animal` общий запас: огонь
/// непроходим, клетка рядом с ним стоит 16.
fn malus(species: Species) -> &'static [(path::PathType, f32)] {
    use path::PathType::*;
    match species {
        Species::Cod
        | Species::Salmon
        | Species::TropicalFish
        | Species::Pufferfish
        | Species::Tadpole
        | Species::Squid
        | Species::GlowSquid
        | Species::Dolphin
        | Species::Guardian
        | Species::ElderGuardian => path::WATER_MALUS,
        Species::Nautilus | Species::ZombieNautilus | Species::Chicken => {
            &[(FireInNeighbor, 16.0), (Fire, -1.0), (Water, 0.0)]
        }
        Species::Drowned => path::AMPHIBIOUS_MALUS,
        Species::Axolotl | Species::Frog => &[
            (Water, 0.0),
            (Walkable, 6.0),
            (WaterBorder, 4.0),
            (FireInNeighbor, 16.0),
            (Fire, -1.0),
        ],
        Species::Turtle => &[
            (Water, 0.0),
            (Walkable, 6.0),
            (WaterBorder, 4.0),
            (FireInNeighbor, 16.0),
            (Fire, -1.0),
            (DoorIronClosed, -1.0),
            (DoorWoodClosed, -1.0),
            (DoorOpen, -1.0),
        ],
        Species::Bee => &[
            (FireInNeighbor, 16.0),
            (Fire, -1.0),
            (Water, -1.0),
            (WaterBorder, 16.0),
            (Cocoa, -1.0),
            (Fence, -1.0),
        ],
        Species::Fox => &[
            (FireInNeighbor, 16.0),
            (Fire, -1.0),
            (DamagingInNeighbor, 0.0),
            (Damaging, 0.0),
        ],
        Species::Goat | Species::Wolf => &[
            (FireInNeighbor, 16.0),
            (Fire, -1.0),
            (PowderSnow, -1.0),
            (OnTopOfPowderSnow, -1.0),
        ],
        Species::Parrot => &[(FireInNeighbor, -1.0), (Fire, -1.0), (Cocoa, -1.0)],
        Species::Sniffer => &[
            (FireInNeighbor, 16.0),
            (Fire, -1.0),
            (Water, -1.0),
            (OnTopOfPowderSnow, -1.0),
            (DamageCautious, -1.0),
        ],
        Species::CopperGolem => &[
            (FireInNeighbor, 16.0),
            (DamagingInNeighbor, 16.0),
            (Fire, -1.0),
        ],
        Species::Blaze => &[
            (Water, -1.0),
            (Lava, 8.0),
            (FireInNeighbor, 0.0),
            (Fire, 0.0),
        ],
        Species::Breeze => &[(Fire, -1.0)],
        Species::Creaking => &[
            (Damaging, 8.0),
            (PowderSnow, 8.0),
            (Lava, 8.0),
            (Fire, 0.0),
            (FireInNeighbor, 0.0),
        ],
        Species::Warden => &[
            (UnpassableRail, 0.0),
            (Damaging, 8.0),
            (PowderSnow, 8.0),
            (Lava, 8.0),
            (Fire, 0.0),
            (FireInNeighbor, 0.0),
        ],
        Species::Enderman => &[(Water, -1.0)],
        Species::Ravager => &[(Leaves, 0.0)],
        Species::WitherSkeleton | Species::ZombifiedPiglin => &[(Lava, 8.0)],
        Species::Strider => path::STRIDER_MALUS,
        Species::Frostbite => path::FROSTBITE_MALUS,
        Species::Piglin | Species::PiglinBrute => path::ANIMAL_MALUS,
        Species::IronGolem | Species::SnowGolem | Species::Bat | Species::Allay => &[],
        s if s.is_animal() => path::ANIMAL_MALUS,
        _ => &[],
    }
}
