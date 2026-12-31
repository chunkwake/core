//! Походы к особым местам: зомби топчут черепашьи яйца и обходят ночью
//! деревню, лиса по ней гуляет.

use super::*;

/// `MoveThroughVillageGoal.visited`: столько точек моб помнит.
const REMEMBERED: usize = 15;

#[derive(Clone, Debug, PartialEq)]
pub enum Visit {
    /// `Zombie.ZombieAttackTurtleEggGoal` (`RemoveBlockGoal`).
    Eggs {
        wait: i32,
        egg: [i32; 3],
        tries: i32,
        stay: i32,
        /// Дошёл до яйца и сколько тиков его топчет.
        reached: bool,
        since: i32,
    },
    /// `MoveThroughVillageGoal(1.0, true, 4)`: от одной точки деревни к другой.
    Points {
        poi: [i32; 3],
        visited: Vec<[i32; 3]>,
    },
    /// `FoxStrollThroughVillageGoal(32, 200)`.
    Stroll { to: [i32; 3] },
}

#[chunkwake_units::own_unit]
impl Visit {
    pub fn eggs() -> Self {
        Self::Eggs {
            wait: 1,
            egg: [0; 3],
            tries: 0,
            stay: 0,
            reached: false,
            since: 0,
        }
    }

    pub fn points() -> Self {
        Self::Points {
            poi: [0; 3],
            visited: Vec::new(),
        }
    }

    pub(super) fn flags(&self) -> u8 {
        match self {
            Visit::Eggs { .. } => MOVE | JUMP,
            Visit::Points { .. } | Visit::Stroll { .. } => MOVE,
        }
    }

    /// `MoveToBlockGoal` требует каждого тика.
    pub(super) fn every_tick(&self) -> bool {
        matches!(self, Visit::Eggs { .. })
    }

