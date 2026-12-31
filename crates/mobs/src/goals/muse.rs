//! Праздность мобов с «мозгом» (`Activity.IDLE`): взгляд на игрока, взгляд
//! по сторонам и `RunOne` из прогулки, шага к тому, на кого смотрит, и отдыха.

use super::*;
use crate::camel;

/// `LOOK_TARGET`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gaze {
    At(u128),
    Point([f64; 3]),
}

/// Доли занятий в `RunOne`. Нулевого в списке вида нет.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shares {
    /// `RandomStroll.stroll`.
    pub stroll: i32,
    /// `SetWalkTargetFromLookTarget`.
    pub follow: i32,
    /// `SetEntityLookTarget` на игрока.
    pub gaze: i32,
    /// `CamelAi.RandomSitting`.
    pub sit: i32,
    /// `DoNothing`.
    pub rest: i32,
}

/// Чем вид занят без дела.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Habits {
    pub speed: f64,
    pub shares: Shares,
    /// Сколько стоит `DoNothing`.
    pub idle: (i32, i32),
    /// `SetEntityLookTargetSometimes`: как часто смотрит на игрока.
    pub glance: Option<(i32, i32)>,
    /// `RandomLookAround`: раз в 150–250 тиков осматривается.
    pub around: bool,
    /// `RunOne` ждёт конца пути (`WALK_TARGET` отсутствует).
    pub patient: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Muse {
    pub habits: Habits,
    ticker: i32,
    gaze: Option<Gaze>,
    /// До какого тика держится взгляд (`LookAtTargetSink`).
    gaze_end: u32,
    /// `GAZE_COOLDOWN_TICKS`.
    around_at: u32,
    rest: u32,
    /// За кем идёт и куда проложен путь.
    after: Option<(u128, [f64; 3])>,
}

fn pick(c: &mut Ctx, (lo, hi): (i32, i32)) -> i32 {
    lo + c.next_int(hi - lo + 1)
}

/// `BlockPos.distManhattan` до точки.
fn steps_to(m: &Mob, to: [f64; 3]) -> i32 {
    (0..3)
        .map(|i| (to[i].floor() as i32 - m.pos[i].floor() as i32).abs())
        .sum()
}

#[chunkwake_units::own_unit]
impl Muse {
    pub fn new(habits: Habits) -> Self {
        Self {
            habits,
            ticker: 0,
            gaze: None,
            gaze_end: 0,
            around_at: 0,
            rest: 0,
            after: None,
        }
    }

    /// Ближайший видимый игрок в шести блоках.
    fn player(m: &Mob, c: &Ctx) -> Option<Prey> {
        c.s.players
            .iter()
            .filter(|p| dist2(p.pos, m.pos) <= 36.0 && c.sees(m, p))
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .copied()
    }

    fn gaze_at(&mut self, m: &Mob, c: &mut Ctx, at: Gaze) {
        self.gaze = Some(at);
        self.gaze_end = m.tick_count + pick(c, (45, 90)) as u32;
    }

    fn look(&mut self, m: &mut Mob, c: &mut Ctx) {
        let at = self.gaze.and_then(|g| match g {
            Gaze::At(who) => c.player(who).filter(|p| c.sees(m, p)).map(|p| p.eye()),
            Gaze::Point(p) => Some(p),
        });
        if let Some(at) = at.filter(|_| m.tick_count <= self.gaze_end) {
            m.look_ctl.look(at);
            return;
        }
        self.gaze = None;
        if let Some(every) = self.habits.glance
            && let Some(p) = Self::player(m, c)
        {
            // `Ticker.tickDownAndCheck`: считает, только пока игрок рядом.
            if self.ticker == 0 {
                self.ticker = pick(c, every) - 1;
            } else {
                self.ticker -= 1;
                if self.ticker == 0 {
                    self.gaze_at(m, c, Gaze::At(p.uuid));
                    return;
                }
            }
        }
        if self.habits.around && m.tick_count >= self.around_at {
            let yaw = (m.yaw + 60.0 * c.next_float() - 30.0).to_radians();
            let eye = m.eye();
            let to = [
                eye[0] - f64::from(yaw.sin()),
                eye[1],
                eye[2] + f64::from(yaw.cos()),
            ];
            self.gaze_at(m, c, Gaze::Point(to));
            self.around_at = m.tick_count + pick(c, (150, 250)) as u32;
        }
    }

    /// Идёт за тем, на кого смотрел: путь прокладывается заново, когда тот
    /// отошёл дальше двух блоков, а в трёх блоках от него моб встаёт.
    fn walk(&mut self, m: &mut Mob, c: &mut Ctx) {
        let Some((who, goal)) = self.after else {
            return;
        };
        let now = c.player(who).map(|p| p.pos);
        match now {
            Some(p) if !m.nav.is_done() && steps_to(m, p) > 3 => {
                if dist2(p, goal) > 4.0 {
                    move_to(m, c, p, 0, self.habits.speed);
                    self.after = Some((who, p));
                }
            }
            _ => {
                self.after = None;
                m.nav.stop();
            }
        }
    }

