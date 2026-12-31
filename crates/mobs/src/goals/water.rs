//! Цели водных мобов: стая рыб (`FollowFlockLeaderGoal`) и дельфин.

use super::*;

/// Цель водного моба и её состояние.
#[derive(Clone, Debug, PartialEq)]
pub enum Aqua {
    /// `FollowFlockLeaderGoal`: `wait` — `nextStartTick`.
    School { wait: Option<i32>, recalc: i32 },
    /// `Dolphin.DolphinSwimWithPlayerGoal`.
    SwimWithPlayer { player: Option<u128> },
    /// `FollowPlayerRiddenEntityGoal`: `ahead` — уже плывёт впереди.
    Escort { recalc: i32, ahead: bool },
    /// `DolphinJumpGoal(10)`.
    Jump { breached: bool },
    /// `BreathAirGoal`.
    BreathAir,
    /// `Dolphin.DolphinSwimToTreasureGoal`.
    Treasure { stuck: bool },
}

/// `AbstractSchoolingFish.getMaxSchoolSize`.
pub fn max_school(species: Species) -> i32 {
    if species == Species::Salmon { 5 } else { 8 }
}

/// `AbstractSchoolingFish`: треска, лосось и тропическая рыба.
pub fn shoals(species: Species) -> bool {
    matches!(
        species,
        Species::Cod | Species::Salmon | Species::TropicalFish
    )
}

/// `AbstractSchoolingFish.isFollower`: вожак есть и жив.
pub(super) fn follows(leader: Option<i32>, c: &Ctx) -> bool {
    leader.is_some_and(|l| c.kin(l).is_some())
}

/// `Entity.getMotionDirection` по повороту.
fn heading(m: &Mob) -> [i32; 2] {
    facing(m.yaw)
}

fn facing(yaw: f32) -> [i32; 2] {
    match ((f64::from(yaw) / 90.0 + 0.5).floor() as i32) & 3 {
        0 => [0, 1],
        1 => [-1, 0],
        2 => [0, -1],
        _ => [1, 0],
    }
}

/// `closerToCenterThan` до сокровища на высоте самого дельфина.
fn at_treasure(m: &Mob, t: [i32; 3]) -> bool {
    let y = m.pos[1].floor() + 0.5;
    dist2(m.pos, [f64::from(t[0]) + 0.5, y, f64::from(t[2]) + 0.5]) < 16.0
}

#[chunkwake_units::own_unit]
impl Aqua {
    pub(super) fn flags(&self) -> u8 {
        match self {
            Aqua::School { .. } => 0,
            Aqua::Jump { .. } => MOVE | JUMP,
            _ => MOVE | LOOK,
        }
    }

    /// `Goal.isInterruptable`.
    pub(super) fn interruptable(&self) -> bool {
        !matches!(
            self,
            Aqua::Jump { .. } | Aqua::BreathAir | Aqua::Treasure { .. }
        )
    }

