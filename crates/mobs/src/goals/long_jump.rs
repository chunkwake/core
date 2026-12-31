//! Поведения «мозга» лягушки, козы и аксолотля: дальний прыжок
//! (`LongJumpToRandomPos`, `LongJumpToPreferredBlock`, `LongJumpMidJump`),
//! кваканье (`Croak`) и поиск берега (`TryFindLand`, `TryFindLiquid`).

use super::*;
use crate::physics::any_collider;

/// Сколько точек прыжка проверяется за тик. Ваниль разбирает все сразу; двадцати
/// попыток по столько хватает на те же 405 (лягушка) и 1331 (коза).
const SPOTS_PER_TICK: usize = 68;

/// `MAX_JUMP_VELOCITY_MULTIPLIER` × `jump_strength` (0.42).
const MAX_JUMP: f32 = 3.571_428_8 * 0.42;

/// `PREPARE_JUMP_DURATION`.
const PREPARE: i32 = 40;

/// `LongJumpToRandomPos` вместе с `LongJumpMidJump`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LongJump {
    /// Тик, с которого можно прыгать (`LONG_JUMP_COOLDOWN_TICKS`).
    pub ready: Option<u32>,
    spots: Vec<([i32; 3], i32)>,
    /// `notPrefferedJumpCandidates`.
    spare: Vec<[i32; 3]>,
    /// `currentlyWantingPreferredOnes`.
    picky: bool,
    tries: i32,
    from: [f64; 3],
    /// Выбранный прыжок и его точка.
    leap: Option<([f64; 3], [f64; 3])>,
    prepared: i32,
    /// `LONG_JUMP_MID_JUMP`.
    aloft: bool,
}

/// Отсрочка, высота и ширина прыжка вида.
fn reach(species: Species) -> ((i32, i32), i32, i32) {
    match species {
        Species::Frog => ((100, 140), 2, 4),
        _ => ((600, 1200), 5, 5),
    }
}

fn rest(m: &Mob, c: &mut Ctx, share: i32) -> Option<u32> {
    let ((lo, hi), ..) = reach(m.species);
    let wait = (lo + c.next_int(hi - lo + 1)) / share;
    Some(m.tick_count.wrapping_add(wait as u32))
}

#[chunkwake_units::own_unit]
impl LongJump {
    pub(super) fn can_use(&mut self, m: &Mob, c: &mut Ctx) -> bool {
        let Some(ready) = self.ready else {
            self.ready = rest(m, c, 1);
            return false;
        };
        if m.tick_count < ready || crate::in_water(m, c.w) {
            return false;
        }
        let feet = path::cell(c.w, m.pos.map(|v| v.floor() as i32)).kind;
        if !m.on_ground || matches!(feet, path::PathType::Lava | path::PathType::StickyHoney) {
            self.ready = rest(m, c, 2);
            return false;
        }
        true
    }

    pub(super) fn start(&mut self, m: &Mob, c: &mut Ctx) {
        let (_, height, width) = reach(m.species);
        let feet = m.pos.map(|v| v.floor() as i32);
        self.leap = None;
        self.tries = 20;
        self.from = m.pos;
        self.aloft = false;
        self.spare.clear();
        self.spots.clear();
        for dx in -width..=width {
            for dy in -height..=height {
                for dz in -width..=width {
                    let weight = dx * dx + dy * dy + dz * dz;
                    if weight != 0 {
                        let p = [feet[0] + dx, feet[1] + dy, feet[2] + dz];
                        self.spots.push((p, weight));
                    }
                }
            }
        }
        self.picky = m.species == Species::Frog && c.next_float() < 0.5;
    }

    pub(super) fn can_continue(&self, m: &Mob, c: &Ctx) -> bool {
        if self.aloft {
            return !m.on_ground;
        }
        self.from == m.pos
            && self.tries > 0
            && !crate::in_water(m, c.w)
            && (self.leap.is_some() || !self.spots.is_empty())
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        if self.aloft {
            return;
        }
        let Some((leap, at)) = self.leap else {
            self.tries -= 1;
            self.pick(m, c);
            return;
        };
        m.look_ctl.look(at);
        self.prepared += 1;
        if self.prepared < PREPARE {
            return;
        }
        let len = leap.iter().map(|v| v * v).sum::<f64>().sqrt();
        let boost =
            c.s.jump_boost
                .map_or(0.0, |level| 0.1 * (f64::from(level) + 1.0));
        m.yaw = m.head_yaw;
        m.vel = leap.map(|v| v * (len + boost) / len);
        m.pose = crate::POSE_LONG_JUMPING;
        self.aloft = true;
        let sound = match m.species {
            Species::Frog => "minecraft:entity.frog.long_jump",
            _ if m.goat_screaming => "minecraft:entity.goat.screaming.long_jump",
            _ => "minecraft:entity.goat.long_jump",
        };
        m.out.push(Out::Sound(sound, 1.0));
    }