    /// `RunOne`: занятия перебираются в случайном порядке с учётом долей,
    /// начинается первое подходящее.
    fn choose(&mut self, m: &mut Mob, c: &mut Ctx) {
        let busy = !m.nav.is_done();
        if m.tick_count < self.rest || busy && self.habits.patient {
            return;
        }
        let s = self.habits.shares;
        let mut left = [s.stroll, s.follow, s.gaze, s.sit, s.rest];
        while let total @ 1.. = left.iter().sum::<i32>() {
            let mut at = c.next_int(total);
            let i = left
                .iter()
                .position(|&w| {
                    at -= w;
                    at < 0
                })
                .unwrap_or(0);
            left[i] = 0;
            let still = busy || m.camel_stays();
            match i {
                0 if !still => {
                    if let Some(to) = land_pos(m, c, 10, 7) {
                        move_to(m, c, to, 0, self.habits.speed);
                    }
                    return;
                }
                1 if !still => match self.gaze {
                    Some(Gaze::At(who)) => {
                        if let Some(p) = c.player(who).filter(|p| steps_to(m, p.pos) > 3) {
                            move_to(m, c, p.pos, 0, self.habits.speed);
                            self.after = Some((who, p.pos));
                        }
                        return;
                    }
                    // Точка в шаге от глаз: моб уже на месте.
                    Some(Gaze::Point(_)) => return,
                    None => {}
                },
                2 if self.gaze.is_none() => {
                    if let Some(p) = Self::player(m, c) {
                        self.gaze_at(m, c, Gaze::At(p.uuid));
                        return;
                    }
                }
                3 if camel::may_shift(m, c.w) => {
                    if m.camel_sits() || !m.panicking() {
                        m.camel_flip();
                    }
                    return;
                }
                4 => {
                    self.rest = m.tick_count + pick(c, self.habits.idle) as u32;
                    return;
                }
                _ => {}
            }
        }
    }

    /// Занятий нет: только взгляд, ходьбой ведает другая цель.
    fn only_looks(&self) -> bool {
        self.habits.shares == Shares::default()
    }

    pub(super) fn flags(&self) -> u8 {
        if self.only_looks() { LOOK } else { MOVE | LOOK }
    }

    pub(super) fn may(&self, m: &Mob) -> bool {
        // `CopperGolemAi`: взгляд на игрока не перекрывает транспорт.
        m.target.is_none() && !(m.species == Species::CopperGolem && m.transport_active())
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        self.look(m, c);
        self.walk(m, c);
        self.choose(m, c);
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        self.gaze = None;
        self.after = None;
        if !self.only_looks() {
            m.nav.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LevelView;

    /// Плоская равнина и игрок в четырёх блоках, если он нужен.
    fn run(m: &mut Mob, players: &[Prey], ticks: i64, mut each: impl FnMut(&Mob)) {
        let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut seed = 7u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 24)
        };
        for now in 0..ticks {
            let level = LevelView {
                now: 10_000 + now,
                ..LevelView::default()
            };
            let mut s = Senses {
                nautilus_targets: &[],
                level: &level,
                team: None,
                players,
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
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
            };
            crate::tick(m, &w, &mut s);
            each(m);
        }
    }

    fn camel() -> Mob {
        let mut m = Mob::new(Species::Camel, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.level_now = 10_000;
        m.camel_stand_now();
        m
    }

    #[test]
    fn camel_sits_down_and_does_not_walk_until_it_stands() {
        let mut m = camel();
        let (mut sat, mut stood, mut walked) = (0, 0, false);
        let mut last = (m.camel_sits(), m.pos);
        run(&mut m, &[], 12_000, |m| {
            if m.camel_sits() != last.0 {
                if m.camel_sits() {
                    sat += 1;
                } else {
                    stood += 1;
                }
                // Время смены позы — игровое: по нему клиент ведёт движение.
                assert_eq!(m.camel_last_pose_tick.abs(), m.level_now);
            }
            let step = (m.pos[0] - last.1[0]).hypot(m.pos[2] - last.1[2]);
            walked |= step > 0.05;
            if m.camel_sits() {
                assert!(step < 0.05, "лёжа уехал на {step}");
            }
            last = (m.camel_sits(), m.pos);
        });
        assert!(sat > 0 && stood > 0 && walked, "{sat} {stood} {walked}");
    }

    #[test]
    fn hit_camel_jumps_to_its_feet() {
        let mut m = camel();
        m.camel_last_pose_tick = -9_000;
        assert!(m.camel_stays());
        crate::hurt(
            &mut m,
            1.0,
            crate::Source::at([3.0, 64.0, 0.5], Some(7)),
            0.4,
        );
        assert!(!m.camel_stays());
        assert_eq!(m.camel_last_pose_tick, 10_000 - 53);
    }

    #[test]
    fn rider_going_forward_raises_the_camel() {
        let mut m = camel();
        m.camel_last_pose_tick = -9_000;
        m.ridden = true;
        run(&mut m, &[], 5, |_| {});
        assert!(m.camel_sits());
        m.rider_forward = true;
        run(&mut m, &[], 1, |_| {});
        assert!(!m.camel_sits() && m.camel_stays(), "встаёт 52 тика");
    }

    #[test]
    fn goat_glances_at_a_player_and_warden_never_does() {
        let player = Prey {
            uuid: 9,
            pos: [4.5, 64.0, 0.5],
            ..Prey::of(&camel(), PreyKind::Player)
        };
        let glances = |species| {
            let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
            m.on_ground = true;
            let mut seen = 0;
            run(&mut m, &[player], 2_000, |m| {
                let at = player.eye();
                seen += u32::from(m.look_ctl.wanted == at);
            });
            seen
        };
        assert!(glances(Species::Goat) > 45);
        assert_eq!(glances(Species::Warden), 0);
    }
}
