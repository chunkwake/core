//! `SpearUseGoal`: зомби с копьём подходит, опускает копьё, разгоняется
//! сквозь цель и отходит. Пиглин делает то же «мозгом» ([`Lance`]).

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

/// Состояние `SpearAttack.SpearStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Status {
    #[default]
    Absent,
    Approach,
    Charging,
    Retreat,
}

/// Копьё в руках «мозга» пиглина: `SpearApproach(1.0, 10.0F)`,
/// `SpearAttack(1.0, 1.0, 2.0F)` и `SpearRetreat(1.0)`. Просыпается каждый
/// тик, и память о состоянии переживает потерю цели.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lance {
    status: Status,
    /// Идёт ли поведение, соответствующее состоянию.
    running: bool,
    engage: i32,
    fleeing: i32,
    away: Option<[f64; 3]>,
    /// `WALK_TARGET`: стоит идти к цели.
    walk: bool,
    /// До какого тика идёт `MoveToTargetSink`: он останавливает навигацию,
    /// и оттого пиглин отходит редко.
    sink: Option<u32>,
}

#[chunkwake_units::own_unit]
impl Lance {
    pub(super) fn able(&self, m: &Mob, c: &Ctx) -> Option<Prey> {
        Spear::able(m, c)
    }

    /// `Behavior.stop` того, что шло.
    fn finish(&mut self, m: &mut Mob) {
        m.nav.stop();
        self.running = false;
        self.away = None;
        self.status = match self.status {
            Status::Approach => Status::Charging,
            Status::Charging => {
                m.using_item = None;
                m.stabbed.clear();
                Status::Retreat
            }
            _ => Status::Absent,
        };
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        if self.running {
            self.finish(m);
        }
        self.walk = false;
        self.sink = None;
        m.nav.stop();
        m.aggressive = false;
    }

    fn reached(m: &Mob, p: &Prey) -> bool {
        m.pos.map(f64::floor) == p.pos.map(f64::floor)
    }

    /// `startEachNonRunningBehavior`.
    fn wake(&mut self, m: &mut Mob, c: &mut Ctx, p: &Prey, mounted: f64) {
        if self.sink.is_none() && self.walk {
            if !Self::reached(m, p) && move_to(m, c, p.pos, 0, 1.0) {
                self.sink = Some(m.tick_count + 150 + c.next_int(101) as u32);
            } else {
                self.walk = false;
            }
        }
        self.walk = !(crate::in_reach(m, p) && c.sees(m, p));
        if self.running || m.using_item.is_some() {
            return;
        }
        match self.status {
            Status::Absent => {
                self.status = Status::Approach;
                self.running = true;
            }
            Status::Charging => {
                self.engage = crate::kinetic_use(m).unwrap_or(0);
                self.away = None;
                self.running = true;
                m.using_item = Some(0);
                m.stabbed.clear();
            }
            Status::Retreat => {
                let near = dist2(m.pos, p.pos).sqrt();
                let (min, max) = (9.0 + mounted - near, 11.0 + mounted - near);
                self.away = land_away(m, c, min.max(0.0), max.max(1.0), p.pos);
                self.fleeing = 0;
                self.running = self.away.is_some();
            }
            // Прервано на полпути: `finish` состояние уже сменил.
            Status::Approach => self.running = true,
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        let Some(p) = self.able(m, c) else {
            return;
        };
        let speed = charge_speed(m);
        let mounted = if m.passenger { 2.0 } else { 0.0 };
        self.wake(m, c, &p, mounted);
        m.look_ctl.look(p.eye());
        // `tickEachRunningBehavior`: ходьба раньше копья.
        if let Some(end) = self.sink
            && (m.tick_count > end || m.nav.is_done() || !self.walk || Self::reached(m, &p))
        {
            m.nav.stop();
            self.sink = None;
            self.walk = false;
        }
        if !self.running {
            return;
        }
        let d2 = dist2(m.pos, p.pos);
        match self.status {
            Status::Approach if d2 > 100.0 => {
                move_to(m, c, p.pos, 0, speed);
            }
            Status::Charging if self.engage > 0 => {
                self.engage -= 1;
                if let Some(to) = self.away {
                    move_to(m, c, to, 0, speed);
                    if m.nav.is_done() {
                        self.away = None;
                    }
                    return;
                }
                move_to(m, c, p.pos, 0, speed);
                if d2 < 4.0 || m.nav.is_done() {
                    let near = d2.sqrt();
                    self.away = land_away(m, c, 6.0 + mounted - near, 7.0 + mounted - near, p.pos);
                }
            }
            Status::Retreat if self.fleeing < 100 && !m.nav.is_done() => {
                self.fleeing += 1;
                if let Some(to) = self.away {
                    move_to(m, c, to, 0, speed);
                }
            }
            _ => self.finish(m),
        }
    }
}
