//! Жидкость вокруг сущности: глубина и течение (`EntityFluidInteraction`,
//! `FlowingFluid.getFlow`).

use super::*;
use crate::fluids::{Fluid, Kind};

/// Коробка для жидкости чуть меньше сущности (`getFluidInteractionBox`).
const DEFLATE: f64 = 0.001;
/// Сила течения воды и лавы; в Незере лава тянет сильнее.
const WATER_PUSH: f64 = 0.014;
const LAVA_PUSH: f64 = 0.0023333333333333335;
const FAST_LAVA_PUSH: f64 = 0.007;

/// Глубина погружения (`getFluidHeight`) в воду и в лаву.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Depth {
    pub(super) water: f64,
    pub(super) lava: f64,
}

#[own_unit]
impl PlayPlan {
    fn fluid_at(&self, w: &WorldView<'_>, p: [i32; 3]) -> Option<Fluid> {
        crate::fluids::state_fluid(&self.survival.placement, w.block(p)?)
    }

    /// Верх жидкости в клетке (`FluidState.getHeight`): под такой же — полный блок.
    pub(super) fn fluid_top(&self, w: &WorldView<'_>, p: [i32; 3], f: Fluid) -> f64 {
        let same_above = self
            .fluid_at(w, [p[0], p[1] + 1, p[2]])
            .is_some_and(|a| a.kind == f.kind);
        let own = if same_above {
            1.0
        } else {
            f32::from(f.amount) / 9.0
        };
        f64::from(p[1]) + f64::from(own)
    }

    /// Задела ли воду коробка ширины `width`, спустившись с высоты `top` в `to`
    /// (`collidedWithFluid` → `visitedFluidDuringMovement`).
    pub(super) fn water_between(
        &self,
        w: &WorldView<'_>,
        top: f64,
        to: [f64; 3],
        width: f64,
    ) -> bool {
        let half = width / 2.0 - 1.0e-5;
        let span = |v: f64| (v - half).floor() as i32..=(v + half).floor() as i32;
        (to[1].floor() as i32..=top.floor() as i32).any(|y| {
            span(to[0]).any(|x| {
                span(to[2]).any(|z| {
                    self.fluid_at(w, [x, y, z]).is_some_and(|f| {
                        f.kind == Kind::Water && self.fluid_top(w, [x, y, z], f) > to[1]
                    })
                })
            })
        })
    }

    /// `Entity.updateFluidInteraction`: глубина в жидкостях под коробкой
    /// `width`×`height` и толчок их течением в `vel`.
    pub(super) fn fluid_push(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
        (width, height): (f64, f64),
        vel: &mut [f64; 3],
    ) -> Depth {
        let r = width / 2.0 - DEFLATE;
        let lo = [pos[0] - r, pos[1] + DEFLATE, pos[2] - r];
        let hi = [pos[0] + r, pos[1] + height - DEFLATE, pos[2] + r];
        let from = lo.map(|v| v.floor() as i32);
        let to = hi.map(|v| v.ceil() as i32 - 1);
        let mut depth = Depth::default();
        // Сумма течений: воды и лавы.
        let mut flows = [[0.0f64; 2]; 2];
        for x in from[0]..=to[0] {
            for y in from[1]..=to[1] {
                for z in from[2]..=to[2] {
                    let Some(f) = self.fluid_at(w, [x, y, z]) else {
                        continue;
                    };
                    let top = self.fluid_top(w, [x, y, z], f);
                    if top < lo[1] {
                        continue;
                    }
                    let (deep, sum) = match f.kind {
                        Kind::Water => (&mut depth.water, &mut flows[0]),
                        Kind::Lava => (&mut depth.lava, &mut flows[1]),
                    };
                    *deep = deep.max(top - pos[1]);
                    let k = if *deep < 0.4 { *deep } else { 1.0 };
                    let flow = self.fluid_flow(w, [x, y, z], f);
                    sum[0] += flow[0] * k;
                    sum[1] += flow[2] * k;
                }
            }
        }
        let lava = if self.active_dim() == Dimension::Nether {
            FAST_LAVA_PUSH
        } else {
            LAVA_PUSH
        };
        for (sum, force) in flows.into_iter().zip([WATER_PUSH, lava]) {
            let len = sum[0].hypot(sum[1]);
            if len * len < 1.0e-5 {
                continue;
            }
            // Стоящую сущность сдвигает хотя бы на 0.0045.
            let still = vel[0].abs() < 0.003 && vel[2].abs() < 0.003;
            let force = if still { force.max(0.0045) } else { force };
            vel[0] += sum[0] / len * force;
            vel[2] += sum[1] / len * force;
        }
        depth
    }

    /// `FlowingFluid.getFlow`: куда течёт жидкость `own` в `p` — по разнице
    /// высот с соседями; у падающей возле стены — ещё и вниз.
    fn fluid_flow(&self, w: &WorldView<'_>, p: [i32; 3], own: Fluid) -> [f64; 3] {
        let pl = &self.survival.placement;
        let height = |f: Fluid| f32::from(f.amount) / 9.0;
        let mut flow = [0.0f64; 3];
        for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            let n = [p[0] + dx, p[1], p[2] + dz];
            let drop = match self.fluid_at(w, n) {
                Some(f) if f.kind != own.kind => continue,
                Some(f) => height(own) - height(f),
                None => {
                    let solid = w.block(n).is_some_and(|s| pl.solid(s));
                    let below = self.fluid_at(w, [n[0], n[1] - 1, n[2]]);
                    match below.filter(|f| f.kind == own.kind && !solid) {
                        Some(f) => height(own) - (height(f) - 0.888_888_9),
                        None => 0.0,
                    }
                }
            };
            flow[0] += f64::from(dx as f32 * drop);
            flow[2] += f64::from(dz as f32 * drop);
        }
        let unit = |v: [f64; 3]| {
            let len = v.iter().map(|c| c * c).sum::<f64>().sqrt();
            if len < 1.0e-5 {
                [0.0; 3]
            } else {
                v.map(|c| c / len)
            }
        };
        if own.falling {
            let wall = |q: [i32; 3], d: usize| {
                w.block(q).is_some_and(|s| {
                    crate::fluids::state_fluid(pl, s).is_none_or(|f| f.kind != own.kind)
                        && !self.state_name(s).ends_with("ice")
                        && pl.sturdy(s, d)
                })
            };
            if (2..6).any(|d| {
                let n = crate::redstone::step(p, d);
                wall(n, d) || wall([n[0], n[1] + 1, n[2]], d)
            }) {
                flow = unit(flow);
                flow[1] -= 6.0;
            }
        }
        unit(flow)
    }
}
