//! Ближний бой, лук, арбалет, выламывание дверей.

use super::*;

/// Состояние `BreakDoorGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct BreakDoor {
    /// Верхняя половина двери (ванильный `DoorInteractGoal.doorPos`).
    pub door: Option<[i32; 3]>,
    pub break_time: i32,
    pub last_progress: i32,
}

#[chunkwake_units::own_unit]
impl BreakDoor {
    pub fn new() -> Self {
        Self {
            door: None,
            break_time: 0,
            last_progress: -1,
        }
    }
}

impl Default for BreakDoor {
    fn default() -> Self {
        Self::new()
    }
}

/// Состояние `MeleeAttackGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Melee {
    pub speed: f64,
    pub zombie: bool,
    pub path: Option<path::Path>,
    pub pathed: [f64; 3],
    pub recalc: i32,
    pub next_attack: i32,
    pub last_can_use: i64,
    pub raise_arm: i32,
    /// `followingTargetEvenIfNotSeen`.
    pub follow: bool,
    /// `SpiderAttackGoal`: на свету бросает цель.
    pub spider: bool,
    /// `getAttackInterval`.
    pub interval: i32,
}

#[chunkwake_units::own_unit]
impl Melee {
    pub fn new(speed: f64, zombie: bool) -> Self {
        Self {
            speed,
            zombie,
            path: None,
            pathed: [0.0; 3],
            recalc: 0,
            next_attack: 0,
            // Первая проверка `canUse` проходит сразу.
            last_can_use: i64::MIN / 2,
            raise_arm: 0,
            follow: false,
            spider: false,
            interval: 20,
        }
    }
}

/// Состояние `RangedBowAttackGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct RangedBow {
    pub speed: f64,
    /// `attackIntervalMin`; `None` — ванильный `bow_interval(difficulty)`.
    pub fixed_interval: Option<i32>,
    pub attack_time: i32,
    pub see_time: i32,
    pub strafing_time: i32,
    pub clockwise: bool,
    pub backwards: bool,
}

#[chunkwake_units::own_unit]
impl RangedBow {
    pub fn new(speed: f64) -> Self {
        Self {
            speed,
            fixed_interval: None,
            attack_time: -1,
            see_time: 0,
            strafing_time: -1,
            clockwise: false,
            backwards: false,
        }
    }

    /// `RangedBowAttackGoal(mob, speed, attackIntervalMin, attackRadius)`.
    pub fn with_interval(speed: f64, interval: i32) -> Self {
        Self {
            fixed_interval: Some(interval),
            ..Self::new(speed)
        }
    }
}

/// Состояние `RangedCrossbowAttackGoal` (`CrossbowState`: 0 не заряжен,
/// 1 заряжается, 2 заряжен, 3 готов стрелять).
#[derive(Clone, Debug, PartialEq)]
pub struct RangedCrossbow {
    pub speed: f64,
    pub state: u8,
    pub see_time: i32,
    pub attack_delay: i32,
    pub update_path_delay: i32,
}

#[chunkwake_units::own_unit]
impl RangedCrossbow {
    pub fn new(speed: f64) -> Self {
        Self {
            speed,
            state: 0,
            see_time: 0,
            attack_delay: 0,
            update_path_delay: 0,
        }
    }
}

/// `attackRadius` 8 у разбойника, в квадрате.
pub(super) const CROSSBOW_RADIUS_SQR: f64 = 8.0 * 8.0;

/// `CrossbowItem.getChargeDuration` арбалета в руке.
fn crossbow_charge(m: &Mob) -> i32 {
    let quick = m.equipment[0].map_or(0, |s| {
        chunkwake_protocol::components::stack_level(s.extra, "minecraft:quick_charge")
    });
    chunkwake_mechanics::arrows::crossbow_charge(quick) as i32
}

/// Звуки `CrossbowItem.onUseTick` на этом тике удержания. Порог первый раз
/// проходят ровно на одном тике: `ceil(charge / 5)` и `ceil(charge / 2)`.
pub fn crossbow_pull(ticks: i32, charge: i32) -> Option<CrossbowPull> {
    match ticks {
        t if t == charge => Some(CrossbowPull::Loaded),
        t if t == (charge + 4) / 5 => Some(CrossbowPull::Start),
        t if t == (charge + 1) / 2 => Some(CrossbowPull::Middle),
        _ => None,
    }
}

