//! `SpearUseGoal`: зомби с копьём подходит, опускает копьё, разгоняется
//! сквозь цель и отходит.

use super::*;

/// Состояние `SpearUseGoal.SpearUseState`. Счётчики — в тиках цели: она
/// просыпается через тик, поэтому сроки вдвое короче (`reducedTickDelay`).
#[derive(Clone, Debug, PartialEq)]
pub struct Spear {
    speed: f64,
    /// Ближе этого копьё опускается (`approachDistance`), в квадрате.
    approach: f64,
    /// Проскочил цель: пора разворачиваться, в квадрате.
    past: f64,
    engage: i32,
    fleeing: i32,
    away: Option<[f64; 3]>,
    done: bool,
}

/// `Mob.chargeSpeedModifier` скакуна.
fn charge_speed(m: &Mob) -> f64 {
    match m.steed.as_ref().map(|s| s.species) {
        Some(Species::CamelHusk) => 4.0,
        Some(Species::ZombieHorse) => f64::from(1.4f32),
        _ => 1.0,
    }
}

/// `LandRandomPos.getPosAway(mob, min, max, 7, from)`.
fn land_away(m: &Mob, c: &mut Ctx, min: f64, max: f64, from: [f64; 3]) -> Option<[f64; 3]> {
    let dir = [m.pos[0] - from[0], m.pos[2] - from[2]];
    generate(m, c, |m, c| {
        let turn = f64::from(2.0 * c.next_float() - 1.0) * std::f64::consts::FRAC_PI_2;
        let theta = path::atan2(dir[1], dir[0]) - std::f64::consts::FRAC_PI_2 + turn;
        let t = c.next_double().sqrt();
        let dist = (min + t * (max - min)) * std::f64::consts::SQRT_2;
        let (dx, dz) = (-dist * theta.sin(), dist * theta.cos());
        if dx.abs() > max || dz.abs() > max {
            return None;
        }
        let y = c.next_int(15) - 7;
        land_cell(m, c, max, [dx.floor() as i32, y, dz.floor() as i32])
    })
}

#[chunkwake_units::own_unit]
impl Spear {
    /// `new SpearUseGoal<>(this, 1.0, 1.0, 10.0F, 2.0F)`.
    pub fn new() -> Self {
        Self {
            speed: 1.0,
            approach: 100.0,
            past: 4.0,
            engage: -1,
            fleeing: -1,
            away: None,
            done: false,
        }
    }

    fn able(m: &Mob, c: &Ctx) -> Option<Prey> {
        crate::kinetic_use(m)?;
        m.target.and_then(|t| c.prey(t).or_else(|| c.player(t)))
    }

    pub(super) fn can_use(&self, m: &Mob, c: &Ctx) -> bool {
        m.using_item.is_none() && Self::able(m, c).is_some()
    }

    pub(super) fn can_continue(&self, m: &Mob, c: &Ctx) -> bool {
        !self.done && Self::able(m, c).is_some()
    }

    pub(super) fn start(&mut self, m: &mut Mob) {
        *self = Self::new();
        m.aggressive = true;
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        m.nav.stop();
        m.aggressive = false;
        m.using_item = None;
        m.stabbed.clear();
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        let Some(p) = Self::able(m, c) else {
            return;
        };
        let d2 = dist2(m.pos, p.pos);
        let speed = charge_speed(m) * self.speed;
        let mounted = if m.steed.is_some() { 2.0 } else { 0.0 };
        look_at(m, &p, 30.0, 30.0);
        m.look_ctl.set(p.eye(), 30.0, 30.0);
        if self.engage < 0 {
            if d2 > self.approach {
                move_to(m, c, p.pos, 0, speed);
                return;
            }
            self.engage = (crate::kinetic_use(m).unwrap_or(0) + 1) / 2;
            m.using_item = Some(0);
            m.stabbed.clear();
        }
        let near = d2.sqrt();
        if self.engage > 0 {
            self.engage -= 1;
            if self.engage == 0 {
                m.using_item = None;
                let (min, max) = (9.0 + mounted - near, 11.0 + mounted - near);
                self.away = land_away(m, c, min.max(0.0), max.max(1.0), p.pos);
                self.fleeing = 1;
            }
        }
        if self.fleeing > 0 {
            self.fleeing += 1;
            // `MAX_FLEEING_TIME = reducedTickDelay(100)`.
            if self.fleeing > 50 {
                self.done = true;
                return;
            }
        }
        if let Some(to) = self.away {
            move_to(m, c, to, 0, speed);
            if m.nav.is_done() {
                if self.fleeing > 0 {
                    self.done = true;
                    return;
                }
                self.away = None;
            }
        } else {
            move_to(m, c, p.pos, 0, speed);
            if d2 < self.past || m.nav.is_done() {
                self.away = land_away(m, c, 6.0 + mounted - near, 7.0 + mounted - near, p.pos);
            }
        }
    }
}

impl Default for Spear {
    fn default() -> Self {
        Self::new()
    }
}
