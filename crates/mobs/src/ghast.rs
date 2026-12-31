//! Гасты: полёт (`Ghast.GhastMoveControl`), блуждание
//! (`Ghast.RandomFloatAroundGoal`), счастливый гаст и мозг его детёныша
//! (`HappyGhast`, `HappyGhastAi`).

use super::*;
use goals::Ctx;

/// `HappyGhast.MAX_PASSANGERS`.
pub const SEATS: usize = 4;
/// `HappyGhast.MAX_STILL_TIMEOUT`.
pub const STILL_TICKS: i32 = 10;
/// `HappyGhast.STILL_TIMEOUT_ON_LOAD_GRACE_PERIOD`.
const STILL_GRACE: u32 = 60;
/// `HappyGhast.leashHolderTime` после привязи.
const LEASH_HOLDER_TICKS: i32 = 5;
/// `BabyFlyingPathNavigation.setRequiredPathLength`.
const PATH_LENGTH: f64 = 48.0;
/// `FollowTemptation.TEMPTATION_COOLDOWN`.
const TEMPT_COOLDOWN: i32 = 100;
/// `Sensor.DEFAULT_SCAN_RATE`.
const SCAN: i64 = 20;

/// На кого или куда смотрит и летит детёныш (`PositionTracker`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    At([f64; 3]),
    /// Ближайший игрок с едой.
    Tempter,
    Player(u128),
    /// Житель из `Senses::prey`.
    Villager(u128),
    Kin(i32),
}

/// `WalkTarget`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Walk {
    to: Spot,
    speed: f64,
    near: i32,
}

/// Память детёныша (`HappyGhastAi`) и общее состояние гастов.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `GhastMoveControl.floatDuration`.
    float_duration: i32,
    /// `HappyGhast.serverStillTimeout`: пока больше нуля, гаст замер и на нём
    /// можно стоять.
    pub still: i32,
    /// `HappyGhast.leashHolderTime`.
    pub leash_holder: i32,
    /// Сколько седоков было на прошлом тике.
    pub passengers: u8,
    /// Настроен как детёныш (`babyGhastSetup`).
    baby: bool,
    tempted: bool,
    following: bool,
    tempt_cooldown: i32,
    panic: i32,
    player: Option<u128>,
    adult: Option<Spot>,
    look: Option<Spot>,
    look_left: i32,
    walk: Option<Walk>,
    /// Цель, к которой построен путь, и сколько тиков её ещё добиваться.
    walking: Option<([i32; 3], i32)>,
    retry: i32,
}

#[chunkwake_units::own_unit]
impl Mob {
    /// `HappyGhast.isOnStillTimeout`.
    pub fn stays_still(&self) -> bool {
        self.ghast.as_ref().is_some_and(|g| g.still > 0)
    }

    /// `HappyGhast.isLeashHolder`.
    pub fn is_quad_leash_holder(&self) -> bool {
        self.ghast.as_ref().is_some_and(|g| g.leash_holder > 0)
    }

    /// `HappyGhast.getAmbientSoundInterval`: с седоками гаст молчаливее.
    pub fn ambient_interval(&self) -> i32 {
        let carries = self.ghast.as_ref().is_some_and(|g| g.passengers > 0);
        let more = if self.species == Species::HappyGhast && carries {
            6
        } else {
            1
        };
        self.species.ambient_interval() * more
    }

    /// `HappyGhast.notifyLeashHolder`.
    pub fn notify_leash_holder(&mut self) {
        if self.species == Species::HappyGhast
            && let Some(g) = &mut self.ghast
        {
            g.leash_holder = LEASH_HOLDER_TICKS;
        }
    }

    /// `Leashable.leashSnapDistance` и `leashElasticDistance`.
    pub fn leash_reach(&self) -> (f64, f64) {
        use chunkwake_mechanics::leash;
        if self.species == Species::HappyGhast {
            (16.0, 10.0)
        } else {
            (leash::TOO_FAR, leash::ELASTIC)
        }
    }

    /// `HappyGhast.onElasticLeashPull`: натянутый поводок сбивает с курса.
    pub fn elastic_pull(&mut self) {
        if self.species == Species::HappyGhast {
            self.move_ctl.op = path::MoveOp::Wait;
        }
    }