    pub(super) fn can_use(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            Aqua::School { wait, .. } => {
                if m.school_size > 1 {
                    return false;
                }
                if follows(m.school_leader, c) {
                    return true;
                }
                let left = wait.get_or_insert_with(|| reduced(200 + c.next_int(200) % 20));
                if *left > 0 {
                    *left -= 1;
                    return false;
                }
                *left = reduced(200 + c.next_int(200) % 20);
                join_school(m, c);
                follows(m.school_leader, c)
            }
            Aqua::SwimWithPlayer { player } => {
                let near =
                    c.s.players
                        .iter()
                        .filter(|p| dist2(p.pos, m.pos) < 100.0)
                        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)));
                *player = near.map(|p| p.uuid);
                near.is_some_and(|p| p.swimming && m.target != Some(p.uuid))
            }
            Aqua::Jump { .. } => {
                if c.next_int(reduced(10)) != 0 {
                    return false;
                }
                let [sx, sz] = heading(m);
                let at = m.pos.map(|v| v.floor() as i32);
                [0, 1, 4, 5, 6, 7].iter().all(|&i| {
                    let p = |dy: i32| [at[0] + sx * i, at[1] + dy, at[2] + sz * i];
                    let clear = |p| path::cell(c.w, p).has(path::Cell::AIR);
                    (c.w.water)(p(0)) && clear(p(1)) && clear(p(2))
                })
            }
            Aqua::Escort { .. } => m.escort.is_some(),
            Aqua::BreathAir => m.air < 140,
            Aqua::Treasure { .. } => m.got_fish && m.air >= 100,
        }
    }

    pub(super) fn can_continue(&mut self, m: &Mob, c: &Ctx) -> bool {
        match self {
            Aqua::School { .. } => m
                .school_leader
                .and_then(|l| c.kin(l))
                .is_some_and(|k| dist2(k.pos, m.pos) <= 121.0),
            Aqua::SwimWithPlayer { player } => player
                .and_then(|p| c.player(p))
                .is_some_and(|p| p.swimming && dist2(p.pos, m.pos) < 256.0),
            Aqua::Jump { .. } => {
                let vy = m.vel[1];
                (vy * vy >= f64::from(0.03f32)
                    || m.pitch == 0.0
                    || m.pitch.abs() >= 10.0
                    || !crate::in_water(m, c.w))
                    && !m.on_ground
            }
            Aqua::Escort { .. } => m.escort.is_some(),
            Aqua::BreathAir => m.air < 140,
            // Место сокровища приходит от сервера в следующий тик.
            Aqua::Treasure { stuck } => {
                !*stuck
                    && m.air >= 100
                    && m.got_fish
                    && m.treasure.is_none_or(|t| !at_treasure(m, t))
            }
        }
    }

    pub(super) fn start(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            Aqua::Escort { recalc, ahead } => (*recalc, *ahead) = (0, false),
            Aqua::School { recalc, .. } => *recalc = 0,
            Aqua::SwimWithPlayer { player } => {
                if let Some(target) = *player {
                    m.out.push(Out::DolphinGrace { target });
                }
            }
            Aqua::Jump { breached } => {
                *breached = false;
                let [sx, sz] = heading(m);
                m.vel[0] += f64::from(sx) * 0.6;
                m.vel[1] += 0.7;
                m.vel[2] += f64::from(sz) * 0.6;
                m.nav.stop();
            }
            Aqua::BreathAir => {
                m.nav.stop();
                rise(m, c);
            }
            Aqua::Treasure { stuck } => {
                *stuck = false;
                m.nav.stop();
                m.treasure = None;
                m.out.push(Out::DolphinTreasure);
            }
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        match self {
            Aqua::School { .. } => {
                if let Some(leader) = m.school_leader.take() {
                    m.out.push(Out::LeaveSchool { leader });
                }
            }
            Aqua::SwimWithPlayer { player } => {
                *player = None;
                m.nav.stop();
            }
            Aqua::Escort { .. } => m.escort = None,
            Aqua::Jump { .. } => m.pitch = 0.0,
            Aqua::BreathAir => {}
            Aqua::Treasure { stuck } => {
                if *stuck || m.treasure.is_none_or(|t| at_treasure(m, t)) {
                    m.got_fish = false;
                }
            }
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            Aqua::School { recalc, .. } => {
                *recalc -= 1;
                if *recalc <= 0 {
                    *recalc = reduced(10);
                    if let Some(k) = m.school_leader.and_then(|l| c.kin(l)) {
                        move_to(m, c, k.pos, 1, 1.0);
                    }
                }
            }
            Aqua::SwimWithPlayer { player } => {
                let Some(p) = player.and_then(|p| c.player(p)) else {
                    return;
                };
                m.look_ctl.set(p.eye(), 21.0, 1.0);
                if dist2(p.pos, m.pos) < 6.25 {
                    m.nav.stop();
                } else {
                    move_to(m, c, p.pos, 1, 4.0);
                }
                if p.swimming && c.next_int(6) == 0 {
                    m.out.push(Out::DolphinGrace { target: p.uuid });
                }
            }
            Aqua::Escort { recalc, ahead } => {
                let Some((_, at, yaw)) = m.escort else {
                    return;
                };
                let push = if *ahead { 0.01f32 } else { 0.015 };
                crate::sulfur::move_relative(m, f64::from(push), m.zza);
                let (w, h) = m.size();
                let step = crate::physics::collide_move(m.pos, w / 2.0, h, m.vel, false, 0.0, c.w);
                m.pos = std::array::from_fn(|i| m.pos[i] + step[i]);
                *recalc -= 1;
                if *recalc > 0 {
                    return;
                }
                *recalc = reduced(10);
                let way = facing(yaw);
                let side = if *ahead { 10 } else { -1 };
                let cell = at.map(|v| v.floor() as i32);
                let to = [
                    cell[0] + way[0] * side,
                    cell[1] - 1,
                    cell[2] + way[1] * side,
                ];
                move_to(m, c, to.map(f64::from), 1, 1.0);
                let far = dist2(m.pos, at);
                if !*ahead && far < 16.0 || *ahead && far > 144.0 {
                    *recalc = 0;
                    *ahead = !*ahead;
                }
            }
            Aqua::Jump { breached } => {
                if !*breached && (c.w.water)(m.pos.map(|v| v.floor() as i32)) {
                    *breached = true;
                    m.out.push(Out::Sound("minecraft:entity.dolphin.jump", 1.0));
                }
                let [vx, vy, vz] = m.vel;
                if vy * vy < f64::from(0.03f32) && m.pitch != 0.0 {
                    m.pitch += 0.2 * crate::physics::wrap(-m.pitch);
                } else if (vx * vx + vy * vy + vz * vz).sqrt() > 1.0e-5 {
                    let flat = (vx * vx + vz * vz).sqrt();
                    m.pitch = (-vy).atan2(flat).to_degrees() as f32;
                }
            }
            Aqua::BreathAir => rise(m, c),
            Aqua::Treasure { stuck } => {
                let Some(t) = m.treasure else {
                    return;
                };
                if !m.nav.is_done() && !m.nav.near_end(m.pos, 12.0) {
                    return;
                }
                let to = [
                    f64::from(t[0]) + 0.5,
                    f64::from(t[1]) + 0.5,
                    f64::from(t[2]) + 0.5,
                ];
                use std::f64::consts::{FRAC_PI_2, FRAC_PI_8};
                let mut next = pos_towards(m, c, 16, 1, to, FRAC_PI_8)
                    .or_else(|| pos_towards(m, c, 8, 4, to, FRAC_PI_2));
                if next.is_some_and(|p| !(c.w.water)(p.map(|v| v.floor() as i32))) {
                    next = pos_towards(m, c, 8, 5, to, FRAC_PI_2);
                }
                let Some(next) = next else {
                    *stuck = true;
                    return;
                };
                m.look_ctl.set(next, 21.0, 1.0);
                move_to(m, c, next, 1, f64::from(1.3f32));
                if c.next_int(reduced(80)) == 0 {
                    m.out.push(Out::DolphinSparkle);
                }
            }
        }
    }
}

