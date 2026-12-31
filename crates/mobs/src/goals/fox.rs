//! Цели лисы: подкрадывание, прыжок, сон, укрытие и наблюдение сидя.

use super::*;
use crate::{
    FOX_CROUCHING, FOX_DEFENDING, FOX_FACEPLANTED, FOX_INTERESTED, FOX_POUNCING, FOX_SITTING,
    FOX_SLEEPING,
};

/// `Fox.isFullyCrouched`: `crouchAmount` растёт на 0,2 за тик до 5.
pub const FOX_CROUCHED: u8 = 25;

#[derive(Clone, Debug, PartialEq)]
pub enum FoxGoal {
    /// `FaceplantGoal`: торчит мордой в снегу.
    Faceplant { left: i32 },
    /// `StalkPreyGoal`: подходит к курице или кролику на 6 блоков.
    Stalk,
    /// `FoxPounceGoal`.
    Pounce,
    /// `SeekShelterGoal`: днём и в грозу прячется от открытого неба.
    Shelter { wait: i32, to: [f64; 3] },
    /// `SleepGoal`.
    Sleep { wait: i32 },
    /// `PerchAndSearchGoal`: сидит и озирается.
    Perch {
        rel: [f64; 2],
        time: i32,
        looks: i32,
    },
    /// `landTargetGoal`/`turtleEggTargetGoal` и `fishTargetGoal`: рыжая лиса
    /// сперва ищет добычу на суше, полярная — рыбу.
    Hunt { first: bool, tg: TargetState },
}

#[chunkwake_units::own_unit]
impl FoxGoal {
    pub fn hunt(first: bool) -> Self {
        Self::Hunt {
            first,
            tg: TargetState::default(),
        }
    }

    pub(super) fn flags(&self) -> u8 {
        match self {
            FoxGoal::Faceplant { .. } | FoxGoal::Sleep { .. } => MOVE | LOOK | JUMP,
            FoxGoal::Stalk | FoxGoal::Perch { .. } => MOVE | LOOK,
            FoxGoal::Pounce => MOVE | JUMP,
            FoxGoal::Shelter { .. } => MOVE,
            FoxGoal::Hunt { .. } => TARGET,
        }
    }

    /// `JumpGoal` требует каждого тика.
    pub(super) fn every_tick(&self) -> bool {
        matches!(self, FoxGoal::Pounce)
    }