    /// Мобом правит игрок (`getControllingPassenger() instanceof Player`):
    /// счастливому гасту нужна упряжь, и он не должен замереть, остальным —
    /// седло, а свинье и страйдеру ещё и удочка в руках седока.
    pub fn steered(&self) -> bool {
        self.ridden
            && match self.species {
                Species::HappyGhast => self.body_armor.is_some() && !self.stays_still(),
                Species::Pig | Species::Strider => self.horse_saddle && self.steer_held,
                // Наутилус без ИИ под седоком и так: его ход — ввод игрока.
                s if s.is_nautilus() => true,
                _ => self.horse_saddle,
            }
    }

    /// `Attributes.FLYING_SPEED`.
    pub fn flying_speed(&self) -> f64 {
        self.attr("minecraft:flying_speed", self.species.flying_speed())
    }

    /// `HappyGhast.setServerStillTimeout`: запись из NBT.
    pub fn set_still(&mut self, ticks: i32) {
        if self.species == Species::HappyGhast
            && let Some(g) = &mut self.ghast
        {
            g.still = ticks;
        }
    }

    /// `home_radius` и `home_pos` из NBT; отрицательный радиус — дома нет.
    pub fn set_home(&mut self, radius: i32, pos: Option<[i32; 3]>) {
        self.home = (radius >= 0).then(|| (pos.unwrap_or_default(), radius));
    }

    /// `Mob.isWithinHome(Vec3)`: без дома — где угодно.
    pub fn within_home(&self, p: [f64; 3]) -> bool {
        self.home.is_none_or(|(h, r)| {
            dist2(h.map(|v| f64::from(v) + 0.5), p) < f64::from(r) * f64::from(r)
        })
    }
}

/// `HappyGhast.tick`: счётчики покоя и поводка. `above` — на гасте или прямо
/// над ним стоит игрок. `true` — покой начался: клиенту нужна точная позиция.
pub fn happy_tick(m: &mut Mob, above: bool) -> bool {
    let grace = m.tick_count > STILL_GRACE;
    let Some(g) = &mut m.ghast else {
        return false;
    };
    let before = g.still;
    g.leash_holder = (g.leash_holder - 1).max(0);
    if g.still > 0 && grace {
        g.still -= 1;
    }
    if above {
        g.still = STILL_TICKS;
    }
    before <= 0 && g.still > 0
}

/// `HappyGhast.addPassenger`/`removePassenger`: сел или слез седок. Звук
/// очков — когда садится первый и слезает последний.
pub fn passengers_changed(m: &mut Mob, now: u8, above: bool) -> Option<&'static str> {
    let g = m.ghast.as_mut()?;
    let before = std::mem::replace(&mut g.passengers, now);
    if now > before {
        g.still = if above { g.still.min(STILL_TICKS) } else { 0 };
        (before == 0).then_some("minecraft:entity.happy_ghast.harness_goggles_down")
    } else if now < before {
        g.still = STILL_TICKS;
        if now > 0 {
            return None;
        }
        m.home = None;
        Some("minecraft:entity.happy_ghast.harness_goggles_up")
    } else {
        None
    }
}

/// `HappyGhast.scanPlayerAboveGhast`: точка внутри рамки над спиной.
pub fn stands_above(m: &Mob, p: [f64; 3]) -> bool {
    let (w, h) = m.size();
    let half = w / 2.0 + 1.0;
    let top = m.pos[1] + h;
    let inside = |v: f64, lo: f64, hi: f64| v >= lo && v < hi;
    inside(p[0], m.pos[0] - half, m.pos[0] + half)
        && inside(p[2], m.pos[2] - half, m.pos[2] + half)
        && inside(p[1], top - f64::from(1.0e-5f32), top + h / 2.0)
}

/// `HappyGhast.tickRidden`: гаст плавно поворачивается за взглядом седока.
pub fn tick_ridden(m: &mut Mob, yaw: f32, pitch: f32) {
    m.yaw += wrap(yaw - m.yaw) * 0.08;
    m.head_yaw = m.yaw;
    m.pitch = pitch * 0.5;
}

/// `HappyGhast.checkRestriction`: свободный гаст держится в 32 блоках от
/// дома, взрослый без упряжи — в 64.
fn check_home(m: &mut Mob) {
    if m.leash.is_some() || m.ghast.as_ref().is_some_and(|g| g.passengers > 0) {
        return;
    }
    let radius = if !m.is_baby() && m.body_armor.is_none() {
        64
    } else {
        32
    };
    let here = m.pos.map(|v| v.floor() as i32);
    let keep = m.home.is_some_and(|(h, r)| {
        let far = dist2(h.map(f64::from), here.map(f64::from));
        r == radius && far < f64::from((radius + 16) * (radius + 16))
    });
    if !keep {
        m.home = Some((here, radius));
    }
}