/// `attackRadius` 15 у скелета, в квадрате.
pub(super) const BOW_RADIUS_SQR: f32 = 15.0 * 15.0;

/// `BowItem.getPowerForTime`.
pub fn bow_power(ticks: i32) -> f32 {
    let f = ticks as f32 / 20.0;
    ((f * f + f * 2.0) / 3.0).min(1.0)
}

/// `AbstractSkeleton.reassessWeaponGoal`: пауза между выстрелами.
pub fn bow_interval(difficulty: u8) -> i32 {
    if difficulty == 3 { 20 } else { 40 }
}

/// `Mob.lookAt(entity, yMax, xMax)`: поворот тела сразу, без `LookControl`.
pub(super) fn look_at(m: &mut Mob, p: &Prey, y_max: f32, x_max: f32) {
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let dy = p.eye()[1] - m.eye()[1];
    let d = (dx * dx + dz * dz).sqrt();
    let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
    let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
    m.pitch += degrees_difference(m.pitch, pitch).clamp(-x_max, x_max);
    m.yaw += degrees_difference(m.yaw, yaw).clamp(-y_max, y_max);
}

/// `RangedBowAttackGoal.tick`.
pub(super) fn llama_spit_tick(attack_time: &mut i32, see_time: &mut i32, m: &mut Mob, c: &mut Ctx) {
    let Some(t) = m.target else {
        return;
    };
    let Some(p) = c.prey(t).or_else(|| c.player(t)) else {
        return;
    };
    let d2 = dist2(m.pos, p.pos);
    let see = c.sees(m, &p);
    if see {
        *see_time += 1;
    } else {
        *see_time = 0;
    }
    if d2 > 400.0 || *see_time < 5 {
        move_to(m, c, p.pos, 1, 1.25);
    } else {
        m.nav.stop();
    }
    m.look_ctl.set(p.eye(), 30.0, MAX_HEAD_X);
    *attack_time -= 1;
    if *attack_time == 0 {
        if see {
            m.out.push(Out::LlamaSpit { target: t });
            *attack_time = 40;
        }
    } else if *attack_time < 0 {
        *attack_time = 40;
    }
}

/// `RangedAttackGoal.tick` визера: средняя голова раз в 40 тиков с 20 блоков.
pub(super) fn wither_skulls_tick(
    attack_time: &mut i32,
    see_time: &mut i32,
    m: &mut Mob,
    c: &mut Ctx,
) {
    let Some(p) = m.target.and_then(|t| c.prey(t)) else {
        return;
    };
    let see = c.sees(m, &p);
    *see_time = if see { *see_time + 1 } else { 0 };
    if dist2(m.pos, p.pos) > 400.0 || *see_time < 5 {
        move_to(m, c, p.pos, 1, 1.0);
    } else {
        m.nav.stop();
    }
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    *attack_time -= 1;
    if *attack_time < 0 {
        *attack_time = 40;
    } else if *attack_time == 0 && see {
        m.out.push(Out::ShootSkull {
            head: 0,
            target: p.uuid,
        });
        *attack_time = 40;
    }
}

/// `Frostbite.getMaxRangedAttackDistance`.
const ICE_BALL_RANGE: f64 = 16.0;

/// `RangedZombie.shouldDoRangedAttack`: снаряд в руке и цель не вплотную.
/// Порог дальности меньше, пока моб уже бросает (`ranged`); ближе порога —
/// только если до цели не дойти.
pub(super) fn zombie_throws(m: &mut Mob, c: &mut Ctx, ranged: bool) -> bool {
    if !m.throws {
        return false;
    }
    let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
        return false;
    };
    let d2 = dist2(m.pos, p.pos);
    if d2 > ICE_BALL_RANGE * ICE_BALL_RANGE {
        return false;
    }
    if d2 >= if ranged { 9.0 } else { 25.0 } {
        return true;
    }
    if crate::in_reach(m, &p) {
        return false;
    }
    let cell = p.pos.map(|v| v.floor() as i32);
    let cut_off = |path: &path::Path| path.target == cell && !path.reached;
    if let Some(path) = &m.nav.path {
        return cut_off(path);
    }
    let water = crate::in_water(m, c.w);
    let walk = crate::walker(m, c.w, c.s.difficulty, water);
    m.nav
        .path_to(c.w, &walk, p.pos, 0, m.follow_range())
        .is_some_and(|path| cut_off(&path))
}

