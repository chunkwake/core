//! Мобы с «мозгом», которые дерутся: бриз (`BreezeAi`), хоглин (`HoglinAi`),
//! зоглин, жестокий пиглин и крикинг. Здесь их стрельба, прыжки, скольжение,
//! праздная ходьба.

use super::long_jump::leap_within;
use super::*;
use crate::{
    POSE_INHALING, POSE_LONG_JUMPING, POSE_SHOOTING, POSE_SLIDING, POSE_STANDING, in_water,
};

/// Память с сроком `ttl`, записанная на тике `now`, видна ещё `ttl` тиков.
fn until(now: u32, ttl: u32) -> u32 {
    now + ttl + 1
}

/// `RunOne` праздной ходьбы: прогулка (2), шаг к тому, на кого смотрит (2),
/// постоять (1). Пока моб идёт, из трёх может начаться только стояние.
#[derive(Clone, Debug, PartialEq)]
pub struct Roam {
    pub speed: f64,
    /// Сколько стоять (`DoNothing`).
    pub idle: (i32, i32),
    rest: u32,
}

#[chunkwake_units::own_unit]
impl Roam {
    pub fn new(speed: f64, idle: (i32, i32)) -> Self {
        Self {
            speed,
            idle,
            rest: 0,
        }
    }

    fn wait(&mut self, now: u32, c: &mut Ctx) {
        let (lo, hi) = self.idle;
        self.rest = now + (lo + c.next_int(hi - lo + 1)) as u32;
    }

    /// Куда пойти сейчас; `None` — стоять.
    fn choose(&mut self, m: &Mob, c: &mut Ctx, follows: bool) -> Option<[f64; 3]> {
        if m.tick_count < self.rest {
            return None;
        }
        if !m.nav.is_done() {
            self.wait(m.tick_count, c);
            return None;
        }
        match c.next_int(if follows { 5 } else { 3 }) {
            0 => {
                self.wait(m.tick_count, c);
                None
            }
            3 | 4 => {
                let near =
                    c.s.crowd
                        .iter()
                        .chain(c.s.players)
                        .filter(|p| p.uuid != m.uuid && dist2(p.pos, m.pos) <= 64.0)
                        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))?;
                // `closeEnough` 3: вплотную незачем.
                (dist2(near.pos, m.pos) > 9.0).then_some(near.pos)
            }
            // `RandomStroll.fly`.
            _ if m.species == Species::Allay => crate::ghast::air_pos(m, c, 10, 7, -2),
            _ => land_pos(m, c, 10, 7),
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        if let Some(to) = self.choose(m, c, true) {
            move_to(m, c, to, 1, self.speed);
        }
    }
}

/// Дальний прыжок бриза (`LongJump`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hop {
    to: [f64; 3],
    /// Тик, когда вдох закончен.
    ready: u32,
    end: u32,
    aloft: bool,
    /// `BREEZE_LEAVING_WATER`.
    leaving_water: bool,
}

/// Выстрел (`Shoot`): вдох, заряд и отдача.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shot {
    ready: u32,
    end: u32,
    fired: bool,
}

/// `BreezeAi`: выстрел, прыжок, скольжение и праздность.
#[derive(Clone, Debug, PartialEq)]
pub struct Breeze {
    /// До какого тика живёт `BREEZE_SHOOT`.
    wants_shot: u32,
    shot_ready: u32,
    hop_ready: u32,
    shot: Option<Shot>,
    hop: Option<Hop>,
    /// Скользит, самое позднее до этого тика (`SlideToTargetSink`).
    slide: Option<u32>,
    roam: Roam,
}

impl Default for Breeze {
    fn default() -> Self {
        Self {
            wants_shot: 0,
            shot_ready: 0,
            hop_ready: 0,
            shot: None,
            hop: None,
            slide: None,
            roam: Roam::new(0.6, (20, 100)),
        }
    }
}

/// `Entity.lookAt(EYES, to)`: тело и голова сразу.
fn face(m: &mut Mob, to: [f64; 3]) {
    let eye = m.eye();
    let d: [f64; 3] = std::array::from_fn(|i| to[i] - eye[i]);
    let flat = d[0].hypot(d[2]);
    m.pitch = crate::wrap(-(d[1].atan2(flat).to_degrees()) as f32);
    m.yaw = crate::wrap(d[2].atan2(d[0]).to_degrees() as f32 - 90.0);
    m.head_yaw = m.yaw;
}