/// `HappyGhast.ageBoundaryReached`: вырос или стал детёнышем — свои цели,
/// навигация и чистая память.
pub(super) fn setup(m: &mut Mob) {
    let baby = m.is_baby();
    let Some(g) = &mut m.ghast else {
        return;
    };
    if g.baby == baby {
        return;
    }
    **g = State {
        baby,
        still: if baby { 0 } else { g.still },
        leash_holder: g.leash_holder,
        passengers: g.passengers,
        ..State::default()
    };
    m.nav.stop();
    m.move_ctl = MoveControl::default();
    m.xxa = 0.0;
    m.yya = 0.0;
    m.zza = 0.0;
    (m.goals, m.targets) = goals::for_species(m.species);
}

/// `Ghast.GhastMoveControl.tick`.
pub(super) fn move_control(m: &mut Mob, w: &World, rand: &mut dyn FnMut() -> f64) {
    let careful = m.species == Species::HappyGhast;
    if careful && m.stays_still() {
        // `Mob.stopInPlace`.
        m.move_ctl.op = path::MoveOp::Wait;
        m.nav.stop();
        m.set_speed(0.0);
        m.xxa = 0.0;
        m.yya = 0.0;
        m.zza = 0.0;
        m.vel = [0.0; 3];
    }
    if m.move_ctl.op != path::MoveOp::MoveTo {
        return;
    }
    let Some(g) = &mut m.ghast else {
        return;
    };
    let left = g.float_duration;
    g.float_duration -= 1;
    if left > 0 {
        return;
    }
    g.float_duration += (rand() * 5.0) as i32 + 2;
    let travel: [f64; 3] = std::array::from_fn(|i| m.move_ctl.wanted[i] - m.pos[i]);
    if !can_reach(m, w, travel, careful) {
        m.move_ctl.op = path::MoveOp::Wait;
        return;
    }
    let len = dist2(travel, [0.0; 3]).sqrt();
    if len >= f64::from(1.0e-5f32) {
        let push = m.flying_speed() * 5.0 / 3.0 / len;
        for (v, t) in m.vel.iter_mut().zip(travel) {
            *v += t * push;
        }
    }
}

/// `AABB.collidedAlongVector` для тела с центром `from` и половинами `half`:
/// касается ли оно коробки по пути `travel`.
fn hits(from: [f64; 3], half: [f64; 3], travel: [f64; 3], b: [f64; 6]) -> bool {
    let lo: [f64; 3] = std::array::from_fn(|i| b[i] - half[i]);
    let hi: [f64; 3] = std::array::from_fn(|i| b[i + 3] + half[i]);
    let to: [f64; 3] = std::array::from_fn(|i| from[i] + travel[i]);
    let inside = |p: [f64; 3]| (0..3).all(|i| p[i] >= lo[i] && p[i] < hi[i]);
    if inside(from) || inside(to) {
        return true;
    }
    // `AABB.clip`: первая грань навстречу движению.
    (0..3).any(|i| {
        if travel[i].abs() <= 1.0e-7 {
            return false;
        }
        let face = if travel[i] > 0.0 { lo[i] } else { hi[i] };
        let t = (face - from[i]) / travel[i];
        t > 0.0
            && t < 1.0
            && (0..3).filter(|&j| j != i).all(|j| {
                let p = from[j] + travel[j] * t;
                p > lo[j] - 1.0e-7 && p < hi[j] + 1.0e-7
            })
    })
}

fn lava(w: &World, p: [i32; 3]) -> bool {
    path::cell(w, p).kind == path::PathType::Lava
}