/// `Frostbite.getRangedAttackIntervalMin`/`Max` в тиках.
pub fn ice_ball_interval(difficulty: u8) -> (i32, i32) {
    match difficulty {
        1 => (60, 60),
        3 => (15, 30),
        _ => (20, 40),
    }
}

/// `RangedAttackGoal.tick` без остановки в пределах дальности
/// (`stopWhenInRange` = false): бросает на ходу.
pub(super) fn zombie_throw_tick(attack_time: &mut i32, m: &mut Mob, c: &mut Ctx) {
    let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
        return;
    };
    let part = dist2(m.pos, p.pos).sqrt() / ICE_BALL_RANGE;
    let see = c.sees(m, &p);
    move_to(m, c, p.pos, 1, 1.0);
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    let (min, max) = ice_ball_interval(c.s.difficulty);
    let pause = (f64::from(min) + part * f64::from(max - min)).floor() as i32;
    *attack_time -= 1;
    if *attack_time == 0 {
        if see {
            m.out.push(Out::IceBall { target: p.uuid });
            *attack_time = pause;
        }
    } else if *attack_time < 0 {
        *attack_time = pause;
    }
}

pub(super) fn bow_tick(g: &mut RangedBow, m: &mut Mob, c: &mut Ctx) {
    let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
        return;
    };
    let d2 = dist2(m.pos, p.pos);
    let see = c.sees(m, &p);
    if see != (g.see_time > 0) {
        g.see_time = 0;
    }
    if see {
        g.see_time += 1;
    } else {
        g.see_time -= 1;
    }
    if d2 <= f64::from(BOW_RADIUS_SQR) && g.see_time >= 20 {
        m.nav.stop();
        g.strafing_time += 1;
    } else {
        move_to(m, c, p.pos, 0, g.speed);
        g.strafing_time = -1;
    }
    if g.strafing_time >= 20 {
        if c.next_float() < 0.3 {
            g.clockwise = !g.clockwise;
        }
        if c.next_float() < 0.3 {
            g.backwards = !g.backwards;
        }
        g.strafing_time = 0;
    }
    if g.strafing_time > -1 {
        if d2 > f64::from(BOW_RADIUS_SQR * 0.75) {
            g.backwards = false;
        } else if d2 < f64::from(BOW_RADIUS_SQR * 0.25) {
            g.backwards = true;
        }
        m.move_ctl.strafe(
            if g.backwards { -0.5 } else { 0.5 },
            if g.clockwise { 0.5 } else { -0.5 },
        );
        if let Some(steed) = &mut m.steed {
            steed.look = Some(p.pos);
        }
        look_at(m, &p, 30.0, 30.0);
    } else {
        m.look_ctl.set(p.eye(), 30.0, 30.0);
    }
    if let Some(ticks) = m.using_item {
        if !see && g.see_time < -60 {
            m.using_item = None;
        } else if see && ticks >= 20 {
            m.using_item = None;
            m.out.push(Out::Shoot {
                target: p.uuid,
                power: bow_power(ticks),
            });
            g.attack_time = g
                .fixed_interval
                .unwrap_or_else(|| bow_interval(c.s.difficulty));
        }
    } else {
        g.attack_time -= 1;
        if g.attack_time <= 0 && g.see_time >= -60 {
            m.using_item = Some(0);
        }
    }
}

