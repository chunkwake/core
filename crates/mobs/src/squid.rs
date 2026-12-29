//! `Squid`: движение толчками щупалец вместо навигации.

use std::f32::consts::{PI, TAU};

use super::*;

/// Счётчик щупалец и направление толчка (`tentacleMovement`,
/// `tentacleSpeed`, `movementVector`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub tentacles: f32,
    pub speed: f32,
    pub push: [f64; 3],
    /// `xBodyRot`: наклон тела, градусы.
    pub tilt: f32,
}

fn tentacle_speed(roll: f32) -> f32 {
    1.0 / (roll + 1.0) * 0.2
}

/// `SquidRandomMovementGoal`: новое направление раз в 25 своих тиков (цель
/// тикает через тик); без игроков рядом спрут замирает.
fn wander(m: &mut Mob, water: bool) {
    if m.no_action > 100 {
        m.squid.push = [0.0; 3];
        return;
    }
    if rand::random::<u32>().is_multiple_of(25) || !water || m.squid.push == [0.0; 3] {
        let turn = f64::from(rand::random::<f32>() * TAU);
        m.squid.push = [
            f64::from(turn.cos() as f32 * 0.2),
            f64::from(-0.1 + rand::random::<f32>() * 0.2),
            f64::from(turn.sin() as f32 * 0.2),
        ];
    }
}

/// `SquidFleeGoal`: от обидчика ближе 10 блоков, пока впереди вода или
/// воздух; у поверхности — без подъёма.
fn flee(m: &mut Mob, w: &World, s: &Senses) {
    let Some(from) = m
        .last_hurt_by
        .and_then(|(by, _)| s.prey.iter().find(|p| p.uuid == by))
        .map(|p| p.pos)
    else {
        return;
    };
    if dist2(m.pos, from) >= 100.0 {
        return;
    }
    let away: [f64; 3] = std::array::from_fn(|i| m.pos[i] - from[i]);
    let ahead: [i32; 3] = std::array::from_fn(|i| (m.pos[i] + away[i]).floor() as i32);
    let wet = (w.water)(ahead);
    let open = !wet && (w.shape)(ahead).is_empty();
    if !wet && !open {
        return;
    }
    let len = away.iter().map(|v| v * v).sum::<f64>().sqrt();
    let mut push = away;
    if len > 0.0 {
        let speed = if len > 5.0 {
            3.0 - (len - 5.0) / 5.0
        } else {
            3.0
        };
        if speed > 0.0 {
            push = push.map(|v| v * speed);
        }
    }
    if open {
        push[1] = 0.0;
    }
    m.squid.push = push.map(|v| v / 20.0);
}

/// Цели спрута: выполняются до движения.
pub(super) fn think(m: &mut Mob, w: &World, s: &Senses, water: bool) {
    if m.tick_count.is_multiple_of(2) {
        wander(m, water);
    }
    if water {
        flee(m, w, s);
    }
}

/// `Squid.aiStep` после `super.aiStep`: скорость следующего тика.
pub(super) fn after_move(m: &mut Mob, w: &World) {
    let state = &mut m.squid;
    if state.speed == 0.0 {
        state.speed = tentacle_speed(rand::random());
    }
    state.tentacles += state.speed;
    if state.tentacles > TAU {
        state.tentacles -= TAU;
        if rand::random::<u32>().is_multiple_of(10) {
            state.speed = tentacle_speed(rand::random());
        }
        m.out.push(goals::Out::SquidPulse);
    }
    if in_water(m, w) {
        if m.squid.tentacles < PI {
            if m.squid.tentacles / PI > 0.75 {
                m.vel = m.squid.push;
            }
        } else {
            m.vel = m.vel.map(|v| v * 0.9);
        }
        let to = -(path::atan2(m.vel[0], m.vel[2]) as f32).to_degrees();
        m.yaw += (to - m.yaw) * 0.1;
        let flat = m.vel[0].hypot(m.vel[2]);
        let to = -(path::atan2(flat, m.vel[1]) as f32).to_degrees();
        m.squid.tilt += (to - m.squid.tilt) * 0.1;
    } else {
        m.squid.tilt += (-90.0 - m.squid.tilt) * 0.02;
        let lift = match m.levitation {
            Some(amplifier) => 0.05 * (f64::from(amplifier) + 1.0),
            None => m.vel[1] - 0.08,
        };
        m.vel = [0.0, lift * f64::from(0.98f32), 0.0];
    }
}