    pub(super) fn stop(&mut self, m: &mut Mob, c: &mut Ctx) {
        if !self.aloft {
            self.ready = rest(m, c, 2);
            return;
        }
        if m.on_ground {
            m.vel[0] *= f64::from(0.1f32);
            m.vel[2] *= f64::from(0.1f32);
            let sound = match m.species {
                Species::Frog => "minecraft:entity.frog.step",
                _ => "minecraft:entity.goat.step",
            };
            m.out.push(Out::Sound(sound, 2.0));
        }
        m.pose = crate::POSE_STANDING;
        self.aloft = false;
        self.ready = rest(m, c, 1);
    }

    /// `WeightedRandom.getRandomItem`: дальние точки вероятнее.
    fn draw(&mut self, c: &mut Ctx) -> Option<[i32; 3]> {
        let total: i32 = self.spots.iter().map(|s| s.1).sum();
        if total == 0 {
            return None;
        }
        let mut roll = c.next_int(total);
        let i = self.spots.iter().position(|s| {
            roll -= s.1;
            roll < 0
        })?;
        Some(self.spots.swap_remove(i).0)
    }

    /// `LongJumpToPreferredBlock.getJumpCandidate`.
    fn candidate(&mut self, c: &mut Ctx) -> Option<[i32; 3]> {
        while self.picky {
            let Some(p) = self.draw(c) else {
                return (!self.spare.is_empty()).then(|| self.spare.remove(0));
            };
            if path::cell(c.w, below(p)).has(path::Cell::FROG_PERCH) {
                return Some(p);
            }
            self.spare.push(p);
        }
        self.draw(c)
    }

    /// `pickCandidate`: прыгают только туда, куда не дойти пешком.
    fn pick(&mut self, m: &mut Mob, c: &mut Ctx) {
        let feet = m.pos.map(|v| v.floor() as i32);
        // Все пути — с одного места в одном мире: клетки разбираются один раз.
        let walk = crate::walker(m, c.w, c.s.difficulty, false);
        let mut known = path::Known::default();
        for _ in 0..SPOTS_PER_TICK {
            // Разборчивая лягушка без кувшинок рядом смотрит лишь одну точку.
            if self.spots.is_empty() {
                return;
            }
            let Some(p) = self.candidate(c) else {
                return;
            };
            if p[0] == feet[0] && p[2] == feet[2] || !landing(m, c, p) {
                continue;
            }
            let at = p.map(|v| f64::from(v) + 0.5);
            let Some(leap) = best_leap(m, c, at) else {
                continue;
            };
            let path = m.nav.create_path_known(c.w, &walk, p, 0, 8.0, &mut known);
            if path.is_none_or(|p| !p.reached) {
                self.leap = Some((leap, at));
                self.prepared = 0;
                return;
            }
        }
    }
}

fn below(p: [i32; 3]) -> [i32; 3] {
    [p[0], p[1] - 1, p[2]]
}

/// `LongJumpToRandomPos.defaultAcceptableLandingSpot`, а у лягушки
/// `FrogAi.isAcceptableLandingSpot`.
fn landing(m: &Mob, c: &Ctx, p: [i32; 3]) -> bool {
    let under = below(p);
    let walk = crate::walker(m, c.w, c.s.difficulty, false);
    let kind = path::type_static(c.w, &walk, p);
    let ground = path::cell(c.w, under);
    if m.species == Species::Frog {
        let wet = |q: [i32; 3]| (c.w.water)(q) || path::cell(c.w, q).kind == path::PathType::Lava;
        if wet(p) || wet(under) || wet([p[0], p[1] + 1, p[2]]) {
            return false;
        }
        let here = path::cell(c.w, p);
        if here.has(path::Cell::FROG_PERCH)
            || ground.has(path::Cell::FROG_PERCH)
            || kind == path::PathType::Trapdoor
            || here.has(path::Cell::AIR)
                && path::type_static(c.w, &walk, under) == path::PathType::Trapdoor
        {
            return true;
        }
    }
    // `isSolidRender`: полный куб.
    (c.w.shape)(under) == crate::FULL && ground.has(path::Cell::SOLID) && kind.malus() == 0.0
}