/// `BreezeUtil.randomPointBehindTarget`: 4–8 блоков за спиной цели.
fn behind(p: &Prey, c: &mut Ctx) -> [f64; 3] {
    let gauss = (-2.0 * (1.0 - c.next_double()).ln()).sqrt()
        * (std::f64::consts::TAU * c.next_double()).cos();
    let turn = (f64::from(p.body.yaw) + 180.0 + gauss * 45.0).to_radians();
    let r = 4.0 + 4.0 * c.next_double();
    [
        p.pos[0] - turn.sin() * r,
        p.pos[1],
        p.pos[2] + turn.cos() * r,
    ]
}

/// `BreezeUtil.hasLineOfSight`: от ног до точки не дальше 50 блоков.
fn open_way(m: &Mob, c: &Ctx, to: [f64; 3]) -> bool {
    dist2(m.pos, to) <= 2500.0 && (c.s.sight)(m.pos, to)
}

/// `LongJump.snapToSurface`: поверхность не дальше 10 блоков вниз или вверх.
fn snap_to_surface(w: &World, at: [f64; 3]) -> Option<[i32; 3]> {
    let (x, z) = (at[0].floor() as i32, at[2].floor() as i32);
    let y0 = at[1].floor() as i32;
    let inside = |b: &&[f64; 6]| {
        let (fx, fz) = (at[0] - f64::from(x), at[2] - f64::from(z));
        (b[0]..=b[3]).contains(&fx) && (b[2]..=b[5]).contains(&fz)
    };
    let down = (y0 - 10..=y0).rev().find_map(|y| {
        (w.shape)([x, y, z])
            .iter()
            .filter(inside)
            .filter(|b| f64::from(y) + b[1] <= at[1])
            .map(|b| (f64::from(y) + b[4]).min(at[1]))
            .filter(|top| *top >= at[1] - 10.0)
            .max_by(f64::total_cmp)
    });
    let hit = down.or_else(|| {
        (y0..=y0 + 10).find_map(|y| {
            (w.shape)([x, y, z])
                .iter()
                .filter(inside)
                .map(|b| f64::from(y) + b[1])
                .filter(|low| *low >= at[1] && *low <= at[1] + 10.0)
                .min_by(f64::total_cmp)
        })
    })?;
    Some([x, hit.floor() as i32 + 1, z])
}

#[chunkwake_units::own_unit]
impl Breeze {
    pub(super) fn stop(&mut self, m: &mut Mob) {
        *self = Self {
            shot_ready: self.shot_ready,
            hop_ready: self.hop_ready,
            wants_shot: self.wants_shot,
            ..Self::default()
        };
        m.pose = POSE_STANDING;
        m.nav.stop();
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        let now = m.tick_count;
        let target = m.target.and_then(|t| c.prey(t));
        if let Some(end) = self.slide {
            // `FIGHT` ждёт, пока есть `WALK_TARGET`.
            if !m.nav.is_done() && now <= end {
                return;
            }
            m.nav.stop();
            m.pose = POSE_STANDING;
            self.slide = None;
            if target.is_some() {
                self.wants_shot = until(now, 60);
            }
        }
        if self.shot.is_some() {
            self.tick_shot(m, target, c);
            return;
        }
        if self.hop.is_some() {
            self.tick_hop(m, c);
            return;
        }
        let Some(p) = target else {
            // Вместо шага к соседу бриз только гуляет или стоит.
            if let Some(to) = self.roam.choose(m, c, false) {
                self.slide_to(m, c, to);
            }
            return;
        };
        let standing = m.pose == POSE_STANDING;
        if now < self.wants_shot && dist2(p.pos, m.pos) >= 256.0 && standing {
            self.wants_shot = 0;
        }
        if now < self.wants_shot {
            if standing && now >= self.shot_ready {
                self.shot = Some(Shot {
                    ready: until(now, 15),
                    end: now + 20,
                    fired: false,
                });
                m.pose = POSE_SHOOTING;
                m.out
                    .push(Out::Sound("minecraft:entity.breeze.inhale", 1.0));
                face(m, p.pos);
            }
            return;
        }
        if now < self.hop_ready {
            return;
        }
        if let Some(to) = self.hop_spot(m, &p, c) {
            self.hop = Some(Hop {
                to,
                ready: until(now, 10),
                end: now + 200,
                aloft: false,
                leaving_water: false,
            });
            m.pose = POSE_INHALING;
            m.out
                .push(Out::Sound("minecraft:entity.breeze.charge", 1.0));
            face(m, to);
            return;
        }
        let wet = in_water(m, c.w);
        if m.passenger || wet || m.levitation.is_some() {
            self.wants_shot = until(now, 60);
        } else if m.on_ground && standing {
            let to = self.slide_spot(m, &p, c);
            self.slide_to(m, c, to);
        }
    }

