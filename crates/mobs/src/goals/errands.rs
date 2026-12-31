//! Цели, которых немного и у немногих: попрошайничество волка, полёт
//! попугая, взгляд на соседей, медведица с детёнышем, лечение разбойников.

use super::*;

/// На кого смотрит `LookAtPlayerGoal` с нестандартным классом или шансом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookKind {
    Player,
    /// `Mob.class`: любой моб и житель.
    Mob,
    /// Соплеменник; древний страж — тоже `Guardian`.
    Own,
}

/// Цель и её состояние.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    /// `LookAtPlayerGoal` с классом, шансом и `onlyHorizontal`.
    Look {
        kind: LookKind,
        range: f64,
        chance: f32,
        flat: bool,
        at: Option<u128>,
        time: i32,
    },
    /// `BegGoal(wolf, 8)`.
    Beg { player: Option<u128>, time: i32 },
    /// `FollowMobGoal(speed, stop, area)`.
    FollowMob {
        stop: f64,
        area: f64,
        leader: Option<u128>,
        recalc: i32,
    },
    /// `Parrot.ParrotWanderGoal`.
    Wander { to: [f64; 3] },
    /// `LandOnOwnersShoulderGoal`.
    Shoulder,
    /// `ClimbOnTopOfPowderSnowGoal`.
    ClimbSnow,
    /// `PolarBear.PolarBearAttackPlayersGoal`: игрок рядом с детёнышем.
    GuardCub { tg: TargetState },
    /// `NearestHealableRaiderTargetGoal<Raider>` ведьмы; перерыв считает
    /// `Mob::witch_heal_cooldown`.
    HealRaider { tg: TargetState },
    /// `Vex.VexChargeAttackGoal`: рывок к глазам цели.
    VexCharge,
    /// `Vex.VexRandomMoveGoal`: точка у места призыва.
    VexHover,
    /// `Vex.VexCopyOwnerTargetGoal`: цель хозяина.
    CopyOwner { tg: TargetState },
}

#[chunkwake_units::own_unit]
impl Errand {
    pub fn look(kind: LookKind, range: f64, chance: f32) -> Self {
        Self::Look {
            kind,
            range,
            chance,
            flat: false,
            at: None,
            time: 0,
        }
    }

    pub(super) fn flags(&self) -> u8 {
        match self {
            Errand::Look { .. } | Errand::Beg { .. } => LOOK,
            Errand::FollowMob { .. } => MOVE | LOOK,
            Errand::Wander { .. } | Errand::VexCharge | Errand::VexHover => MOVE,
            Errand::Shoulder => 0,
            Errand::ClimbSnow => JUMP,
            Errand::GuardCub { .. } | Errand::HealRaider { .. } | Errand::CopyOwner { .. } => {
                TARGET
            }
        }
    }

    pub(super) fn every_tick(&self) -> bool {
        matches!(self, Errand::ClimbSnow | Errand::VexCharge)
    }