/// `calculateOptimalJumpVector`: углы 65–80° в случайном порядке.
fn best_leap(m: &Mob, c: &mut Ctx, at: [f64; 3]) -> Option<[f64; 3]> {
    let mut angles = [65, 70, 75, 80];
    for i in (1..angles.len()).rev() {
        angles.swap(i, c.next_int(i as i32 + 1) as usize);
    }
    angles.into_iter().find_map(|a| leap_at(m, c.w, at, a))
}

/// `LongJumpUtil.calculateJumpVectorForAngle` с проверкой столкновений.
pub(super) fn leap_at(m: &Mob, w: &World, at: [f64; 3], angle: i32) -> Option<[f64; 3]> {
    leap_within(m, Some(w), at, angle, f64::from(MAX_JUMP))
}

/// То же с пределом скорости `max`; с `w` проверяет, свободен ли путь.
pub(super) fn leap_within(
    m: &Mob,
    w: Option<&World>,
    at: [f64; 3],
    angle: i32,
    max: f64,
) -> Option<[f64; 3]> {
    let (dx, dz) = (at[0] - m.pos[0], at[2] - m.pos[2]);
    let flat = dx.hypot(dz).max(1.0e-9);
    // Целит на полблока ближе середины клетки.
    let d = [dx - dx / flat * 0.5, at[1] - m.pos[1], dz - dz / flat * 0.5];
    let angle = f64::from(angle as f32 * std::f32::consts::PI / 180.0);
    let (sin, cos) = angle.sin_cos();
    let course = d[2].atan2(d[0]);
    let r2 = d[0] * d[0] + d[2] * d[2];
    let r = r2.sqrt();
    let g = m.attr("minecraft:gravity", crate::GRAVITY);
    let v2 = r2 * g / (r * (2.0 * angle).sin() - 2.0 * d[1] * cos * cos);
    if v2.is_nan() || v2 < 0.0 {
        return None;
    }
    let v = v2.sqrt();
    if v > max {
        return None;
    }
    let (ahead, up) = (v * cos, v * sin);
    let speed = [ahead * course.cos(), up, ahead * course.sin()].map(|v| v * f64::from(0.95f32));
    let Some(w) = w else {
        return Some(speed);
    };
    let steps = ((r / ahead).ceil() as i32) * 2;
    let (width, height) = m.size();
    let part = width.min(height);
    let clear = |p: [f64; 3]| {
        let lo = [p[0] - width / 2.0, p[1], p[2] - width / 2.0];
        let hi = [p[0] + width / 2.0, p[1] + height, p[2] + width / 2.0];
        !any_collider(lo, hi, w)
    };
    let mut prev: Option<[f64; 3]> = None;
    let mut ri = 0.0;
    for _ in 0..steps - 1 {
        ri += r / f64::from(steps);
        let yi = sin / cos * ri - ri * ri * g / (2.0 * v2 * cos * cos);
        let next = [
            m.pos[0] + ri * course.cos(),
            m.pos[1] + yi,
            m.pos[2] + ri * course.sin(),
        ];
        // `isClearTransition`.
        if let Some(prev) = prev {
            let way: [f64; 3] = std::array::from_fn(|i| next[i] - prev[i]);
            let len = way.iter().map(|v| v * v).sum::<f64>().sqrt();
            let checks = (len / part).ceil() as i32;
            let mut p = prev;
            for i in 0..checks {
                p = if i == checks - 1 {
                    next
                } else {
                    std::array::from_fn(|k| p[k] + way[k] / len * part * f64::from(0.9f32))
                };
                if !clear(p) {
                    return None;
                }
            }
        }
        prev = Some(next);
    }
    Some(speed)
}

/// `TryFindLand` (лягушка из воды) и `TryFindLiquid` (аксолотль с суши).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shore {
    next: u32,
    to: [f64; 3],
}