    fn slide_to(&mut self, m: &mut Mob, c: &mut Ctx, to: [f64; 3]) {
        if move_to(m, c, to, 1, 0.6) {
            self.slide = Some(m.tick_count + 20 + c.next_int(21) as u32);
            m.pose = POSE_SLIDING;
            m.out.push(Out::BreezeSlide);
        }
    }

    /// `Slide.start`: вплотную — прочь, иначе за спину или на среднее кольцо.
    fn slide_spot(&self, m: &Mob, p: &Prey, c: &mut Ctx) -> [f64; 3] {
        let centre = m.pos.map(|v| v.floor() + 0.5);
        let flat = (p.pos[0] - centre[0]).hypot(p.pos[2] - centre[2]);
        if flat < 4.0
            && (p.pos[1] - centre[1]).abs() < 10.0
            && let Some(away) = pos_away(m, c, 5, 5, p.pos)
            && open_way(m, c, away)
            && dist2(p.pos, away) > dist2(p.pos, m.pos)
        {
            return away;
        }
        if c.next_double() < 0.5 {
            return behind(p, c);
        }
        let d: [f64; 3] = std::array::from_fn(|i| p.pos[i] - m.pos[i]);
        let len = dist2(p.pos, m.pos).sqrt().max(1.0e-9);
        let go = len - (8.0 - 4.0 * c.next_double());
        std::array::from_fn(|i| m.pos[i] + d[i] / len * go)
    }

    /// `LongJump.canRun`.
    fn hop_spot(&self, m: &mut Mob, p: &Prey, c: &mut Ctx) -> Option<[f64; 3]> {
        if !m.on_ground && !in_water(m, c.w) || deep_water(m, c.w) {
            return None;
        }
        let feet = m.pos.map(|v| v.floor() as i32);
        let here = path::cell(c.w, feet).kind;
        if matches!(here, path::PathType::Lava | path::PathType::StickyHoney) {
            return None;
        }
        let far = dist2(p.pos, m.pos).sqrt();
        if far >= m.follow_range() {
            m.target = None;
            return None;
        }
        let roof = |i| [feet[0], feet[1] + i, feet[2]];
        if far <= 4.0 || (1..=4).any(|i| !phantom_empty_block(c, roof(i)) && !(c.w.water)(roof(i)))
        {
            return None;
        }
        let spot = behind(p, c);
        let q = snap_to_surface(c.w, spot)?;
        let under = path::cell(c.w, [q[0], q[1] - 1, q[2]]).kind;
        if matches!(
            under,
            path::PathType::Fire | path::PathType::Lava | path::PathType::Damaging
        ) {
            return None;
        }
        let at = q.map(|v| f64::from(v) + 0.5);
        if !open_way(m, c, at) && !open_way(m, c, [at[0], at[1] + 4.0, at[2]]) {
            return None;
        }
        // `Vec3.atBottomCenterOf`.
        Some([at[0], f64::from(q[1]), at[2]])
    }