    pub(super) fn key(&self) -> &'static str {
        match self {
            FoxGoal::Faceplant { .. } => "fox_faceplant",
            FoxGoal::Stalk => "fox_stalk_prey",
            FoxGoal::Pounce => "fox_pounce",
            FoxGoal::Shelter { .. } => "fox_seek_shelter",
            FoxGoal::Sleep { .. } => "fox_sleep",
            FoxGoal::Perch { .. } => "fox_perch_and_search",
            FoxGoal::Hunt { .. } => "nearest_attackable",
        }
    }

    pub(super) fn can_use(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            FoxGoal::Faceplant { .. } => m.fox_flag(FOX_FACEPLANTED),
            FoxGoal::Stalk => {
                !m.fox_flag(FOX_SLEEPING | FOX_CROUCHING | FOX_INTERESTED)
                    && !m.jump
                    && m.target.and_then(|t| c.prey(t)).is_some_and(|p| {
                        matches!(p.species, Some(Species::Chicken | Species::Rabbit))
                            && dist2(m.pos, p.pos) > 36.0
                    })
            }
            FoxGoal::Pounce => {
                if m.fox_crouch < FOX_CROUCHED {
                    return false;
                }
                let Some(p) = m.target.and_then(|t| c.anyone(t)) else {
                    return false;
                };
                let clear = path_clear(m, c, p.pos);
                if !clear {
                    m.set_fox_flag(FOX_CROUCHING | FOX_INTERESTED, false);
                }
                clear
            }
            FoxGoal::Shelter { wait, to } => {
                if m.fox_flag(FOX_SLEEPING) || m.target.is_some() {
                    return false;
                }
                let at = m.pos.map(|v| v.floor() as i32);
                if !(c.s.level.thunder && c.info(at).sky) {
                    if *wait > 0 {
                        *wait -= 1;
                        return false;
                    }
                    *wait = 100;
                    let village = c.s.level.sections_to_village(at.map(|v| v >> 4)) <= 1;
                    if !c.s.bright_outside || !c.info(at).sky || village {
                        return false;
                    }
                }
                match hide_pos(m, c) {
                    Some(p) => {
                        *to = p;
                        true
                    }
                    None => false,
                }
            }
            FoxGoal::Sleep { wait } => {
                m.xxa == 0.0 && m.zza == 0.0 && (can_sleep(wait, m, c) || m.fox_flag(FOX_SLEEPING))
            }
            FoxGoal::Perch { .. } => {
                m.last_hurt_by.is_none()
                    && c.next_float() < 0.02
                    && !m.fox_flag(FOX_SLEEPING | FOX_POUNCING | FOX_CROUCHING)
                    && m.target.is_none()
                    && m.nav.is_done()
                    && !alerted(m, c)
            }
            FoxGoal::Hunt { first, tg } => {
                let fish = *first == (m.fox_variant == crate::FOX_SNOW);
                if c.next_int(reduced(if fish { 20 } else { 10 })) != 0 {
                    return false;
                }
                let range = m.follow_range();
                let eye = m.eye();
                tg.target_mob =
                    c.s.prey
                        .iter()
                        .filter(|p| p.species.is_some_and(shoals) == fish)
                        .filter(|p| combat_ok(m, c, p, range))
                        .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                        .map(|p| p.uuid);
                tg.target_mob.is_some()
            }
        }
    }

    pub(super) fn can_continue(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            FoxGoal::Faceplant { left } => m.fox_flag(FOX_FACEPLANTED) && *left > 0,
            // У цели нет своего `canContinueToUse`: работает `canUse`.
            FoxGoal::Stalk => {
                !m.fox_flag(FOX_SLEEPING | FOX_CROUCHING | FOX_INTERESTED)
                    && !m.jump
                    && m.target.and_then(|t| c.prey(t)).is_some_and(|p| {
                        matches!(p.species, Some(Species::Chicken | Species::Rabbit))
                            && dist2(m.pos, p.pos) > 36.0
                    })
            }
            FoxGoal::Pounce => {
                m.target.is_some_and(|t| c.anyone(t).is_some())
                    && !m.fox_flag(FOX_FACEPLANTED)
                    && (m.vel[1] * m.vel[1] >= 0.05 || m.pitch.abs() >= 15.0 || !m.on_ground)
            }
            FoxGoal::Shelter { .. } => !m.nav.is_done(),
            FoxGoal::Sleep { wait } => can_sleep(wait, m, c),
            FoxGoal::Perch { looks, .. } => *looks > 0,
            FoxGoal::Hunt { tg, .. } => target_continue(tg, false, m, c),
        }
    }

    pub(super) fn start(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            FoxGoal::Faceplant { left } => *left = reduced(40),
            FoxGoal::Stalk => m.set_fox_flag(FOX_SITTING | FOX_FACEPLANTED, false),
            FoxGoal::Pounce => {
                m.jump = true;
                m.set_fox_flag(FOX_POUNCING, true);
                m.set_fox_flag(FOX_INTERESTED, false);
                if let Some(p) = m.target.and_then(|t| c.anyone(t)) {
                    m.look_ctl.set(p.eye(), 60.0, 30.0);
                    let d: [f64; 3] = std::array::from_fn(|i| p.pos[i] - m.pos[i]);
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if len > 1.0e-5 {
                        m.vel[0] += d[0] / len * 0.8;
                        m.vel[2] += d[2] / len * 0.8;
                    }
                    m.vel[1] += 0.9;
                }
                m.nav.stop();
            }
            FoxGoal::Shelter { to, .. } => {
                fox_clear(m);
                move_to(m, c, *to, 1, 1.25);
            }
            FoxGoal::Sleep { .. } => {
                m.set_fox_flag(FOX_SITTING | FOX_CROUCHING | FOX_INTERESTED, false);
                m.jump = false;
                m.set_fox_flag(FOX_SLEEPING, true);
                m.nav.stop();
                m.move_ctl.set_wanted(m.pos, 0.0);
            }
            FoxGoal::Perch { rel, time, looks } => {
                perch_look(rel, time, c);
                *looks = 2 + c.next_int(3);
                m.set_fox_flag(FOX_SITTING, true);
                m.nav.stop();
            }
            FoxGoal::Hunt { tg, .. } => {
                m.target = tg.target_mob;
                tg.unseen = 0;
            }
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            FoxGoal::Faceplant { .. } => m.set_fox_flag(FOX_FACEPLANTED, false),
            FoxGoal::Stalk => {
                let prey = m.target.and_then(|t| c.anyone(t));
                let ready = prey.filter(|p| path_clear(m, c, p.pos));
                m.set_fox_flag(FOX_INTERESTED | FOX_CROUCHING, ready.is_some());
                if let Some(p) = ready {
                    m.nav.stop();
                    m.look_ctl.set(p.eye(), 75.0, 40.0);
                }
            }
            FoxGoal::Pounce => {
                m.set_fox_flag(FOX_CROUCHING | FOX_INTERESTED | FOX_POUNCING, false);
                m.fox_crouch = 0;
            }
            FoxGoal::Shelter { .. } => {}
            FoxGoal::Sleep { wait } => {
                *wait = c.next_int(reduced(140));
                fox_clear(m);
            }
            FoxGoal::Perch { .. } => m.set_fox_flag(FOX_SITTING, false),
            FoxGoal::Hunt { tg, .. } => {
                m.target = None;
                tg.target_mob = None;
            }
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            FoxGoal::Faceplant { left } => *left -= 1,
            FoxGoal::Stalk => {
                let Some(p) = m.target.and_then(|t| c.anyone(t)) else {
                    return;
                };
                m.look_ctl.set(p.eye(), 75.0, 40.0);
                if dist2(m.pos, p.pos) <= 36.0 {
                    m.set_fox_flag(FOX_INTERESTED | FOX_CROUCHING, true);
                    m.nav.stop();
                } else {
                    move_to(m, c, p.pos, 1, 1.5);
                }
            }
            FoxGoal::Pounce => pounce_tick(m, c),
            FoxGoal::Shelter { .. } | FoxGoal::Sleep { .. } | FoxGoal::Hunt { .. } => {}
            FoxGoal::Perch { rel, time, looks } => {
                *time -= 1;
                if *time <= 0 {
                    *looks -= 1;
                    perch_look(rel, time, c);
                }
                let eye = m.eye();
                m.look_ctl
                    .set([m.pos[0] + rel[0], eye[1], m.pos[2] + rel[1]], 75.0, 40.0);
            }
        }
    }
}