    /// Имя цели у Paper (`MobGoalHelper.getKey`).
    pub(super) fn key(&self) -> &'static str {
        match self {
            Errand::Look { .. } => "look_at_player",
            Errand::Beg { .. } => "beg",
            Errand::FollowMob { .. } => "follow_mob",
            Errand::Wander { .. } => "parrot_wander",
            Errand::Shoulder => "land_on_owners_shoulder",
            Errand::ClimbSnow => "climb_on_top_of_powder_snow",
            Errand::GuardCub { .. } => "polar_bear_attack_players",
            Errand::HealRaider { .. } => "nearest_healable_raider",
            Errand::VexCharge => "vex_charge_attack",
            Errand::VexHover => "vex_random_move",
            Errand::CopyOwner { .. } => "vex_copy_owner_target",
        }
    }

    pub(super) fn can_use(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            Errand::Look {
                kind,
                range,
                chance,
                at,
                ..
            } => {
                if c.next_float() >= *chance {
                    return false;
                }
                *at = seen_near(m, c, *kind, *range);
                at.is_some()
            }
            Errand::Beg { player, .. } => {
                *player = seen_near(m, c, LookKind::Player, 8.0);
                player.is_some_and(|p| offers_food(c, p))
            }
            Errand::FollowMob { area, leader, .. } => {
                let area = *area;
                *leader =
                    c.s.crowd
                        .iter()
                        .find(|p| p.species.is_some_and(|s| s != m.species) && boxed(m, p, area))
                        .map(|p| p.uuid);
                leader.is_some()
            }
            Errand::Wander { to } => {
                if m.ridden || m.no_action >= 100 || c.next_int(reduced(120)) != 0 {
                    return false;
                }
                let mut spot = if crate::in_water(m, c.w) {
                    land_pos(m, c, 15, 15)
                } else {
                    None
                };
                if c.next_float() >= 0.001 {
                    spot = tree_top(m, c);
                }
                spot.or_else(|| fly_pos(m, c))
                    .inspect(|p| *to = *p)
                    .is_some()
            }
            // Летает ли хозяин и мокрый ли он, проверит сервер при посадке.
            Errand::Shoulder => {
                !m.sitting
                    && m.tick_count > 100
                    && m.tamed
                    && m.owner.is_some_and(|o| c.player(o).is_some())
            }
            Errand::ClimbSnow => {
                if !m.in_powder_snow && !m.was_in_powder_snow {
                    return false;
                }
                let p = m.pos.map(|v| v.floor() as i32);
                let above = [p[0], p[1] + 1, p[2]];
                path::cell(c.w, above).kind == path::PathType::PowderSnow
                    || (c.w.shape)(above).is_empty()
            }
            Errand::GuardCub { tg } => {
                if m.is_baby() || c.next_int(reduced(20)) != 0 {
                    return false;
                }
                let range = m.follow_range();
                let eye = m.eye();
                tg.target_mob =
                    c.s.prey
                        .iter()
                        .filter(|p| p.kind == PreyKind::Player && combat_ok(m, c, p, range))
                        .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                        .map(|p| p.uuid);
                tg.target_mob.is_some()
                    && c.s.kin.iter().any(|k| {
                        k.species == m.species
                            && k.age < 0
                            && (k.pos[0] - m.pos[0]).abs() <= 8.0 + m.size().0
                            && (k.pos[1] - m.pos[1]).abs() <= 4.0 + m.size().1
                            && (k.pos[2] - m.pos[2]).abs() <= 8.0 + m.size().0
                    })
            }
            Errand::HealRaider { tg } => {
                if m.witch_heal_cooldown > 0 || c.next_double() < 0.5 || !m.raider_raid_active {
                    return false;
                }
                let range = m.follow_range();
                let eye = m.eye();
                tg.target_mob =
                    c.s.crowd
                        .iter()
                        .filter(|p| {
                            p.uuid != m.uuid
                                && p.species
                                    .is_some_and(|s| s.is_raider() && s != Species::Witch)
                                && combat_ok(m, c, p, range)
                        })
                        .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                        .map(|p| p.uuid);
                tg.target_mob.is_some()
            }
            Errand::VexCharge => {
                m.move_ctl.op != path::MoveOp::MoveTo
                    && m.target
                        .and_then(|t| c.anyone(t))
                        .is_some_and(|p| dist2(p.pos, m.pos) > 4.0)
                    && c.next_int(reduced(7)) == 0
            }
            Errand::VexHover => {
                m.move_ctl.op != path::MoveOp::MoveTo && c.next_int(reduced(7)) == 0
            }
            Errand::CopyOwner { tg } => {
                tg.target_mob = m.owner_target.filter(|&t| c.anyone(t).is_some());
                tg.target_mob.is_some()
            }
        }
    }

    pub(super) fn can_continue(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            Errand::Look {
                range, at, time, ..
            } => {
                *time > 0
                    && at
                        .and_then(|u| c.anyone(u))
                        .is_some_and(|p| dist2(m.pos, p.pos) <= *range * *range)
            }
            Errand::Beg { player, time } => {
                *time > 0
                    && player.is_some_and(|u| {
                        c.player(u).is_some_and(|p| dist2(m.pos, p.pos) <= 64.0)
                            && offers_food(c, u)
                    })
            }
            Errand::FollowMob { stop, leader, .. } => {
                !m.nav.is_done()
                    && leader
                        .and_then(|u| c.anyone(u))
                        .is_some_and(|p| dist2(m.pos, p.pos) > *stop * *stop)
            }
            Errand::Wander { .. } => !m.nav.is_done() && !m.ridden,
            Errand::Shoulder | Errand::ClimbSnow => self.can_use(m, c),
            // `PolarBearAttackPlayersGoal` — обычный `TargetGoal`.
            Errand::GuardCub { tg } => target_continue(tg, true, m, c),
            Errand::CopyOwner { tg } => target_continue(tg, false, m, c),
            Errand::VexCharge => {
                m.move_ctl.op == path::MoveOp::MoveTo
                    && m.vex_charging
                    && m.target.is_some_and(|t| c.anyone(t).is_some())
            }
            Errand::VexHover => false,
            Errand::HealRaider { tg } => {
                let range = m.follow_range();
                m.target = m.target.or(tg.target_mob);
                m.target
                    .and_then(|u| c.anyone(u))
                    .is_some_and(|p| dist2(m.pos, p.pos) <= range * range)
            }
        }
    }

    pub(super) fn start(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            Errand::Look { time, .. } => *time = reduced(40 + c.next_int(40)),
            Errand::Beg { time, .. } => {
                m.wolf_begging = true;
                *time = reduced(40 + c.next_int(40));
            }
            Errand::FollowMob { recalc, .. } => *recalc = 0,
            Errand::Wander { to } => {
                let to = *to;
                move_to(m, c, to, 1, 1.0);
            }
            Errand::Shoulder | Errand::ClimbSnow => {}
            Errand::GuardCub { tg } | Errand::CopyOwner { tg } => {
                m.target = tg.target_mob;
                tg.unseen = 0;
            }
            Errand::VexCharge => {
                if let Some(p) = m.target.and_then(|t| c.anyone(t)) {
                    m.move_ctl.set_wanted(p.eye(), 1.0);
                }
                m.vex_charging = true;
                m.out.push(Out::Say("minecraft:entity.vex.charge"));
            }
            Errand::VexHover => {}
            Errand::HealRaider { tg } => {
                m.witch_heal_cooldown = reduced(200) as u32;
                m.target = tg.target_mob;
            }
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        match self {
            Errand::Look { at, .. } => *at = None,
            Errand::Beg { player, .. } => {
                m.wolf_begging = false;
                *player = None;
            }
            Errand::FollowMob { leader, .. } => {
                *leader = None;
                m.nav.stop();
            }
            Errand::Wander { .. } => m.nav.stop(),
            Errand::Shoulder | Errand::ClimbSnow => {}
            Errand::VexCharge => m.vex_charging = false,
            Errand::VexHover => {}
            Errand::GuardCub { tg } | Errand::HealRaider { tg } | Errand::CopyOwner { tg } => {
                m.target = None;
                tg.target_mob = None;
            }
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            Errand::Look { flat, at, time, .. } => {
                if let Some(p) = at.and_then(|u| c.anyone(u)) {
                    let y = if *flat { m.eye()[1] } else { p.eye()[1] };
                    m.look_ctl.look([p.pos[0], y, p.pos[2]]);
                    *time -= 1;
                }
            }
            Errand::Beg { player, time } => {
                if let Some(p) = player.and_then(|u| c.player(u)) {
                    m.look_ctl.set(p.eye(), 10.0, MAX_HEAD_X);
                    *time -= 1;
                }
            }
            Errand::FollowMob {
                stop,
                leader,
                recalc,
                ..
            } => {
                let Some(p) = leader.and_then(|u| c.anyone(u)) else {
                    return;
                };
                if m.leash.is_some() {
                    return;
                }
                m.look_ctl.set(p.eye(), 10.0, MAX_HEAD_X);
                *recalc -= 1;
                if *recalc > 0 {
                    return;
                }
                *recalc = reduced(10);
                let far = dist2(m.pos, p.pos);
                if far > *stop * *stop {
                    move_to(m, c, p.pos, 1, 1.0);
                    return;
                }
                m.nav.stop();
                // Вплотную отлетает назад; порог в ванили не в квадрате.
                if far <= *stop {
                    let back = [
                        m.pos[0] * 2.0 - p.pos[0],
                        m.pos[1],
                        m.pos[2] * 2.0 - p.pos[2],
                    ];
                    move_to(m, c, back, 1, 1.0);
                }
            }
            Errand::Shoulder => {
                if m.sitting || m.leash.is_some() {
                    return;
                }
                if let Some(p) = m.owner.and_then(|o| c.player(o))
                    && boxed(m, &p, 0.0)
                {
                    m.out.push(Out::Shoulder { owner: p.uuid });
                }
            }
            Errand::ClimbSnow => m.jump = true,
            Errand::VexCharge => {
                let Some(p) = m.target.and_then(|t| c.anyone(t)) else {
                    return;
                };
                if boxed(m, &p, 0.0) {
                    m.strike = Some(p.uuid);
                    m.vex_charging = false;
                } else if dist2(p.pos, m.pos) < 9.0 {
                    m.move_ctl.set_wanted(p.eye(), 1.0);
                }
            }
            Errand::VexHover => {
                let home = m
                    .bound_origin
                    .unwrap_or_else(|| m.pos.map(|v| v.floor() as i32));
                for _ in 0..3 {
                    let at = [
                        home[0] + c.next_int(15) - 7,
                        home[1] + c.next_int(11) - 5,
                        home[2] + c.next_int(15) - 7,
                    ];
                    if c.info(at).air {
                        let to = at.map(|v| f64::from(v) + 0.5);
                        m.move_ctl.set_wanted(to, 0.25);
                        if m.target.is_none() {
                            m.look_ctl.set(to, 180.0, 20.0);
                        }
                        break;
                    }
                }
            }
            Errand::Wander { .. }
            | Errand::GuardCub { .. }
            | Errand::HealRaider { .. }
            | Errand::CopyOwner { .. } => {}
        }
    }
}