#[chunkwake_units::own_unit]
impl Shore {
    pub(super) fn can_use(&mut self, m: &Mob, c: &mut Ctx) -> bool {
        let feet = m.pos.map(|v| v.floor() as i32);
        let wet = (c.w.water)(feet);
        let land = m.species == Species::Frog;
        if wet != land || !m.nav.is_done() || m.tick_count < self.next {
            return false;
        }
        let range: i32 = if land { 8 } else { 6 };
        self.next = m.tick_count + if land { 60 } else { 40 };
        let good = |p: [i32; 3]| {
            if land {
                let sturdy = (c.w.shape)(below(p)).iter().any(|b| {
                    b[4] >= 1.0 && b[0] <= 0.0 && b[2] <= 0.0 && b[3] >= 1.0 && b[5] >= 1.0
                });
                !(c.w.water)(p) && (c.w.shape)(p).is_empty() && sturdy
            } else {
                let up = [p[0], p[1] + 1, p[2]];
                (c.w.water)(p) && path::cell(c.w, up).has(path::Cell::AIR)
            }
        };
        // Обход по манхэттенскому расстоянию: ближняя годная клетка — ответ.
        for far in 1..=range * 3 {
            for dy in -range..=range {
                for dx in -range..=range {
                    let left = far - dy.abs() - dx.abs();
                    if !(0..=range).contains(&left) || dx == 0 && left == 0 {
                        continue;
                    }
                    for dz in [left, -left] {
                        let p = [feet[0] + dx, feet[1] + dy, feet[2] + dz];
                        if good(p) {
                            self.to = [
                                f64::from(p[0]) + 0.5,
                                f64::from(p[1]),
                                f64::from(p[2]) + 0.5,
                            ];
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub(super) fn start(&self, m: &mut Mob, c: &mut Ctx) {
        let (reach, speed) = if m.species == Species::Frog {
            (1, 1.5)
        } else {
            (0, f64::from(0.15f32))
        };
        move_to(m, c, self.to, reach, speed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FULL;

    const LILY: path::Cell = path::Cell {
        kind: path::PathType::Trapdoor,
        flags: path::Cell::FROG_PERCH,
    };

    type Cells<'c> = &'c dyn Fn([i32; 3]) -> bool;

    /// Мир по функции «твёрдый ли блок», вода — по своей.
    fn run(
        m: &mut Mob,
        (solid, water): (Cells<'_>, Cells<'_>),
        lily: Option<[i32; 3]>,
        prey: &[Prey],
        ticks: usize,
        each: &mut dyn FnMut(&mut Mob),
    ) {
        let shape = |p: [i32; 3]| if solid(p) { FULL } else { &[][..] };
        let cell = |p: [i32; 3]| {
            if lily == Some(p) {
                LILY
            } else if solid(p) {
                path::Cell {
                    kind: path::PathType::Blocked,
                    flags: path::Cell::SOLID,
                }
            } else if water(p) {
                path::Cell {
                    kind: path::PathType::Water,
                    flags: path::Cell::LAND,
                }
            } else {
                path::Cell::AIR_CELL
            }
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            surface: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..ticks {
            let mut s = Senses {
                nautilus_targets: &[],
                level: &crate::PLAIN_LEVEL,
                team: None,
                players: &[],
                untouchable: &[],
                grudges: &[],
                crowd: &[],
                rand: &mut rnd,
                prey,
                tempters: &[],
                kin: &[],
                sight: &sight,
                difficulty: 2,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
                items: &[],
                trusted_hurts: &[],
            };
            crate::tick(m, &w, &mut s);
            each(m);
        }
    }

    fn slime(pos: [f64; 3]) -> Prey {
        Prey {
            kind: PreyKind::Other,
            uuid: 77,
            pos,
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        }
    }

    const FLAT: fn([i32; 3]) -> bool = |p| p[1] < 64;
    const DRY: fn([i32; 3]) -> bool = |_| false;

    /// Лягушка доходит до слизня по прямой, не наматывая круги, хватает его
    /// языком и через шесть тиков съедает.
    #[test]
    fn frog_walks_up_and_eats_a_slime() {
        let mut m = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let (mut way, mut last) = (0.0, m.pos);
        let (mut caught, mut struck, mut now) = (None, None, 0);
        run(
            &mut m,
            (&FLAT, &DRY),
            None,
            &[slime([5.5, 64.0, 0.5])],
            100,
            &mut |m| {
                now += 1;
                if struck.is_none() {
                    way += (m.pos[0] - last[0]).hypot(m.pos[2] - last[2]);
                }
                last = m.pos;
                if m.out.drain(..).any(|o| matches!(o, Out::FrogCatch(77))) {
                    caught.get_or_insert(now);
                }
                if m.strike.take() == Some(77) {
                    struck.get_or_insert(now);
                }
            },
        );
        let caught = caught.expect("не дотянулась языком");
        assert_eq!(struck, Some(caught + 7), "съедает через шесть тиков");
        // До 1.75 блока от цели — чуть больше трёх блоков пути.
        assert!((3.0..4.2).contains(&way), "путь {way}");
    }

    /// Скорость на суше: ход 0.1 при трении 0.546 — 0.022 блока за тик.
    #[test]
    fn frog_walks_as_slowly_as_vanilla() {
        let mut m = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.goals = Selector::default();
        m.yaw = -90.0;
        let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        let walk = crate::walker(&m, &w, 2, false);
        let found = m.nav.path_to(&w, &walk, [12.5, 64.0, 0.5], 0, 16.0);
        assert!(m.nav.move_to(&w, &walk, found, 1.0));
        run(&mut m, (&FLAT, &DRY), None, &[], 100, &mut |_| {});
        assert!((m.pos[0] - 0.5 - 2.18).abs() < 0.1, "{:?}", m.pos);
    }

    /// `calculateJumpVectorForAngle`: без трения лягушка приземляется в
    /// выбранной клетке, а слишком дальняя ей не по силам.
    #[test]
    fn long_jump_lands_in_the_chosen_cell() {
        let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        for angle in [65, 70, 75, 80] {
            let mut m = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
            m.on_ground = true;
            let leap = leap_at(&m, &w, [4.5, 64.5, 2.5], angle).expect("прыжок по силам");
            m.vel = leap;
            m.pose = crate::POSE_LONG_JUMPING;
            for _ in 0..80 {
                crate::travel(&mut m, 0.0, &w);
                if m.on_ground {
                    break;
                }
            }
            assert!(m.on_ground);
            let miss = (m.pos[0] - 4.5).hypot(m.pos[2] - 2.5);
            assert!(miss < 0.95, "{angle}: {:?}", m.pos);
        }
        let m = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
        assert_eq!(leap_at(&m, &w, [40.5, 64.5, 0.5], 65), None);
    }

    /// Через ров лягушка прыгает на кувшинку, а на ровном месте, куда можно
    /// дойти, не прыгает вовсе.
    #[test]
    fn frog_leaps_only_where_it_cannot_walk() {
        let jumps = |solid: &dyn Fn([i32; 3]) -> bool, lily| {
            let mut m = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
            m.on_ground = true;
            let mut sounds = 0;
            run(&mut m, (solid, &DRY), lily, &[], 1500, &mut |m| {
                sounds += m
                    .out
                    .drain(..)
                    .filter(|o| matches!(o, Out::Sound("minecraft:entity.frog.long_jump", _)))
                    .count();
            });
            (sounds, m.pos)
        };
        assert_eq!(jumps(&FLAT, None).0, 0);
        // Островок 3×3 над пропастью и второй такой же через два блока.
        let isles = |p: [i32; 3]| {
            p[1] < 64 && p[1] > 60 && (0..3).contains(&p[2].rem_euclid(5)) && (0..3).contains(&p[0])
        };
        assert!(jumps(&isles, None).0 > 0, "не прыгнула через пропасть");
    }

    /// Из пруда лягушка выбирается на берег (`TryFindLand`).
    #[test]
    fn frog_leaves_the_water() {
        let bank = |p: [i32; 3]| p[1] < 60 || p[1] < 64 && p[0] >= 4;
        let pond = |p: [i32; 3]| (60..64).contains(&p[1]) && p[0] < 4;
        let mut m = Mob::new(Species::Frog, [0.5, 62.0, 0.5], 1);
        let mut dry = false;
        run(&mut m, (&bank, &pond), None, &[], 1200, &mut |m| {
            dry |= m.on_ground && m.pos[1] >= 64.0;
        });
        assert!(dry, "осталась в воде: {:?}", m.pos);
    }

    /// Кваканье: поза держится 60 тиков и сменяется обычной.
    #[test]
    fn frog_croaks_for_three_seconds() {
        let mut m = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let (mut left, mut spans) = (0, Vec::new());
        run(&mut m, (&FLAT, &DRY), None, &[], 600, &mut |m| {
            if m.pose == crate::POSE_CROAKING {
                left += 1;
            } else if left > 0 {
                spans.push(left);
                left = 0;
            }
        });
        // Прыжок может прервать кваканье раньше срока.
        assert!(spans.contains(&60), "{spans:?}");
    }
}