/// `FoxPounceGoal.tick`: наклон тела по дуге, укус и снег.
fn pounce_tick(m: &mut Mob, c: &mut Ctx) {
    let prey = m.target.and_then(|t| c.anyone(t));
    if let Some(p) = prey {
        m.look_ctl.set(p.eye(), 60.0, 30.0);
    }
    if !m.fox_flag(FOX_FACEPLANTED) {
        if m.vel[1] * m.vel[1] < 0.03 && m.pitch != 0.0 {
            m.pitch += crate::wrap(-m.pitch) * 0.2;
        } else {
            let flat = (m.vel[0] * m.vel[0] + m.vel[2] * m.vel[2]).sqrt();
            let rise = m.vel[1] * if m.jump && m.vel[1] > 0.0 { 6.5 } else { 1.0 };
            let len = (flat * flat + rise * rise).sqrt();
            if len > 1.0e-5 {
                m.pitch = ((-rise).signum() * (flat / len).acos().to_degrees()) as f32;
            }
        }
    }
    if let Some(p) = prey.filter(|p| dist2(m.pos, p.pos) <= 4.0) {
        m.strike = Some(p.uuid);
    } else if m.pitch > 0.0
        && m.on_ground
        && m.vel[1] != 0.0
        && c.info(m.pos.map(|v| v.floor() as i32)).snow
    {
        m.pitch = 60.0;
        m.target = None;
        m.set_fox_flag(FOX_FACEPLANTED, true);
    }
}