/// `GhastMoveControl.canReach`: путь по прямой свободен для всего тела;
/// осторожный гаст сторонится жидкостей и `#happy_ghast_avoids`.
fn can_reach(m: &Mob, w: &World, travel: [f64; 3], careful: bool) -> bool {
    let (width, height) = m.size();
    let half = [width / 2.0, height / 2.0, width / 2.0];
    let center = [m.pos[0], m.pos[1] + half[1], m.pos[2]];
    let cells = |c: [f64; 3], grow: f64| {
        let lo: [i32; 3] = std::array::from_fn(|i| (c[i] - half[i] - grow).floor() as i32);
        let hi: [i32; 3] = std::array::from_fn(|i| (c[i] + half[i] + grow).floor() as i32);
        (lo, hi)
    };
    if careful {
        let end = std::array::from_fn(|i| center[i] + travel[i]);
        let (lo, hi) = cells(end, 1.0);
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let p = [x, y, z];
                    let c = path::cell(w, p);
                    if c.has(path::Cell::AIR) {
                        continue;
                    }
                    if c.has(path::Cell::GHAST_AVOIDS)
                        || (w.water)(p)
                        || c.kind == path::PathType::Lava
                        || !(w.shape)(p).is_empty()
                    {
                        return false;
                    }
                }
            }
        }
    }
    let water = in_water(m, w);
    let hot = m.wet.map_or_else(
        || lava(w, m.pos.map(|v| v.floor() as i32)),
        |(_, lava)| lava,
    );
    // `BlockGetter.forEachBlockIntersectedBetween`: клетки вдоль пути, шагами
    // не длиннее блока; уже занятые телом пропускаются.
    const SHRINK: f64 = -1.0e-5;
    let longest = travel.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    let steps = (longest.ceil() as i32).max(1);
    let start = cells(center, SHRINK);
    let mut last = start;
    let within = |p: [i32; 3], (lo, hi): ([i32; 3], [i32; 3])| {
        (0..3).all(|i| p[i] >= lo[i] && p[i] <= hi[i])
    };
    let slim = half.map(|v| v + SHRINK);
    for step in 0..steps {
        let at = |k: i32| {
            let t = f64::from(k) / f64::from(steps);
            cells(std::array::from_fn(|i| center[i] + travel[i] * t), SHRINK)
        };
        let (a, b) = (at(step), at(step + 1));
        let lo: [i32; 3] = std::array::from_fn(|i| a.0[i].min(b.0[i]));
        let hi: [i32; 3] = std::array::from_fn(|i| a.1[i].max(b.1[i]));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let p = [x, y, z];
                    if within(p, last) || within(p, start) {
                        continue;
                    }
                    let c = path::cell(w, p);
                    if c.has(path::Cell::AIR) {
                        continue;
                    }
                    let o = p.map(f64::from);
                    let cube = [o[0], o[1], o[2], o[0] + 1.0, o[1] + 1.0, o[2] + 1.0];
                    if !hits(center, slim, travel, cube) {
                        continue;
                    }
                    if careful {
                        if c.has(path::Cell::GHAST_AVOIDS) {
                            return false;
                        }
                        let wet = (w.water)(p);
                        let burn = c.kind == path::PathType::Lava;
                        if wet && !water || burn && !hot {
                            let up = [x, y + 1, z];
                            let full = if wet { (w.water)(up) } else { lava(w, up) };
                            let mut body = cube;
                            if !full {
                                body[4] = o[1] + f64::from(8.0f32 / 9.0f32);
                            }
                            if hits(center, half, travel, body) {
                                return false;
                            }
                        } else if wet || burn {
                            continue;
                        }
                    }
                    if (w.shape)(p).iter().any(|s| {
                        let s = std::array::from_fn(|i| s[i] + o[i % 3]);
                        hits(center, half, travel, s)
                    }) {
                        return false;
                    }
                }
            }
        }
        last = (lo, hi);
    }
    true
}

/// `RandomFloatAroundGoal.canUse`: цели нет, она рядом или слишком далеко.
pub(super) fn wants_to_float(m: &Mob) -> bool {
    if m.move_ctl.op != path::MoveOp::MoveTo {
        return true;
    }
    let d = dist2(m.move_ctl.wanted, m.pos);
    !(1.0..=3600.0).contains(&d)
}