/// Рамка моба, раздутая на `by`, задевает рамку цели.
pub(super) fn boxed(m: &Mob, p: &Prey, by: f64) -> bool {
    let (w, h) = m.size();
    let side = (w + p.body.width) / 2.0 + by;
    (p.pos[0] - m.pos[0]).abs() < side
        && (p.pos[2] - m.pos[2]).abs() < side
        && p.pos[1] < m.pos[1] + h + by
        && p.pos[1] + p.body.height > m.pos[1] - by
}

/// Ближайший видимый в `range` (`getNearestPlayer` / `getNearestEntity`).
fn seen_near(m: &Mob, c: &Ctx, kind: LookKind, range: f64) -> Option<u128> {
    let eye = m.eye();
    let list = match kind {
        LookKind::Player => c.s.players,
        _ => c.s.crowd,
    };
    list.iter()
        .filter(|p| p.uuid != m.uuid)
        .filter(|p| match kind {
            LookKind::Player | LookKind::Mob => true,
            LookKind::Own => {
                p.species == Some(m.species)
                    || matches!(m.species, Species::Guardian | Species::ElderGuardian)
                        && matches!(p.species, Some(Species::Guardian | Species::ElderGuardian))
            }
        })
        .filter(|p| dist2(p.pos, m.pos) <= range * range)
        // `getBoundingBox().inflate(range, 3, range)`.
        .filter(|p| {
            kind == LookKind::Player
                || p.pos[1] < m.pos[1] + m.size().1 + 3.0
                    && p.pos[1] + p.body.height > m.pos[1] - 3.0
        })
        .filter(|p| c.sees(m, p))
        .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
        .map(|p| p.uuid)
}

/// `BegGoal.playerHoldingInteresting`: в руке кость или корм.
fn offers_food(c: &Ctx, uuid: u128) -> bool {
    c.player(uuid)
        .is_some_and(|p| c.s.tempters.iter().any(|t| t.pos == p.pos))
}

/// `ParrotWanderGoal.getTreePos`: первая свободная клетка (две по высоте)
/// над листвой или бревном в коробке 3×6×3.
fn tree_top(m: &Mob, c: &Ctx) -> Option<[f64; 3]> {
    let me = m.pos.map(|v| v.floor() as i32);
    let from = [3.0, 6.0, 3.0];
    let lo: [i32; 3] = std::array::from_fn(|i| (m.pos[i] - from[i]).floor() as i32);
    let hi: [i32; 3] = std::array::from_fn(|i| (m.pos[i] + from[i]).floor() as i32);
    for z in lo[2]..=hi[2] {
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                if [x, y, z] != me
                    && c.info([x, y - 1, z]).perch
                    && c.info([x, y, z]).air
                    && c.info([x, y + 1, z]).air
                {
                    return Some([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]);
                }
            }
        }
    }
    None
}
