//! Общее движение сущностей без своего разума (`Entity.move`): предметы,
//! сферы опыта, подожжённый динамит, стойки для брони.

use super::*;

/// `Mth.EPSILON`: меньшая разница шага — не столкновение.
const EPSILON: f64 = 1.0e-5;
/// `Entity.move`: столкнувшаяся сущность не сдвигается на меньший шаг.
const MIN_STEP_SQR: f64 = 1.0e-7;

/// Чем закончился шаг.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    /// Уткнулась в стену или потолок на заметной скорости.
    pub(super) bumped: bool,
    /// `verticalCollisionBelow`, он же `onGround`.
    pub(super) landed: bool,
    /// Блок, который задаёт трение (`getBlockPosBelowThatAffectsMyMovement`).
    pub(super) ground: u32,
}

/// Габариты и постоянные движения сущности.
#[derive(Clone, Copy, Debug)]
pub(super) struct Body {
    pub(super) size: (f64, f64),
    /// `getDefaultGravity`.
    pub(super) gravity: f64,
}

/// Осталась ли сущность на месте: шаг ничтожен и съеден столкновением.
pub(super) fn too_short(wanted: [f64; 3], got: [f64; 3]) -> bool {
    let sqr = |v: [f64; 3]| v.iter().map(|c| c * c).sum::<f64>();
    sqr(got) <= MIN_STEP_SQR && sqr(wanted) - sqr(got) >= MIN_STEP_SQR
}

#[own_unit]
impl PlayPlan {
    /// `Entity.move` на `vel`: столкновения, отскок от слизи и кровати,
    /// замедление песком душ и мёдом. Гравитация и трение — на вызывающем.
    pub(super) fn move_body(
        &self,
        w: &WorldView<'_>,
        body: Body,
        pos: &mut [f64; 3],
        vel: &mut [f64; 3],
    ) -> Step {
        let mv = *vel;
        let got = self.sweep_box(*pos, body.size.0, body.size.1, mv, w);
        if !too_short(mv, got) {
            for i in 0..3 {
                pos[i] += got[i];
            }
        }
        let mut bumped = false;
        for i in [0, 2] {
            if (got[i] - mv[i]).abs() >= EPSILON {
                bumped |= mv[i].abs() > 1.0e-3;
                vel[i] = 0.0;
            }
        }
        let cell = |dy: f64| [pos[0], pos[1] - dy, pos[2]].map(|c| c.floor() as i32);
        let ground = w.block(cell(0.500001)).unwrap_or(AIR);
        let stopped = got[1] != mv[1];
        let landed = stopped && mv[1] < 0.0;
        if stopped {
            bumped |= mv[1] > 0.0;
            // `restituteMovementAfterCollisions`.
            let name = self.state_name(w.block(cell(0.2)).unwrap_or(AIR));
            let bounce = if !landed || -mv[1] <= body.gravity {
                0.0
            } else if name == "minecraft:slime_block" {
                0.8
            } else if name.ends_with("_bed") {
                0.6
            } else {
                0.0
            };
            let part = got[1] / mv[1];
            let drag = 1.0 + part * (items::DRAG - 1.0);
            vel[1] = if bounce > 0.0 {
                (part * body.gravity - mv[1]) * drag * bounce
            } else {
                0.0
            };
        }
        // `SlimeBlock.stepOn`: без заметного отскока слизь тормозит.
        if landed
            && vel[1].abs() < 0.1
            && self.state_name(w.block(cell(0.2)).unwrap_or(AIR)) == "minecraft:slime_block"
        {
            let k = 0.4 + vel[1].abs() * 0.2;
            vel[0] *= k;
            vel[2] *= k;
        }
        // `getBlockSpeedFactor`.
        if let Some(ph) = self.survival.physics.as_deref() {
            let speed = |s: u32| ph.speed.get(s as usize).copied().unwrap_or(1.0);
            let mut k = speed(w.block(cell(0.0)).unwrap_or(AIR));
            if k == 1.0 {
                k = speed(ground);
            }
            vel[0] *= f64::from(k);
            vel[2] *= f64::from(k);
        }
        Step {
            bumped,
            landed,
            ground,
        }
    }

    /// `Block.getFriction` блока под ногами.
    pub(super) fn ground_friction(&self, ground: u32) -> f32 {
        match self.survival.physics.as_deref() {
            Some(ph) => ph.friction.get(ground as usize).copied().unwrap_or(0.6),
            None => boats::block_friction(self.state_name(ground)),
        }
    }

    /// Глаза сущности в воде (`isEyeInFluid`).
    pub(super) fn eye_in_water(&self, w: &WorldView<'_>, eye: [f64; 3]) -> bool {
        let p = eye.map(|c| c.floor() as i32);
        let of = |p: [i32; 3]| {
            w.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .filter(|f| f.kind == crate::fluids::Kind::Water)
        };
        of(p).is_some_and(|f| {
            let full = of([p[0], p[1] + 1, p[2]]).is_some();
            let top = if full { 1.0 } else { f32::from(f.amount) / 9.0 };
            f64::from(p[1]) + f64::from(top) > eye[1]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_steps_are_dropped_only_after_a_collision() {
        // Лежащая вагонетка: вниз не пускает земля, вбок — 0.0003.
        assert!(too_short([3.0e-4, -0.04, 0.0], [3.0e-4, 0.0, 0.0]));
        assert!(!too_short([3.0e-4, 0.0, 0.0], [3.0e-4, 0.0, 0.0]));
        assert!(!too_short([4.0e-4, -0.04, 0.0], [4.0e-4, 0.0, 0.0]));
    }
}