/// `RandomFloatAroundGoal.getSuitableFlyToPosition`: `blocks` — как близко
/// от точки должен быть какой-нибудь блок (0 — неважно).
pub(super) fn float_target(m: &Mob, c: &mut Ctx, blocks: i32) -> [f64; 3] {
    let pick = |c: &mut Ctx| -> [f64; 3] {
        std::array::from_fn(|i| m.pos[i] + f64::from(((c.s.rand)() as f32 * 2.0 - 1.0) * 16.0))
    };
    let air = |c: &Ctx, p: [i32; 3]| path::cell(c.w, p).has(path::Cell::AIR);
    let good = |c: &Ctx, at: [f64; 3]| {
        if blocks <= 0 {
            return true;
        }
        let p = at.map(|v| v.floor() as i32);
        air(c, p)
            && (1..blocks).any(|i| {
                (0..3).any(|axis| {
                    let mut a = p;
                    let mut b = p;
                    a[axis] -= i;
                    b[axis] += i;
                    !air(c, a) || !air(c, b)
                })
            })
    };
    let mut last = None;
    for _ in 0..64 {
        let at = pick(c);
        last = m.within_home(at).then_some(at);
        if last.is_some() && good(c, at) {
            return at;
        }
    }
    let mut at = last.unwrap_or_else(|| pick(c));
    // `Heightmap.MOTION_BLOCKING`: над поверхностью спускаемся.
    let p = at.map(|v| v.floor() as i32);
    let blocks_motion = |y: i32| {
        let cell = path::cell(c.w, [p[0], y, p[2]]);
        cell.has(path::Cell::SOLID)
            || cell.kind == path::PathType::Lava
            || (c.w.water)([p[0], y, p[2]])
    };
    let top = (c.w.min_y..c.w.min_y + 384)
        .rev()
        .find(|&y| blocks_motion(y));
    if top.is_some_and(|y| y + 1 < p[1]) {
        at[1] = m.pos[1] - (m.pos[1] - at[1]).abs();
    }
    at
}

/// `Ghast.faceMovementDirection` без цели: курс по скорости.
fn face_movement(m: &mut Mob) {
    m.yaw = -(path::atan2(m.vel[0], m.vel[2]) as f32) * 57.295_776;
    m.head_yaw = goals::rotate_if_necessary(m.head_yaw, m.yaw, goals::MAX_HEAD_Y);
}

/// `HappyGhast.HappyGhastLookControl.tick`.
pub(super) fn happy_look(m: &mut Mob) {
    if m.stays_still() {
        // `Mth.wrapDegrees90`: ближайший прямой угол.
        let mut over = m.yaw % 90.0;
        if over >= 45.0 {
            over -= 90.0;
        }
        if over < -45.0 {
            over += 90.0;
        }
        m.yaw -= over;
        m.head_yaw = m.yaw;
    } else if m.look_ctl.cooldown > 0 {
        m.look_ctl.cooldown -= 1;
        let [x, _, z] = m.look_ctl.wanted;
        m.yaw = -(path::atan2(x - m.pos[0], z - m.pos[2]) as f32) * 57.295_776;
        m.head_yaw = m.yaw;
    } else {
        face_movement(m);
    }
}

/// `HappyGhast.customServerAiStep` взрослого после целей.
pub(super) fn happy_step(m: &mut Mob, w: &World, s: &mut Senses) {
    check_home(m);
    move_control(m, w, s.rand);
    happy_look(m);
}

// --- Детёныш: `HappyGhastAi` --------------------------------------------

/// Тег `#followable_friendly_mobs` (жители приходят отдельно).
fn followable(species: Species) -> bool {
    use Species::*;
    matches!(
        species,
        Armadillo
            | Bee
            | Camel
            | Cat
            | Chicken
            | Cow
            | Donkey
            | Fox
            | Goat
            | HappyGhast
            | Horse
            | SkeletonHorse
            | Llama
            | Mule
            | Ocelot
            | Panda
            | Parrot
            | Pig
            | PolarBear
            | Rabbit
            | Sheep
            | Sniffer
            | Strider
            | Wolf
    )
}

fn tempter(m: &Mob, s: &Senses) -> Option<[f64; 3]> {
    let range = m.attr("minecraft:tempt_range", 16.0);
    s.tempters
        .iter()
        .filter(|p| p.kind == TEMPER_FOOD && dist2(p.pos, m.pos) <= range * range)
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|p| p.pos)
}

/// Ноги и глаза цели; `None` — её больше нет.
fn locate(m: &Mob, s: &Senses, spot: Spot) -> Option<([f64; 3], [f64; 3])> {
    let (feet, eye) = match spot {
        Spot::At(p) => return Some((p, p)),
        Spot::Tempter => (tempter(m, s)?, PLAYER_EYE),
        Spot::Player(u) => (s.players.iter().find(|p| p.uuid == u)?.pos, PLAYER_EYE),
        Spot::Villager(u) => (s.prey.iter().find(|p| p.uuid == u)?.pos, PLAYER_EYE),
        Spot::Kin(id) => {
            let k = s.kin.iter().find(|k| k.id == id)?;
            (k.pos, k.species.eye_height())
        }
    };
    Some((feet, [feet[0], feet[1] + eye, feet[2]]))
}