/// `FollowFlockLeaderGoal.canUse`: вожак с местом в стае (или сама рыба)
/// забирает свободных соседей.
fn join_school(m: &mut Mob, c: &mut Ctx) {
    let me = c.s.entity_id;
    let (w, h) = m.size();
    let near: Vec<Kin> =
        c.s.kin
            .iter()
            .filter(|k| k.species == m.species)
            .filter(|k| {
                (k.pos[0] - m.pos[0]).abs() < 8.0 + w
                    && (k.pos[1] - m.pos[1]).abs() < 8.0 + h
                    && (k.pos[2] - m.pos[2]).abs() < 8.0 + w
            })
            .copied()
            .collect();
    let max = max_school(m.species);
    let leader = near
        .iter()
        .find(|k| k.school_size > 1 && k.school_size < max);
    let (leader, size) = leader.map_or((me, m.school_size), |k| (k.id, k.school_size));
    let room = (max - size).max(0) as usize;
    let mut joined = [-1; 8];
    let free = near
        .iter()
        .filter(|k| !follows(k.school_leader, c))
        .take(room)
        .map(|k| k.id)
        .filter(|&id| id != leader);
    for (slot, id) in joined.iter_mut().zip(free) {
        *slot = id;
    }
    if joined[0] < 0 {
        return;
    }
    if joined.contains(&me) {
        m.school_leader = Some(leader);
    }
    m.out.push(Out::JoinSchool { leader, joined });
}

/// `BreathAirGoal.findAirPosition` и её же толчок вверх.
fn rise(m: &mut Mob, c: &mut Ctx) {
    let at = m.pos.map(|v| v.floor() as i32);
    let air = |p: [i32; 3]| {
        let cell = path::cell(c.w, p);
        !(c.w.water)(p) && cell.kind != path::PathType::Lava && !cell.has(path::Cell::SOLID)
    };
    // `BlockPos.neighborColumn`: свой столбец целиком, затем четыре соседних.
    let found = [[0, 0], [0, -1], [1, 0], [0, 1], [-1, 0]]
        .into_iter()
        .flat_map(|[x, z]| (0..=8).map(move |y| [at[0] + x, at[1] + y, at[2] + z]))
        .find(|&p| air(p));
    let p = found.unwrap_or([at[0], (m.pos[1] + 8.0).floor() as i32, at[2]]);
    let to = [f64::from(p[0]), f64::from(p[1] + 1), f64::from(p[2])];
    move_to(m, c, to, 1, 1.0);
}

/// `TurtleGoToWaterGoal.moveMobToBlock`.
pub(super) fn turtle_to_water(m: &mut Mob, c: &mut Ctx, to: Option<[i32; 3]>) {
    if let Some(p) = to {
        let speed = if m.is_baby() { 2.0 } else { 1.0 };
        let to = [
            f64::from(p[0]) + 0.5,
            f64::from(p[1] + 1),
            f64::from(p[2]) + 0.5,
        ];
        move_to(m, c, to, 1, speed);
    }
}

/// Отрезок пути черепахи к далёкой точке; `wet` — только водой. `false` —
/// подходящей точки нет.
pub(super) fn turtle_leg(m: &mut Mob, c: &mut Ctx, to: [i32; 3], wet: bool) -> bool {
    use std::f64::consts::{FRAC_PI_2, PI};
    let to = [
        f64::from(to[0]) + 0.5,
        f64::from(to[1]),
        f64::from(to[2]) + 0.5,
    ];
    let mut next =
        pos_towards(m, c, 16, 3, to, PI / 10.0).or_else(|| pos_towards(m, c, 8, 7, to, FRAC_PI_2));
    if wet && next.is_some_and(|p| !(c.w.water)(p.map(|v| v.floor() as i32))) {
        next = pos_towards(m, c, 16, 5, to, FRAC_PI_2);
    }
    let Some(next) = next else {
        return false;
    };
    move_to(m, c, next, 1, 1.0);
    true
}