    pub(super) fn key(&self) -> &'static str {
        match self {
            Visit::Eggs { .. } => "zombie_attack_turtle_egg",
            Visit::Points { .. } => "move_through_village",
            Visit::Stroll { .. } => "fox_stroll_through_village",
        }
    }

    pub(super) fn can_use(&mut self, m: &mut Mob, c: &mut Ctx) -> bool {
        match self {
            Visit::Eggs { wait, egg, .. } => {
                if !c.s.mob_griefing {
                    return false;
                }
                if *wait > 0 {
                    *wait -= 1;
                    // Ищет сервер: у него есть отметки секций с яйцами.
                    m.egg_ask = *wait == 0;
                    return false;
                }
                if let Some(at) = m.egg_spot.take() {
                    *wait = reduced(20);
                    *egg = at;
                    return true;
                }
                *wait = reduced(200 + c.next_int(200));
                false
            }
            Visit::Points { poi, visited } => {
                if visited.len() > REMEMBERED {
                    visited.remove(0);
                }
                let level = c.s.level;
                let at = m.pos.map(|v| v.floor() as i32);
                if c.s.bright_outside || level.sections_to_village(at.map(|v| v >> 4)) > 6 {
                    return false;
                }
                let find = |p: [i32; 3]| {
                    let near = |q: &&[i32; 3]| cell_dist2(**q, p) <= 100 && !visited.contains(*q);
                    level.village_points.iter().find(near).copied()
                };
                let spot = best_land(m, c, |p| {
                    if level.sections_to_village(p.map(|v| v >> 4)) > 1 {
                        return None;
                    }
                    find(p).map(|q| -cell_dist2(q, at))
                });
                let Some(found) = spot.and_then(|p| find(p.map(|v| v.floor() as i32))) else {
                    return false;
                };
                *poi = found;
                true
            }
            Visit::Stroll { to } => {
                if m.ridden || c.s.bright_outside || c.next_int(reduced(200)) != 0 {
                    return false;
                }
                let level = c.s.level;
                let home = |p: [i32; 3]| level.sections_to_village(p.map(|v| v >> 4));
                if home(m.pos.map(|v| v.floor() as i32)) > 6 || !strolls(m) {
                    return false;
                }
                let Some(p) = best_land(m, c, |p| Some(-home(p))) else {
                    return false;
                };
                *to = p.map(|v| v.floor() as i32);
                true
            }
        }
    }

    pub(super) fn can_continue(&mut self, m: &Mob, c: &Ctx) -> bool {
        match self {
            Visit::Eggs {
                egg, tries, stay, ..
            } => (-*stay..=1200).contains(tries) && egg_open(c, *egg),
            Visit::Points { poi, .. } => !m.nav.is_done() && !near(m, *poi, m.size().0 + 4.0),
            Visit::Stroll { to } => {
                strolls(m)
                    && !m.nav.is_done()
                    && m.nav.path.as_ref().is_some_and(|p| p.target == *to)
            }
        }
    }

    pub(super) fn start(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            Visit::Eggs {
                egg,
                tries,
                stay,
                since,
                ..
            } => {
                move_to(m, c, above(*egg), 1, 1.0);
                *tries = 0;
                let most = c.next_int(1200) + 1200;
                *stay = c.next_int(most) + 1200;
                *since = 0;
            }
            Visit::Points { poi, .. } => {
                let to = poi.map(f64::from);
                if !move_to(m, c, to, 0, 1.0) {
                    let to = [to[0] + 0.5, to[1], to[2] + 0.5];
                    if let Some(p) = pos_towards(m, c, 10, 7, to, std::f64::consts::FRAC_PI_2) {
                        move_to(m, c, p, 0, 1.0);
                    }
                }
            }
            Visit::Stroll { .. } => fox::fox_clear(m),
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        if let Visit::Points { poi, visited } = self
            && (m.nav.is_done() || near(m, *poi, 4.0))
        {
            visited.push(*poi);
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        match self {
            Visit::Eggs {
                egg,
                tries,
                reached,
                since,
                ..
            } => {
                *reached = near(m, [egg[0], egg[1] + 1, egg[2]], 1.14);
                if *reached {
                    *tries -= 1;
                } else {
                    *tries += 1;
                    if *tries % 40 == 0 {
                        move_to(m, c, above(*egg), 1, 1.0);
                    }
                }
                let Some(at) = under_feet(m, c).filter(|_| *reached) else {
                    return;
                };
                if *since > 0 {
                    m.vel[1] = 0.3;
                    m.out.push(Out::EggCrumbs(at));
                }
                if *since % 2 == 0 {
                    m.vel[1] = -0.3;
                    if *since % 6 == 0 {
                        m.out.push(Out::EggCrack(*egg));
                    }
                }
                if *since > 60 {
                    m.out.push(Out::EggGone(at));
                }
                *since += 1;
            }
            Visit::Points { .. } => {}
            // Дальняя цель: десять блоков в её сторону, и поход окончен.
            Visit::Stroll { to } => {
                if !m.nav.is_done() || near(m, *to, 10.0) {
                    return;
                }
                let d = [
                    f64::from(to[0]) + 0.5 - m.pos[0],
                    f64::from(to[1]) - m.pos[1],
                    f64::from(to[2]) + 0.5 - m.pos[2],
                ];
                let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
                let mut p: [i32; 3] =
                    std::array::from_fn(|i| (m.pos[i] + d[i] / len * 10.0).floor() as i32);
                p[1] = surface(c, p, m.pos[1].floor() as i32);
                if !move_to(m, c, p.map(f64::from), 1, 1.0) {
                    let b = m.pos.map(|v| v.floor() as i32);
                    let mut p = [b[0] - 8 + c.next_int(16), b[1], b[2] - 8 + c.next_int(16)];
                    p[1] = surface(c, p, b[1]);
                    move_to(m, c, p.map(f64::from), 1, 1.0);
                }
            }
        }
    }
}

/// `getHeightmapPos` рядом с высотой `y`: верх ближайшей опоры.
fn surface(c: &Ctx, p: [i32; 3], y: i32) -> i32 {
    (y - 8..=y + 8)
        .rev()
        .find(|&y| !(c.w.shape)([p[0], y - 1, p[2]]).is_empty())
        .unwrap_or(y)
}

fn cell_dist2(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|i| (a[i] - b[i]).pow(2)).sum()
}

/// `BlockPos.closerToCenterThan`.
fn near(m: &Mob, p: [i32; 3], range: f64) -> bool {
    dist2(m.pos, p.map(|v| f64::from(v) + 0.5)) < range * range
}

fn above(p: [i32; 3]) -> [f64; 3] {
    [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]) + 1.0,
        f64::from(p[2]) + 0.5,
    ]
}

/// `RemoveBlockGoal.isValidTarget`: яйцо под двумя блоками воздуха.
fn egg_open(c: &Ctx, p: [i32; 3]) -> bool {
    c.info(p).turtle_egg && (1..3).all(|dy| c.info([p[0], p[1] + dy, p[2]]).air)
}