/// Датчики `NEAREST_PLAYERS`, `FOOD_TEMPTATIONS`, `NEAREST_ADULT_ANY_TYPE`.
fn sense(m: &Mob, s: &Senses, g: &mut State) {
    let eye = m.eye();
    let range = m.follow_range();
    let sees = |p: [f64; 3], up: f64| (s.sight)(eye, [p[0], p[1] + up, p[2]]);
    let near = |p: &[f64; 3]| dist2(*p, m.pos);
    g.tempted = tempter(m, s).is_some();
    g.player = s
        .players
        .iter()
        .filter(|p| near(&p.pos) < range * range && sees(p.pos, PLAYER_EYE))
        .min_by(|a, b| near(&a.pos).total_cmp(&near(&b.pos)))
        .map(|p| p.uuid);
    // `NearestLivingEntitySensor`: рамка, раздутая на дальность.
    let (w, h) = m.size();
    let around = |p: &[f64; 3]| {
        (p[0] - m.pos[0]).abs() <= range + w
            && (p[2] - m.pos[2]).abs() <= range + w
            && p[1] <= m.pos[1] + h + range
            && p[1] >= m.pos[1] - range - 2.0
            && near(p) <= range * range
    };
    let animals = s
        .kin
        .iter()
        .filter(|k| k.id != s.entity_id && k.age >= 0 && followable(k.species))
        .map(|k| (Spot::Kin(k.id), k.pos, k.species.eye_height()));
    let villagers = s
        .prey
        .iter()
        .filter(|p| p.kind == PreyKind::Villager)
        .map(|p| (Spot::Villager(p.uuid), p.pos, PLAYER_EYE));
    g.adult = animals
        .chain(villagers)
        .filter(|(_, p, up)| around(p) && sees(*p, *up))
        .min_by(|a, b| near(&a.1).total_cmp(&near(&b.1)))
        .map(|(spot, ..)| spot);
}

/// `HappyGhast.getWalkTargetValue`.
pub(super) fn walk_value(w: &World, p: [i32; 3]) -> f64 {
    let air = |dy: i32| path::cell(w, [p[0], p[1] - dy, p[2]]).has(path::Cell::AIR);
    if !air(0) {
        0.0
    } else if air(1) && !air(2) {
        10.0
    } else {
        5.0
    }
}

/// `AirAndWaterRandomPos.getPos` в секторе ±90° от взгляда; дом держит рядом.
pub(crate) fn air_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32, lift: i32) -> Option<[f64; 3]> {
    let view = -m.yaw.to_radians();
    let spot = AirSpot {
        h,
        v,
        lift,
        dir: [f64::from(view.sin()), f64::from(view.cos())],
        spread: std::f64::consts::FRAC_PI_2,
        dry: false,
    };
    air_spot(m, c, &spot)
}

/// Где искать точку в воздухе (`AirAndWaterRandomPos.generateRandomPos`).
pub(crate) struct AirSpot {
    pub h: i32,
    pub v: i32,
    /// `flyingHeight`: сдвиг по высоте.
    pub lift: i32,
    /// Направление по X и Z и отклонение от него в радианах.
    pub dir: [f64; 2],
    pub spread: f64,
    /// `AirRandomPos`: не в воде.
    pub dry: bool,
}