/// `Fox.clearStates`.
pub(super) fn fox_clear(m: &mut Mob) {
    m.set_fox_flag(
        FOX_INTERESTED
            | FOX_CROUCHING
            | FOX_SITTING
            | FOX_SLEEPING
            | FOX_DEFENDING
            | FOX_FACEPLANTED,
        false,
    );
}

/// `PerchAndSearchGoal.resetLook`.
fn perch_look(rel: &mut [f64; 2], time: &mut i32, c: &mut Ctx) {
    let turn = std::f64::consts::TAU * c.next_double();
    *rel = [turn.cos(), turn.sin()];
    *time = reduced(80 + c.next_int(20));
}

/// `Fox.isPathClear`: три блока над шестью точками до цели.
fn path_clear(m: &Mob, c: &Ctx, to: [f64; 3]) -> bool {
    let (dx, dz) = (to[0] - m.pos[0], to[2] - m.pos[2]);
    (0..6).all(|i| {
        let part = f64::from(i) / 6.0;
        (1..4).all(|up| {
            c.info([
                (m.pos[0] + dx * part).floor() as i32,
                (m.pos[1] + f64::from(up)).floor() as i32,
                (m.pos[2] + dz * part).floor() as i32,
            ])
            .replaceable
        })
    })
}

/// `SleepGoal.canSleep`.
fn can_sleep(wait: &mut i32, m: &Mob, c: &Ctx) -> bool {
    if *wait > 0 {
        *wait -= 1;
        return false;
    }
    if !c.s.bright_outside || m.in_powder_snow {
        return false;
    }
    let head = [
        m.pos[0].floor() as i32,
        (m.pos[1] + m.size().1).floor() as i32,
        m.pos[2].floor() as i32,
    ];
    !c.info(head).sky && walk_value(m, c, head) >= 0.0 && !alerted(m, c)
}

/// `FoxBehaviorGoal.alertable`: рядом кто-то, кого стоит опасаться или съесть.
fn alerted(m: &Mob, c: &Ctx) -> bool {
    let (w, h) = m.size();
    let near = |p: &Prey| {
        let side = 12.0 + (w + p.body.width) / 2.0;
        dist2(m.pos, p.pos) <= 144.0
            && (p.pos[0] - m.pos[0]).abs() < side
            && (p.pos[2] - m.pos[2]).abs() < side
            && p.pos[1] + p.body.height > m.pos[1] - 6.0
            && p.pos[1] < m.pos[1] + h + 6.0
    };
    // Творческие, наблюдатели и крадущиеся не тревожат.
    if c.s.players.iter().any(|p| {
        near(p) && !p.sneaking && !c.s.untouchable.contains(&p.uuid) && !m.fox_trusts(p.uuid)
    }) {
        return true;
    }
    c.s.crowd.iter().any(|p| {
        p.species != Some(Species::Fox)
            && near(p)
            && !c
                .s
                .kin
                .iter()
                .any(|k| k.tamed && Some(k.species) == p.species && k.pos == p.pos)
    })
}

