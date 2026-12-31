//! Повадки панды: сидит с бамбуком, лежит на спине, кувыркается.

use super::*;
use crate::{
    PANDA_AGGRESSIVE, PANDA_LAZY, PANDA_ON_BACK, PANDA_PLAYFUL, PANDA_ROLLING, PANDA_SITTING,
    PANDA_WORRIED, in_water,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PandaGoal {
    /// `PandaSitGoal`: идёт к бамбуку или торту и садится есть.
    Sit { wait: u32 },
    /// `PandaLieOnBackGoal`: ленивая ложится на спину.
    Lie { wait: u32 },
    /// `PandaRollGoal`: детёныш или игривая кувыркается.
    Roll,
}

/// `getBoundingBox().inflate(reach)` задевает предмет, который панда ест.
fn snack(m: &Mob, c: &Ctx, reach: f64) -> Option<[f64; 3]> {
    let (w, h) = m.size();
    let side = w / 2.0 + reach + 0.125;
    c.s.items
        .iter()
        .filter(|i| crate::panda_eats(i.item) && i.pickup_delay == 0)
        .find(|i| {
            (i.pos[0] - m.pos[0]).abs() < side
                && (i.pos[2] - m.pos[2]).abs() < side
                && i.pos[1] + 0.25 > m.pos[1] - reach
                && i.pos[1] < m.pos[1] + h + reach
        })
        .map(|i| i.pos)
}

/// `Panda.tryToSit`.
fn try_to_sit(m: &mut Mob, c: &Ctx) {
    if !in_water(m, c.w) {
        m.panda_sit();
    }
}

/// Общее `canContinueToUse` сидящей и лежащей: ленивая держится дольше.
fn stays_down(m: &Mob, c: &mut Ctx) -> bool {
    !in_water(m, c.w)
        && (m.panda_variant() == PANDA_LAZY || c.next_int(reduced(600)) != 1)
        && c.next_int(reduced(2000)) != 1
}

#[chunkwake_units::own_unit]
impl PandaGoal {
    pub(super) fn flags(&self) -> u8 {
        match self {
            PandaGoal::Sit { .. } => MOVE,
            PandaGoal::Lie { .. } => 0,
            PandaGoal::Roll => MOVE | LOOK | JUMP,
        }
    }

    pub(super) fn key(&self) -> &'static str {
        match self {
            PandaGoal::Sit { .. } => "panda_sit",
            PandaGoal::Lie { .. } => "panda_lie_on_back",
            PandaGoal::Roll => "panda_roll",
        }
    }

    pub(super) fn can_use(&self, m: &Mob, c: &mut Ctx) -> bool {
        match self {
            PandaGoal::Sit { wait } => {
                *wait <= m.tick_count
                    && !m.is_baby()
                    && !in_water(m, c.w)
                    && m.panda_can_act()
                    && m.panda_unhappy <= 0
                    && (m.equipment[0].is_some() || snack(m, c, 6.0).is_some())
            }
            PandaGoal::Lie { wait } => {
                *wait < m.tick_count
                    && m.panda_variant() == PANDA_LAZY
                    && m.panda_can_act()
                    && c.next_int(reduced(400)) == 1
            }
            PandaGoal::Roll => {
                let playful = m.panda_variant() == PANDA_PLAYFUL;
                if !(m.is_baby() || playful) || !m.on_ground || !m.panda_can_act() {
                    return false;
                }
                let (sin, cos) = f64::from(m.yaw).to_radians().sin_cos();
                let step = |v: f64| if v.abs() > 0.5 { v.signum() as i32 } else { 0 };
                let feet = m.pos.map(|v| v.floor() as i32);
                let ahead = [feet[0] + step(-sin), feet[1] - 1, feet[2] + step(cos)];
                path::cell(c.w, ahead).has(path::Cell::AIR)
                    || playful && c.next_int(reduced(60)) == 1
                    || c.next_int(reduced(500)) == 1
            }
        }
    }

    pub(super) fn can_continue(&self, m: &Mob, c: &mut Ctx) -> bool {
        !matches!(self, PandaGoal::Roll) && stays_down(m, c)
    }

    pub(super) fn start(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            PandaGoal::Sit { wait } => {
                if m.equipment[0].is_some() {
                    try_to_sit(m, c);
                } else if let Some(at) = snack(m, c, 8.0) {
                    move_to(m, c, at, 0, 1.2);
                }
                *wait = 0;
            }
            PandaGoal::Lie { wait } => {
                m.set_panda_flag(PANDA_ON_BACK, true);
                *wait = 0;
            }
            PandaGoal::Roll => m.set_panda_flag(PANDA_ROLLING, true),
        }
    }

    pub(super) fn tick(&self, m: &mut Mob, c: &Ctx) {
        if matches!(self, PandaGoal::Sit { .. })
            && !m.panda_flag(PANDA_SITTING)
            && m.equipment[0].is_some()
        {
            try_to_sit(m, c);
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            PandaGoal::Sit { wait } => {
                if let Some(held) = m.equipment[0].take() {
                    m.out.push(Out::PandaPaw { drop: Some(held) });
                    let most = if m.panda_variant() == PANDA_LAZY {
                        50
                    } else {
                        150
                    };
                    *wait = m.tick_count + (c.next_int(most) + 10) as u32 * 20;
                }
                m.set_panda_flag(PANDA_SITTING, false);
            }
            PandaGoal::Lie { wait } => {
                m.set_panda_flag(PANDA_ON_BACK, false);
                *wait = m.tick_count + 200;
            }
            PandaGoal::Roll => {}
        }
    }
}