pub(crate) fn air_spot(m: &Mob, c: &mut Ctx, spot: &AirSpot) -> Option<[f64; 3]> {
    let &AirSpot {
        h,
        v,
        lift,
        dir,
        spread,
        dry,
    } = spot;
    let reach = f64::from(h);
    let restrict = m.home.is_some_and(|(p, r)| {
        let far = f64::from(r) + reach + 1.0;
        dist2(p.map(|v| f64::from(v) + 0.5), m.pos) < far * far
    });
    goals::generate(m, c, |m, c| {
        let angle = path::atan2(dir[1], dir[0]) - std::f64::consts::FRAC_PI_2
            + (2.0 * (c.s.rand)() - 1.0) * spread;
        let dist = (c.s.rand)().sqrt() * reach * std::f64::consts::SQRT_2;
        let (x, z) = (-dist * angle.sin(), dist * angle.cos());
        if x.abs() > reach || z.abs() > reach {
            return None;
        }
        let y = ((c.s.rand)() * f64::from(2 * v + 1)) as i32 - v + lift;
        let mut d = [x.floor(), f64::from(y), z.floor()];
        if let Some((home, _)) = m.home {
            for i in [0, 2] {
                let shift = (c.s.rand)() * reach / 2.0;
                d[i] += if m.pos[i] > f64::from(home[i]) {
                    -shift
                } else {
                    shift
                };
            }
        }
        let mut p: [i32; 3] = std::array::from_fn(|i| (d[i] + m.pos[i]).floor() as i32);
        let max = c.w.min_y + 383;
        if p[1] < c.w.min_y
            || p[1] > max
            || restrict && !m.within_home(p.map(|v| f64::from(v) + 0.5))
        {
            return None;
        }
        while p[1] < max && path::cell(c.w, p).has(path::Cell::SOLID) {
            p[1] += 1;
        }
        (!goals::has_malus(m, c, p) && !(dry && (c.w.water)(p))).then_some(p)
    })
}