    fn tick_hop(&mut self, m: &mut Mob, c: &mut Ctx) {
        let now = m.tick_count;
        let Some(hop) = &mut self.hop else {
            return;
        };
        let wet = in_water(m, c.w);
        hop.leaving_water &= wet;
        if hop.aloft {
            if m.on_ground || wet && !hop.leaving_water {
                m.pose = POSE_STANDING;
                m.out.push(Out::Sound("minecraft:entity.breeze.land", 1.0));
                let hurt = m.last_damage_source.is_some_and(|(at, _)| now - at <= 40);
                self.hop = None;
                self.hop_ready = until(now, if hurt { 2 } else { 10 });
                self.wants_shot = until(now, 100);
            } else if now > hop.end {
                self.hop = None;
                m.pose = POSE_STANDING;
            }
            return;
        }
        if now < hop.ready {
            return;
        }
        // `calculateOptimalJumpVector`: до 0.0583 × дальность слежки.
        let limit = f64::from(0.058_333_334f32) * m.follow_range();
        let mut angles = [40, 55, 60, 75, 80];
        for i in (1..angles.len()).rev() {
            angles.swap(i, c.next_int(i as i32 + 1) as usize);
        }
        let leap = angles
            .into_iter()
            .find_map(|a| leap_within(m, None, hop.to, a, limit));
        let Some(mut leap) = leap else {
            self.hop = None;
            m.pose = POSE_STANDING;
            return;
        };
        if let Some(level) = c.s.jump_boost {
            let len = leap.iter().map(|v| v * v).sum::<f64>().sqrt();
            leap[1] += leap[1] / len * 0.1 * (f64::from(level) + 1.0);
        }
        hop.aloft = true;
        hop.leaving_water = wet;
        m.vel = leap;
        m.on_ground = false;
        m.pose = POSE_LONG_JUMPING;
        m.out.push(Out::Sound("minecraft:entity.breeze.jump", 1.0));
    }

    fn tick_shot(&mut self, m: &mut Mob, target: Option<Prey>, c: &mut Ctx) {
        let now = m.tick_count;
        let Some(shot) = &mut self.shot else {
            return;
        };
        let Some(p) = target.filter(|_| now <= shot.end) else {
            self.shot = None;
            m.pose = POSE_STANDING;
            self.shot_ready = until(now, 10);
            self.wants_shot = 0;
            return;
        };
        let _ = c;
        face(m, p.pos);
        if !shot.fired && now >= shot.ready {
            shot.fired = true;
            m.out.push(Out::BreezeWindCharge { target: p.uuid });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_below_is_preferred_and_reach_is_ten() {
        let floor = |y: i32| {
            move |p: [i32; 3]| -> &'static [[f64; 6]] { if p[1] == y { crate::FULL } else { &[] } }
        };
        let dry = |_: [i32; 3]| false;
        let snap = |y: i32, at: f64| {
            let shape = floor(y);
            let w = World {
                shape: &shape,
                water: &dry,
                cell: None,
                info: None,
                surface: None,
                min_y: -64,
            };
            snap_to_surface(&w, [0.5, at, 0.5])
        };
        // Пол на 63: верх в 64, `above()` — ещё клетка.
        assert_eq!(snap(63, 66.0), Some([0, 65, 0]));
        assert_eq!(snap(50, 66.0), None);
        // Потолок на 70 — по его нижней грани.
        assert_eq!(snap(70, 66.0), Some([0, 71, 0]));
    }

    /// Игрок в шестнадцати блоках: бриз стреляет, прыгает и скользит.
    #[test]
    fn breeze_shoots_and_long_jumps() {
        let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
        let dry = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &dry,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Breeze, [16.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let foe = [Prey {
            kind: PreyKind::Player,
            uuid: 7,
            pos: [0.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        }];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut seed = 5u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 24)
        };
        let mut poses = Vec::new();
        for _ in 0..600 {
            let mut s = Senses {
                nautilus_targets: &[],
                level: &crate::PLAIN_LEVEL,
                team: None,
                players: &foe,
                untouchable: &[],
                grudges: &[],
                crowd: &[],
                rand: &mut rand,
                prey: &foe,
                tempters: &[],
                kin: &[],
                items: &[],
                trusted_hurts: &[],
                sight: &sight,
                difficulty: 2,
                entity_id: 1,
                bright_outside: false,
                mob_griefing: false,
                jump_boost: None,
            };
            crate::tick(&mut m, &w, &mut s);
            if poses.last() != Some(&m.pose) {
                poses.push(m.pose);
            }
        }
        for pose in [
            POSE_SHOOTING,
            POSE_INHALING,
            POSE_LONG_JUMPING,
            POSE_SLIDING,
        ] {
            assert!(poses.contains(&pose), "{pose}: {poses:?}");
        }
    }
}