/// `RangedCrossbowAttackGoal.tick`: подойти, зарядить 25 тиков, выждать
/// `20 + nextInt(20)` и выстрелить, если цель видна.
pub(super) fn crossbow_tick(g: &mut RangedCrossbow, m: &mut Mob, c: &mut Ctx) {
    let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
        return;
    };
    let see = c.sees(m, &p);
    if see != (g.see_time > 0) {
        g.see_time = 0;
    }
    if see {
        g.see_time += 1;
    } else {
        g.see_time -= 1;
    }
    let d2 = dist2(m.pos, p.pos);
    let approach = (d2 > CROSSBOW_RADIUS_SQR || g.see_time < 5) && g.attack_delay == 0;
    if approach {
        g.update_path_delay -= 1;
        if g.update_path_delay <= 0 {
            // `canRun`: бегом, только пока арбалет не заряжается.
            let speed = if g.state == 0 { g.speed } else { g.speed * 0.5 };
            move_to(m, c, p.pos, 0, speed);
            // `PATHFINDING_DELAY_RANGE`: 1–2 секунды.
            g.update_path_delay = 20 + c.next_int(21);
        }
    } else {
        g.update_path_delay = 0;
        m.nav.stop();
    }
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    // `BackUpIfTooClose`: пиглин пятится от цели ближе пяти блоков.
    if m.species == Species::Piglin && see && d2 < 25.0 {
        m.move_ctl.strafe(-0.75, 0.0);
        m.yaw = m.head_yaw;
    }
    match g.state {
        0 => {
            if !approach {
                m.using_item = Some(0);
                m.crossbow_charging = true;
                g.state = 1;
            }
        }
        1 => match m.using_item {
            None => g.state = 0,
            Some(t) => {
                let charge = crossbow_charge(m);
                if let Some(pull) = crossbow_pull(t, charge) {
                    m.out.push(Out::Crossbow(pull));
                }
                if t >= charge {
                    m.using_item = None;
                    m.crossbow_charging = false;
                    g.state = 2;
                    g.attack_delay = 20 + c.next_int(20);
                }
            }
        },
        2 => {
            g.attack_delay -= 1;
            if g.attack_delay == 0 {
                g.state = 3;
            }
        }
        _ => {
            if see {
                m.out.push(Out::ShootCrossbow { target: p.uuid });
                g.state = 0;
            }
        }
    }
}

/// `MeleeAttackGoal.tick` (+ `ZombieAttackGoal.tick`).
pub(super) fn melee_tick(g: &mut Melee, m: &mut Mob, c: &mut Ctx) {
    if let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) {
        m.look_ctl.set(p.eye(), 30.0, 30.0);
        g.recalc = (g.recalc - 1).max(0);
        if (g.follow || c.sees(m, &p))
            && g.recalc <= 0
            && (g.pathed == [0.0; 3] || dist2(p.pos, g.pathed) >= 1.0 || c.next_float() < 0.05)
        {
            g.pathed = p.pos;
            g.recalc = 4 + c.next_int(7);
            let d = dist2(m.pos, p.pos);
            if d > 1024.0 {
                g.recalc += 10;
            } else if d > 256.0 {
                g.recalc += 5;
            }
            if !move_to(m, c, p.pos, 0, g.speed) {
                g.recalc += 15;
            }
            // `adjustedTickDelay` у цели каждого тика — без изменений.
        }
        g.next_attack = (g.next_attack - 1).max(0);
        // `checkAndPerformAttack`.
        if g.next_attack <= 0 && crate::in_reach(m, &p) && c.sees(m, &p) {
            // `MeleeAttack.create`: детёныши хоглинов бьют чаще.
            g.next_attack = match m.species {
                Species::Hoglin | Species::Zoglin if m.is_baby() => 15,
                _ => g.interval,
            };
            m.strike = Some(p.uuid);
            m.struck = Some(p.uuid);
            m.bear_standing = false;
            panda_bites(m);
        } else if m.species == Species::PolarBear {
            // `PolarBearMeleeAttackGoal`: рядом с целью встаёт на дыбы.
            let near = p.body.width + 3.0;
            if dist2(m.pos, p.pos) < near * near {
                if g.next_attack <= 0 {
                    m.bear_standing = false;
                    g.next_attack = g.interval;
                }
                if g.next_attack <= 10 {
                    m.bear_standing = true;
                    if m.bear_growl == 0 {
                        m.bear_growl = 40;
                        m.out
                            .push(Out::Sound("minecraft:entity.polar_bear.warning", 1.0));
                    }
                }
            } else {
                g.next_attack = g.interval;
                m.bear_standing = false;
            }
        }
    }
    if g.zombie {
        g.raise_arm += 1;
        m.aggressive = g.raise_arm >= 5 && g.next_attack < g.interval / 2;
    }
}