/// `AnimalPanic.lookForWater`: горящий ищет воду в 5 блоках.
fn water_near(m: &Mob, w: &World) -> Option<[f64; 3]> {
    if m.last_damage_kind != "minecraft:on_fire" {
        return None;
    }
    let b = m.pos.map(|v| v.floor() as i32);
    let mut best: Option<(i32, [i32; 3])> = None;
    for y in -1..=1 {
        for x in -5i32..=5 {
            for z in -5i32..=5 {
                let p = [b[0] + x, b[1] + y, b[2] + z];
                let d = x.abs() + y.abs() + z.abs();
                if best.is_none_or(|(far, _)| d < far) && (w.water)(p) {
                    best = Some((d, p));
                }
            }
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

fn reached(m: &Mob, at: [i32; 3], near: i32) -> bool {
    let b = m.pos.map(|v| v.floor() as i32);
    (0..3).map(|i| (at[i] - b[i]).abs()).sum::<i32>() <= near
}

/// `MoveToTargetSink.tryComputePath` и `start`.
fn set_off(m: &mut Mob, w: &World, s: &mut Senses, at: [i32; 3], speed: f64) -> bool {
    let body = walker(m, w, s.difficulty, in_water(m, w));
    let goal = at.map(f64::from);
    let mut found = m.nav.path_to(w, &body, goal, 0, PATH_LENGTH);
    if found.is_none() {
        let mut c = Ctx { w, s };
        let to = [goal[0] + 0.5, goal[1], goal[2] + 0.5];
        if let Some(p) = goals::pos_towards(m, &mut c, 10, 7, to, std::f64::consts::FRAC_PI_2) {
            found = m.nav.path_to(w, &body, p, 0, PATH_LENGTH);
        }
    }
    found.is_some() && {
        m.nav.move_to(w, &body, found, speed);
        true
    }
}

/// `MoveToTargetSink`.
fn walk_sink(m: &mut Mob, w: &World, s: &mut Senses, g: &mut State) {
    let target = g.walk.and_then(|t| {
        let (_, eye) = locate(m, s, t.to)?;
        Some((t, eye.map(|v| v.floor() as i32)))
    });
    if let Some((last, left)) = g.walking {
        let going = left > 0 && !m.nav.is_done();
        match target {
            Some((t, at)) if going && !reached(m, at, t.near) => {
                g.walking = Some((last, left - 1));
                if dist2(at.map(f64::from), last.map(f64::from)) > 4.0
                    && set_off(m, w, s, at, t.speed)
                {
                    g.walking = Some((at, left - 1));
                }
            }
            _ => {
                if target.is_some_and(|(t, at)| !reached(m, at, t.near)) && m.nav.stuck {
                    g.retry = ((s.rand)() * 40.0) as i32;
                }
                m.nav.stop();
                g.walk = None;
                g.walking = None;
            }
        }
        return;
    }
    if g.walk.is_none() {
        return;
    }
    if g.retry > 0 {
        g.retry -= 1;
        return;
    }
    match target {
        Some((t, at)) if !reached(m, at, t.near) && set_off(m, w, s, at, t.speed) => {
            g.walking = Some((at, 150 + ((s.rand)() * 101.0) as i32));
        }
        _ => g.walk = None,
    }
}

/// `LookAtTargetSink(45, 90)`.
fn look_sink(m: &mut Mob, s: &mut Senses, g: &mut State) {
    let Some(spot) = g.look else {
        g.look_left = 0;
        return;
    };
    if g.look_left == 0 {
        g.look_left = 45 + ((s.rand)() * 46.0) as i32;
    }
    g.look_left -= 1;
    match locate(m, s, spot) {
        Some((_, eye)) if g.look_left > 0 && (s.sight)(m.eye(), eye) => m.look_ctl.look(eye),
        _ => {
            g.look = None;
            g.look_left = 0;
        }
    }
}

/// `BabyFollowAdult`: держаться в 3–16 блоках.
fn follow(m: &Mob, s: &Senses, g: &mut State, spot: Option<Spot>) {
    let Some(spot) = spot.filter(|_| g.walk.is_none()) else {
        return;
    };
    let Some((feet, _)) = locate(m, s, spot) else {
        return;
    };
    let d = dist2(feet, m.pos);
    if (9.0..17.0 * 17.0).contains(&d) {
        g.look = Some(spot);
        g.walk = Some(Walk {
            to: spot,
            speed: f64::from(1.1f32),
            near: 2,
        });
    }
}

/// Шаг мозга детёныша: ядро (плавание, паника, взгляд, путь) и покой
/// (приманка, игрок, взрослый, прогулка).
fn think(m: &mut Mob, w: &World, s: &mut Senses, g: &mut State) {
    if (i64::from(m.tick_count) + i64::from(s.entity_id)).rem_euclid(SCAN) == 0 {
        sense(m, s, g);
    }
    if (goals::deep_water(m, w) || m.wet.is_some_and(|(_, lava)| lava)) && (s.rand)() < 0.8 {
        m.jump = true;
    }
    if g.panic > 0 {
        g.panic -= 1;
    } else if goals::should_panic(m) {
        g.panic = 100 + ((s.rand)() * 21.0) as i32;
        g.walk = None;
        g.walking = None;
        m.nav.stop();
    }
    if g.panic > 0 && m.nav.is_done() {
        let to = water_near(m, w).or_else(|| air_pos(m, &mut Ctx { w, s }, 5, 4, 0));
        if let Some(to) = to {
            g.walk = Some(Walk {
                to: Spot::At(to),
                speed: 2.0,
                near: 0,
            });
        }
    }
    look_sink(m, s, g);
    walk_sink(m, w, s, g);
    g.tempt_cooldown = (g.tempt_cooldown - 1).max(0);
    // `FollowTemptation(1.25, 3.0, true)`.
    let lured = g.tempted && g.panic == 0;
    if g.following && !lured {
        g.following = false;
        g.tempt_cooldown = TEMPT_COOLDOWN;
        g.walk = None;
        g.look = None;
    }
    if g.panic > 0 {
        return;
    }
    if lured && g.tempt_cooldown == 0 {
        g.following = true;
    }
    if g.following {
        g.look = Some(Spot::Tempter);
        g.walk = tempter(m, s)
            .is_some_and(|p| dist2(p, m.pos) >= 9.0)
            .then_some(Walk {
                to: Spot::Tempter,
                speed: 1.25,
                near: 2,
            });
        return;
    }
    follow(m, s, g, g.player.map(Spot::Player));
    follow(m, s, g, g.adult);
    if g.walk.is_none() {
        // `RunOne(RandomStroll.fly(1.0), SetWalkTargetFromLookTarget(1.0, 3))`.
        let to = match g.look {
            Some(look) if (s.rand)() < 0.5 => Some((look, 3)),
            _ => air_pos(m, &mut Ctx { w, s }, 10, 7, -2).map(|p| (Spot::At(p), 0)),
        };
        g.walk = to.map(|(to, near)| Walk {
            to,
            speed: 1.0,
            near,
        });
    }
}

/// `Mob.serverAiStep` детёныша.
pub(super) fn ghastling_step(m: &mut Mob, w: &World, s: &mut Senses) {
    let body = walker(m, w, s.difficulty, in_water(m, w));
    if let Some((to, speed)) = m.nav.tick(w, &body, PATH_LENGTH) {
        m.move_ctl.set_wanted(to, speed);
    }
    if let Some(mut g) = m.ghast.take() {
        think(m, w, s, &mut g);
        m.ghast = Some(g);
    }
    check_home(m);
    path::move_control(m, w, in_water(m, w));
    goals::look_tick(m);
}