/// `RemoveBlockGoal.getPosWithBlock`: яйцо в клетке моба или вплотную к ней.
fn under_feet(m: &Mob, c: &Ctx) -> Option<[i32; 3]> {
    let b = m.pos.map(|v| v.floor() as i32);
    [
        [0, 0, 0],
        [0, -1, 0],
        [-1, 0, 0],
        [1, 0, 0],
        [0, 0, -1],
        [0, 0, 1],
        [0, -2, 0],
    ]
    .into_iter()
    .map(|d| std::array::from_fn(|i| b[i] + d[i]))
    .find(|&p| c.info(p).turtle_egg)
}

/// `FoxStrollThroughVillageGoal.canFoxMove`.
fn strolls(m: &Mob) -> bool {
    !m.fox_flag(crate::FOX_SLEEPING | crate::FOX_SITTING | crate::FOX_DEFENDING)
        && m.target.is_none()
}

/// `LandRandomPos.getPos(mob, 15, 7, оценка)`: лучшая из десяти точек.
fn best_land(m: &Mob, c: &mut Ctx, score: impl Fn([i32; 3]) -> Option<i32>) -> Option<[f64; 3]> {
    let mut best: Option<(i32, [i32; 3])> = None;
    for _ in 0..10 {
        let d = random_dir(c, 15, 7);
        if let Some(p) = land_cell(m, c, 15.0, d)
            && let Some(s) = score(p)
            && best.is_none_or(|(b, _)| s > b)
        {
            best = Some((s, p));
        }
    }
    best.map(|(_, p)| {
        [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]),
            f64::from(p[2]) + 0.5,
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LevelView;

    fn with(egg: Option<[i32; 3]>, level: &LevelView, run: impl FnOnce(&mut Ctx)) {
        let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let info = |p: [i32; 3]| CellInfo {
            turtle_egg: egg == Some(p),
            air: p[1] >= 64 && egg != Some(p),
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
        let mut seed = 1u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 24)
        };
        let mut s = Senses {
            nautilus_targets: &[],
            level,
            team: None,
            players: &[],
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            rand: &mut rand,
            prey: &[],
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: true,
            jump_boost: None,
        };
        run(&mut Ctx { w: &w, s: &mut s });
    }

    #[test]
    fn zombie_tramples_turtle_eggs_for_sixty_ticks() {
        let egg = [0, 64, 0];
        // Стоит на яйце: центр клетки над ним ближе 1,14 блока.
        let mut m = Mob::new(Species::Zombie, [0.5, 64.5, 0.5], 1);
        let mut g = Visit::eggs();
        with(Some(egg), &crate::PLAIN_LEVEL, |c| {
            assert!(!g.can_use(&mut m, c));
            assert!(std::mem::take(&mut m.egg_ask), "просит сервер поискать");
            m.egg_spot = Some(egg);
            assert!(g.can_use(&mut m, c));
            g.start(&mut m, c);
            for _ in 0..61 {
                assert!(g.can_continue(&m, c));
                g.tick(&mut m, c);
            }
            assert!(!m.out.contains(&Out::EggGone(egg)));
            g.tick(&mut m, c);
        });
        assert!(m.out.contains(&Out::EggGone(egg)));
        // Треск каждые шесть тиков: 0, 6, …, 60.
        let cracks = m.out.iter().filter(|o| **o == Out::EggCrack(egg));
        assert_eq!(cracks.count(), 11);
        with(None, &crate::PLAIN_LEVEL, |c| {
            assert!(!g.can_continue(&m, c), "яйца больше нет");
        });
    }

    #[test]
    fn zombie_walks_the_village_points_at_night() {
        let level = LevelView {
            village_sections: vec![[0, 4, 0]],
            village_points: vec![[3, 64, 3]],
            ..LevelView::default()
        };
        let mut m = Mob::new(Species::Zombie, [8.5, 64.0, 8.5], 1);
        let mut g = Visit::points();
        with(None, &level, |c| {
            // Десять случайных точек могут и не попасть: цель пробует снова.
            assert!((0..20).any(|_| g.can_use(&mut m, c)));
            assert!(matches!(
                &g,
                Visit::Points {
                    poi: [3, 64, 3],
                    ..
                }
            ));
            g.stop(&mut m);
            assert!((0..20).all(|_| !g.can_use(&mut m, c)), "точка уже пройдена");
        });
        let mut far = Mob::new(Species::Zombie, [400.5, 64.0, 8.5], 2);
        with(None, &level, |c| {
            assert!(!Visit::points().can_use(&mut far, c), "деревня далеко");
        });
    }
}