/// `PandaBreedGoal.canUse` поверх найденной пары: без бамбука рядом панда
/// грустит и смотрит на игрока.
pub(super) fn panda_mates(m: &mut Mob, c: &Ctx) -> bool {
    if m.panda_unhappy != 0 {
        return false;
    }
    let [x, y, z] = m.pos.map(|v| v.floor() as i32);
    let found = (0..3)
        .any(|dy| (-7..=7).any(|dx| (-7..=7).any(|dz| c.info([x + dx, y + dy, z + dz]).bamboo)));
    if !found && m.panda_breed_wait <= m.tick_count {
        m.panda_unhappy = 32;
        m.panda_breed_wait = m.tick_count + 600;
        m.panda_gaze =
            c.s.players
                .iter()
                .filter(|p| dist2(p.pos, m.pos) <= 64.0 && c.sees(m, p))
                .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                .map(|p| p.uuid);
    }
    found
}

/// `PandaHurtByTargetGoal`: укусила или получила бамбук — остыла.
pub(super) fn panda_calmed(m: &Mob) -> bool {
    m.species == Species::Panda && (m.panda_got_bamboo || m.panda_did_bite)
}

/// Своё из `Panda.tick`: тревога, грусть, кувырок и еда.
pub(crate) fn panda_tick(m: &mut Mob, w: &World, s: &mut Senses) {
    let worried = m.panda_variant() == PANDA_WORRIED;
    m.panda_scared = worried && s.level.thunder;
    if worried {
        if s.level.thunder && !in_water(m, w) {
            m.set_panda_flag(PANDA_SITTING, true);
            m.panda_eat = 0;
        } else if m.panda_eat == 0 {
            m.set_panda_flag(PANDA_SITTING, false);
        }
    }
    if m.target.is_none() {
        m.panda_got_bamboo = false;
        m.panda_did_bite = false;
    }
    if m.panda_unhappy > 0 {
        if let Some(p) = m.target.and_then(|t| s.victim(t)) {
            m.look_ctl.set(p.eye(), 90.0, 90.0);
        }
        if matches!(m.panda_unhappy, 29 | 14) {
            m.out
                .push(Out::Sound("minecraft:entity.panda.cant_breed", 1.0));
        }
        m.panda_unhappy -= 1;
    }
    roll(m);
    if m.panda_flag(PANDA_SITTING) {
        m.pitch = 0.0;
    }
    eat(m, s);
}

/// `Panda.handleRoll`: три подскока за 32 тика.
fn roll(m: &mut Mob) {
    if !m.panda_flag(PANDA_ROLLING) {
        m.panda_roll = 0;
        return;
    }
    m.panda_roll += 1;
    match m.panda_roll {
        1 => {
            let (sin, cos) = f64::from(m.yaw).to_radians().sin_cos();
            let push = f64::from(if m.is_baby() { 0.1f32 } else { 0.2 });
            m.panda_roll_push = [m.vel[0] - sin * push, m.vel[2] + cos * push];
            m.vel = [m.panda_roll_push[0], 0.27, m.panda_roll_push[1]];
        }
        7 | 15 | 23 => m.vel = [0.0, if m.on_ground { 0.27 } else { m.vel[1] }, 0.0],
        2..=32 => {
            m.vel[0] = m.panda_roll_push[0];
            m.vel[2] = m.panda_roll_push[1];
        }
        _ => m.set_panda_flag(PANDA_ROLLING, false),
    }
}

/// `Panda.handleEating`.
fn eat(m: &mut Mob, s: &mut Senses) {
    let sits = m.panda_flag(PANDA_SITTING);
    let mut roll = |n: i32| ((s.rand)() * f64::from(n)) as i32;
    if m.equipment[0].is_none() || !sits {
        m.panda_eat = 0;
        return;
    }
    if m.panda_eat == 0 && !m.panda_scared && roll(80) == 1 {
        m.panda_eat = 1;
    }
    if m.panda_eat == 0 {
        return;
    }
    if m.panda_eat % 5 == 0 {
        let volume = 0.5 + 0.5 * roll(2) as f32;
        m.out.push(Out::Sound("minecraft:entity.panda.eat", volume));
    }
    if m.panda_eat > 80 && roll(20) == 1 {
        if m.panda_eat > 100 && m.equipment[0].is_some_and(|h| crate::panda_eats(h.item)) {
            m.equipment[0] = None;
            m.out.push(Out::PandaPaw { drop: None });
            m.set_panda_flag(PANDA_SITTING, false);
        }
        m.panda_eat = 0;
        return;
    }
    m.panda_eat += 1;
}

/// `Panda.doHurtTarget`: незлая панда кусает один раз.
pub(super) fn panda_bites(m: &mut Mob) {
    if m.species == Species::Panda && m.panda_variant() != PANDA_AGGRESSIVE {
        m.panda_did_bite = true;
    }
}
