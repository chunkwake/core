//! `LookControl`: поворот головы.

use super::*;

/// `Goal.reducedTickDelay`: `Mth.positiveCeilDiv(t, 2)`.
pub fn reduced(t: i32) -> i32 {
    (t + 1).div_euclid(2)
}

/// `LookControl`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LookControl {
    pub wanted: [f64; 3],
    pub y_max: f32,
    pub x_max: f32,
    pub cooldown: u8,
}

#[chunkwake_units::own_unit]
impl LookControl {
    /// `setLookAt(x, y, z, yMax, xMax)`.
    pub fn set(&mut self, at: [f64; 3], y_max: f32, x_max: f32) {
        self.wanted = at;
        self.y_max = y_max;
        self.x_max = x_max;
        self.cooldown = 2;
    }

    /// `setLookAt(x, y, z)`: скорости моба по умолчанию.
    pub fn look(&mut self, at: [f64; 3]) {
        self.set(at, HEAD_ROT_SPEED, MAX_HEAD_X);
    }
}

pub(super) fn degrees_difference(from: f32, to: f32) -> f32 {
    crate::wrap(to - from)
}

/// `Mth.rotateIfNecessary`.
pub(crate) fn rotate_if_necessary(current: f32, target: f32, max: f32) -> f32 {
    let d = degrees_difference(current, target).clamp(-max, max);
    target - d
}

/// `LookControl.rotateTowards`.
pub(crate) fn rotate_towards(from: f32, to: f32, max: f32) -> f32 {
    from + degrees_difference(from, to).clamp(-max, max)
}

/// `LookControl.tick`. Тело (`yBodyRot`) у нас — это `yaw`.
pub fn look_tick(m: &mut Mob) {
    // `BeeLookControl`: злая не вертит головой, а у цветка держит наклон.
    if m.species == Species::Bee && m.anger_time > 0 {
        return;
    }
    // `FoxLookControl`: спящая не вертит головой, а в засаде и в прыжке
    // наклон тела не сбрасывается.
    let mut poised = false;
    if m.species == Species::Fox {
        if m.fox_flag(crate::FOX_SLEEPING) {
            return;
        }
        poised = m.fox_flag(
            crate::FOX_POUNCING
                | crate::FOX_CROUCHING
                | crate::FOX_INTERESTED
                | crate::FOX_FACEPLANTED,
        );
    }
    // `SmoothSwimmingLookControl`: на сколько голова отходит от тела.
    let swim_turn = match m.species {
        Species::Dolphin | Species::Tadpole | Species::Nautilus | Species::ZombieNautilus => {
            Some(10.0)
        }
        Species::Axolotl => Some(20.0),
        _ => None,
    };
    // `resetXRotOnTick`; `FrogLookControl` не трогает наклон, пока есть добыча.
    poised |= m.bee.pollinating;
    if !poised && swim_turn.is_none() && !(m.species == Species::Frog && m.frog_tongue_target >= 0)
    {
        m.pitch = 0.0;
    }
    let mut lc = m.look_ctl;
    // `Frog.getHeadRotSpeed`.
    if m.species == Species::Frog && lc.y_max == HEAD_ROT_SPEED {
        lc.y_max = 35.0;
    }
    let (lead, tilt) = if swim_turn.is_some() {
        (20.0, 10.0)
    } else {
        (0.0, 0.0)
    };
    if lc.cooldown > 0 {
        m.look_ctl.cooldown -= 1;
        let eye = m.eye();
        let d = [
            lc.wanted[0] - m.pos[0],
            lc.wanted[1] - eye[1],
            lc.wanted[2] - m.pos[2],
        ];
        const EPS: f64 = 9.999999747378752E-6;
        if d[2].abs() > EPS || d[0].abs() > EPS {
            let y = (path::atan2(d[2], d[0]) * 57.2957763671875) as f32 - 90.0;
            m.head_yaw = rotate_towards(m.head_yaw, y + lead, lc.y_max);
        }
        let h = (d[0] * d[0] + d[2] * d[2]).sqrt();
        if d[1].abs() > EPS || h.abs() > EPS {
            let x = -(path::atan2(d[1], h) * 57.2957763671875) as f32;
            m.pitch = rotate_towards(m.pitch, x + tilt, lc.x_max);
        }
    } else if swim_turn.is_some() {
        if m.nav.is_done() {
            m.pitch = rotate_towards(m.pitch, 0.0, 5.0);
        }
        m.head_yaw = rotate_towards(m.head_yaw, m.yaw, lc.y_max);
    } else {
        m.head_yaw = rotate_towards(m.head_yaw, m.yaw, 10.0);
    }
    if let Some(max) = swim_turn {
        let off = degrees_difference(m.yaw, m.head_yaw);
        if off.abs() > max {
            m.yaw += 4.0f32.copysign(off);
        }
        return;
    }
    // `clampHeadRotationToBody`.
    if !m.nav.is_done() {
        let max = if m.species == Species::Frog {
            5.0
        } else {
            MAX_HEAD_Y
        };
        m.head_yaw = rotate_if_necessary(m.head_yaw, m.yaw, max);
    }
}

/// `getLightLevelDependentMagicValue` моба: яркость у глаз.
pub(super) fn mob_brightness(m: &Mob, c: &Ctx) -> f32 {
    let e = m.eye();
    c.info([
        e[0].floor() as i32,
        e[1].floor() as i32,
        e[2].floor() as i32,
    ])
    .brightness
}