/// `FleeSunGoal.getHidePos`.
pub(super) fn hide_pos(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let b = m.pos.map(|v| v.floor() as i32);
    for _ in 0..10 {
        let p = [
            b[0] + c.next_int(20) - 10,
            b[1] + c.next_int(6) - 3,
            b[2] + c.next_int(20) - 10,
        ];
        if !c.info(p).sky && walk_value(m, c, p) < 0.0 {
            return Some([
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEN: u128 = 7;

    /// Плоская равнина: пол под `y = 64`, снег по колено, небо открыто.
    fn with(prey: &[Prey], sky: bool, run: impl FnOnce(&mut Ctx)) {
        let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let info = |p: [i32; 3]| CellInfo {
            sky,
            brightness: 0.7,
            snow: p[1] == 64,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: Some(&info),
            surface: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &[],
            untouchable: &[],
            grudges: &[],
            crowd: prey,
            rand: &mut || 0.0,
            prey,
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        run(&mut Ctx { w: &w, s: &mut s });
    }

    fn hen(x: f64) -> Prey {
        let mut hen = Mob::new(Species::Chicken, [x, 64.0, 0.5], HEN);
        hen.age = 0;
        Prey::of(&hen, PreyKind::Other)
    }

    fn fox() -> Mob {
        let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m
    }

    #[test]
    fn flags_are_the_client_ones() {
        // `Fox.FLAG_*`: бита 2 нет.
        assert_eq!(
            [
                FOX_SITTING,
                FOX_CROUCHING,
                FOX_INTERESTED,
                FOX_POUNCING,
                FOX_SLEEPING,
                FOX_FACEPLANTED,
                FOX_DEFENDING
            ],
            [1, 4, 8, 16, 32, 64, 128]
        );
    }

    #[test]
    fn stalks_crouches_and_pounces() {
        let mut m = fox();
        m.target = Some(HEN);
        let mut stalk = FoxGoal::Stalk;
        with(&[hen(10.5)], true, |c| {
            assert!(stalk.can_use(&mut m, c));
            stalk.start(&mut m, c);
            stalk.tick(&mut m, c);
        });
        assert!(!m.fox_flag(FOX_CROUCHING), "до курицы ещё 10 блоков");
        with(&[hen(5.5)], true, |c| {
            stalk.tick(&mut m, c);
            assert!(m.fox_flag(FOX_CROUCHING) && m.fox_flag(FOX_INTERESTED));
            assert!(!stalk.can_continue(&mut m, c));
            stalk.stop(&mut m, c);
            assert!(m.fox_flag(FOX_CROUCHING), "путь чист: остаётся в засаде");

            let mut pounce = FoxGoal::Pounce;
            assert!(!pounce.can_use(&mut m, c), "ещё не присела до конца");
            m.fox_crouch = FOX_CROUCHED;
            assert!(pounce.can_use(&mut m, c));
            pounce.start(&mut m, c);
            assert!(m.fox_flag(FOX_POUNCING));
            assert!((m.vel[0] - 0.8).abs() < 1e-9 && (m.vel[1] - 0.9).abs() < 1e-9);
        });
        // Промах: мордой в снег, цель забыта.
        with(&[hen(5.5)], true, |c| {
            let mut pounce = FoxGoal::Pounce;
            m.vel = [0.1, -0.5, 0.0];
            m.jump = false;
            pounce.tick(&mut m, c);
            assert!(m.fox_flag(FOX_FACEPLANTED) && m.target.is_none());
            assert_eq!(m.pitch, 60.0);
            assert!(!pounce.can_continue(&mut m, c));
        });
    }

    #[test]
    fn sleeps_by_day_under_a_roof_unless_disturbed() {
        let sleep = |prey: &[Prey], sky: bool| {
            let mut m = fox();
            let mut ok = false;
            with(prey, sky, |c| {
                ok = FoxGoal::Sleep { wait: 0 }.can_use(&mut m, c);
            });
            ok
        };
        assert!(sleep(&[], false));
        assert!(!sleep(&[], true), "под открытым небом");
        assert!(!sleep(&[hen(6.5)], false), "рядом курица");
        assert!(sleep(&[hen(20.5)], false), "курица далеко");
    }

    #[test]
    fn red_fox_hunts_land_prey_first_and_snow_fox_fish() {
        let mut cod = Mob::new(Species::Cod, [2.5, 64.0, 0.5], 9);
        cod.age = 0;
        let prey = [hen(5.5), Prey::of(&cod, PreyKind::Other)];
        for (variant, first) in [(crate::FOX_RED, HEN), (crate::FOX_SNOW, 9)] {
            let mut m = fox();
            m.fox_variant = variant;
            with(&prey, true, |c| {
                let mut hunt = FoxGoal::hunt(true);
                assert!(hunt.can_use(&mut m, c));
                hunt.start(&mut m, c);
            });
            assert_eq!(m.target, Some(first));
        }
    }
}
