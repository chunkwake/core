//! Цели утопленника: днём в воду, ночью к поверхности и на берег.

use super::*;

/// Клетка под ногами или на ладонь выше — вода (`Entity.isInWater` добычи).
pub(super) fn prey_in_water(c: &Ctx, p: [f64; 3]) -> bool {
    (c.w.water)([p[0], p[1] + 0.1, p[2]].map(|v| v.floor() as i32))
}

/// `Drowned.okTarget`: днём — только тот, кто в воде.
pub(super) fn drowned_ok(m: &Mob, c: &Ctx, p: &Prey) -> bool {
    m.species != Species::Drowned || !c.s.bright_outside || prey_in_water(c, p.pos)
}

/// `Drowned.wantsToSwim`: ищет берег или гонится за целью в воде.
pub(crate) fn wants_to_swim(m: &Mob, s: &Senses, w: &World) -> bool {
    m.seeks_land
        || m.target
            .and_then(|t| s.prey.iter().find(|p| p.uuid == t))
            .is_some_and(|p| {
                (w.water)([p.pos[0], p.pos[1] + 0.1, p.pos[2]].map(|v| v.floor() as i32))
            })
}

/// `DrownedGoToWaterGoal.getWaterPos`.
pub(super) fn water_spot(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    if !c.s.bright_outside || crate::in_water(m, c.w) {
        return None;
    }
    let at = m.pos.map(|v| v.floor() as i32);
    for _ in 0..10 {
        let p = [
            at[0] + c.next_int(20) - 10,
            at[1] + 2 - c.next_int(8),
            at[2] + c.next_int(20) - 10,
        ];
        if (c.w.water)(p) && (c.w.shape)(p).is_empty() {
            return Some(bottom_center(p));
        }
    }
    None
}

fn bottom_center(p: [i32; 3]) -> [f64; 3] {
    [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]),
        f64::from(p[2]) + 0.5,
    ]
}

/// `DrownedGoToBeachGoal.isValidTarget`: опора, над которой два блока воздуха.
pub(super) fn beach_ok(c: &Ctx, p: [i32; 3]) -> bool {
    let air = |dy| c.info([p[0], p[1] + dy, p[2]]).air;
    crate::full_block((c.w.shape)(p)) && air(1) && air(2)
}

/// `MoveToBlockGoal.findNearestBlock` (8 блоков вбок, 2 по высоте).
pub(super) fn beach(m: &Mob, c: &Ctx) -> Option<[i32; 3]> {
    let swing = |v: i32| if v > 0 { -v } else { 1 - v };
    let at = m.pos.map(|v| v.floor() as i32);
    let mut y = 0;
    while y <= 2 {
        for r in 0..8 {
            let mut x = 0;
            while x <= r {
                let mut z = if x < r && x > -r { r } else { 0 };
                while z <= r {
                    let p = [at[0] + x, at[1] + y - 1, at[2] + z];
                    if beach_ok(c, p) {
                        return Some(p);
                    }
                    z = swing(z);
                }
                x = swing(x);
            }
        }
        y = swing(y);
    }
    None
}

/// Ночью и в воде: пора к берегу или к поверхности.
pub(super) fn night_swim(m: &Mob, c: &Ctx) -> bool {
    !c.s.bright_outside && crate::in_water(m, c.w)
}

pub(super) fn sea_level(m: &Mob, c: &Ctx) -> f64 {
    f64::from(c.info(m.pos.map(|v| v.floor() as i32)).sea_level)
}

/// `DrownedGoToBeachGoal`: точка над выбранным блоком.
pub(super) fn beach_walk(m: &mut Mob, c: &mut Ctx, block: [i32; 3]) {
    let [x, y, z] = bottom_center(block);
    move_to(m, c, [x, y + 1.0, z], 1, 1.0);
}

/// `DrownedSwimUpGoal.tick`: `true` — вверх пути нет.
pub(super) fn swim_up(m: &mut Mob, c: &mut Ctx) -> bool {
    let top = sea_level(m, c) - 1.0;
    // `Drowned.closeToNextPos`: до конца пути меньше двух блоков.
    let near = m
        .nav
        .path
        .as_ref()
        .is_some_and(|p| dist2(p.target.map(f64::from), m.pos) < 4.0);
    if m.pos[1] >= top || !(m.nav.is_done() || near) {
        return false;
    }
    let up = [m.pos[0], top, m.pos[2]];
    let Some(to) = pos_towards(m, c, 4, 8, up, std::f64::consts::FRAC_PI_2) else {
        return true;
    };
    move_to(m, c, to, 1, 1.0);
    false
}

/// `DrownedTridentAttackGoal`: раз в 40 тиков с 10 блоков.
pub(super) fn trident_tick(attack_time: &mut i32, see_time: &mut i32, m: &mut Mob, c: &mut Ctx) {
    let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
        return;
    };
    let see = c.sees(m, &p);
    *see_time = if see { *see_time + 1 } else { 0 };
    if dist2(m.pos, p.pos) > 100.0 || *see_time < 5 {
        move_to(m, c, p.pos, 1, 1.0);
    } else {
        m.nav.stop();
    }
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    *attack_time -= 1;
    if *attack_time < 0 {
        *attack_time = 40;
    } else if *attack_time == 0 && see {
        m.out.push(Out::ThrowTrident { target: p.uuid });
        *attack_time = 40;
    }
}
