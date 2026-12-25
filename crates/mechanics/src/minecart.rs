//! Физика вагонетки по рельсам (`OldMinecartBehavior` — поведение по умолчанию,
//! новое `NewMinecartBehavior` включается только экспериментом).
//!
//! Модуль чистый: мир виден через [`Track`], поэтому каждый шаг проверяется
//! тестом без сервера.

/// `RailShape` в порядке `RailShape.values()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    NorthSouth,
    EastWest,
    AscendingEast,
    AscendingWest,
    AscendingNorth,
    AscendingSouth,
    SouthEast,
    SouthWest,
    NorthWest,
    NorthEast,
}

#[chunkwake_units::own_unit]
impl Shape {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "north_south" => Self::NorthSouth,
            "east_west" => Self::EastWest,
            "ascending_east" => Self::AscendingEast,
            "ascending_west" => Self::AscendingWest,
            "ascending_north" => Self::AscendingNorth,
            "ascending_south" => Self::AscendingSouth,
            "south_east" => Self::SouthEast,
            "south_west" => Self::SouthWest,
            "north_west" => Self::NorthWest,
            "north_east" => Self::NorthEast,
            _ => return None,
        })
    }

    pub fn is_slope(self) -> bool {
        matches!(
            self,
            Self::AscendingEast | Self::AscendingWest | Self::AscendingNorth | Self::AscendingSouth
        )
    }

    /// `NewMinecartBehavior.isDecending`: скорость направлена вниз по склону.
    pub fn descending(self, vel: [f64; 3]) -> bool {
        match self {
            Self::AscendingEast => vel[0] < 0.0,
            Self::AscendingWest => vel[0] > 0.0,
            Self::AscendingNorth => vel[2] > 0.0,
            Self::AscendingSouth => vel[2] < 0.0,
            _ => false,
        }
    }

    /// `AbstractMinecart.EXITS`: два выхода рельса относительно его клетки.
    pub fn exits(self) -> ([i32; 3], [i32; 3]) {
        match self {
            Self::NorthSouth => ([0, 0, -1], [0, 0, 1]),
            Self::EastWest => ([-1, 0, 0], [1, 0, 0]),
            Self::AscendingEast => ([-1, -1, 0], [1, 0, 0]),
            Self::AscendingWest => ([-1, 0, 0], [1, -1, 0]),
            Self::AscendingNorth => ([0, 0, -1], [0, -1, 1]),
            Self::AscendingSouth => ([0, -1, -1], [0, 0, 1]),
            Self::SouthEast => ([0, 0, 1], [1, 0, 0]),
            Self::SouthWest => ([0, 0, 1], [-1, 0, 0]),
            Self::NorthWest => ([0, 0, -1], [-1, 0, 0]),
            Self::NorthEast => ([0, 0, -1], [1, 0, 0]),
        }
    }
}

/// Тип рельса: питаемый разгоняет или тормозит, активирующий и детектор
/// отмечаются для игровой части.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Powered(bool),
    Detector,
    Activator(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rail {
    pub shape: Shape,
    pub kind: Kind,
}

/// Что вагонетка видит в мире.
pub trait Track {
    fn rail(&self, p: [i32; 3]) -> Option<Rail>;
    /// `isRedstoneConductor`: полный проводящий блок (упор для старта с питаемого рельса).
    fn conductor(&self, p: [i32; 3]) -> bool;
    /// Клетка с коллизией: стена на пути и пол под вагонеткой вне рельсов.
    fn solid(&self, p: [i32; 3]) -> bool;
    fn water(&self, p: [i32; 3]) -> bool;
}

/// `EntityType.MINECART`: 0.98 × 0.7.
pub const WIDTH: f64 = 0.98;
pub const HEIGHT: f64 = 0.7;
/// `Entity.getDefaultGravity` вагонетки.
const GRAVITY: f64 = 0.04;
const SLOPE: f64 = 0.0078125;

#[derive(Clone, Debug, PartialEq)]
pub struct Cart {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f32,
    pub flipped: bool,
    pub on_ground: bool,
    /// `Entity.isNoGravity`.
    pub no_gravity: bool,
    /// `isVehicle`: с пассажиром трение меньше и скорость по рельсам ×0.75.
    pub ridden: bool,
    /// `minecart_improvements`: `NewMinecartBehavior` вместо старого.
    pub improved: bool,
    /// `max_minecart_speed` для нового поведения (блоков/с).
    pub max_speed_limit: f64,
    /// Чем тормозит вид вагонетки (`applyNaturalSlowdown`).
    pub drag: Drag,
    /// Тяга печной вагонетки (`MinecartFurnace.push`), по горизонтали.
    pub push: [f64; 2],
    /// `AbstractMinecart.maxSpeed` плагина (блоков за тик); `None` — ванильная.
    pub max_speed: Option<f64>,
    /// `slowWhenEmpty`: пустая тормозит сильнее.
    pub slow_when_empty: bool,
    /// Множители скорости вне рельсов: на земле и в воздухе.
    pub derailed: [f64; 3],
    pub flying: [f64; 3],
    /// За этот тик упёрлась в стену.
    collided: bool,
}

/// Своё трение вида вагонетки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    /// `AbstractMinecart`: 0.997 с пассажиром, 0.96 пустая.
    Plain,
    /// `AbstractMinecartContainer`: `0.98 + (15 − сигнал)·0.001`, без
    /// общего трения; сигнал — заполненность для компаратора.
    Container(u8),
    /// `MinecartFurnace`: тяга `push`, скорость ×0.5 (в воде ×0.75).
    Furnace,
}

/// Что случилось за тик: рельс под вагонеткой (для детектора и активатора).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub rail: Option<([i32; 3], Rail)>,
    /// Все рельсы, пройденные за тик (`stepAlongTrack`).
    pub rails: Vec<([i32; 3], Rail)>,
    /// Упёрлась в стену (`horizontalCollision`).
    pub collided: bool,
}

fn floor(v: f64) -> i32 {
    v.floor() as i32
}

/// `AbstractMinecart.push` вагонетки `a` по вагонетке `b`
/// (`OldMinecartBehavior`): толчок 0.05 от `a` к `b` (слабее, если дальше
/// блока), только если `b` впереди или позади `a` по её повороту (|cos| ≥ 0.8).
/// Печная тянет другую: та теряет 80 % скорости и получает скорость печной;
/// обычные делят среднюю скорость.
pub fn push_pair(a: &mut Cart, b: &mut Cart) {
    let (mut dx, mut dz) = (b.pos[0] - a.pos[0], b.pos[2] - a.pos[2]);
    let d2 = dx * dx + dz * dz;
    if d2 < 1.0e-4 {
        return;
    }
    let d = d2.sqrt();
    dx /= d;
    dz /= d;
    let k = (1.0 / d).min(1.0);
    dx *= k * 0.1 * 0.5;
    dz *= k * 0.1 * 0.5;
    // Направление на `b` против поворота `a`.
    let (vx, vz) = (b.pos[0] - a.pos[0], b.pos[2] - a.pos[2]);
    let vl = (vx * vx + vz * vz).sqrt();
    let yaw = (a.yaw as f64).to_radians();
    if vl < 1.0e-5 || ((vx * yaw.cos() + vz * yaw.sin()) / vl).abs() < 0.8 {
        return;
    }
    let (va, vb) = (a.vel, b.vel);
    let furnace = |c: &Cart| c.drag == Drag::Furnace;
    match (furnace(a), furnace(b)) {
        (false, true) => {
            a.vel = [va[0] * 0.2, va[1], va[2] * 0.2];
            a.vel[0] += vb[0] - dx;
            a.vel[2] += vb[2] - dz;
            b.vel = [vb[0] * 0.95, vb[1], vb[2] * 0.95];
        }
        (true, false) => {
            b.vel = [vb[0] * 0.2, vb[1], vb[2] * 0.2];
            b.vel[0] += va[0] + dx;
            b.vel[2] += va[2] + dz;
            a.vel = [va[0] * 0.95, va[1], va[2] * 0.95];
        }
        _ => {
            let (mx, mz) = ((vb[0] + va[0]) / 2.0, (vb[2] + va[2]) / 2.0);
            a.vel = [va[0] * 0.2 + mx - dx, va[1], va[2] * 0.2 + mz - dz];
            b.vel = [vb[0] * 0.2 + mx + dx, vb[1], vb[2] * 0.2 + mz + dz];
        }
    }
}

#[chunkwake_units::own_unit]
impl Cart {
    pub fn new(pos: [f64; 3], yaw: f32) -> Self {
        Self {
            pos,
            vel: [0.0; 3],
            yaw,
            flipped: false,
            on_ground: false,
            no_gravity: false,
            ridden: false,
            improved: false,
            max_speed_limit: 8.0,
            drag: Drag::Plain,
            push: [0.0; 2],
            max_speed: None,
            slow_when_empty: true,
            derailed: [0.5; 3],
            flying: [0.95; 3],
            collided: false,
        }
    }

    fn in_water(&self, t: &impl Track) -> bool {
        t.water([floor(self.pos[0]), floor(self.pos[1]), floor(self.pos[2])])
    }

    /// `OldMinecartBehavior.getMaxSpeed`: 8 блоков/с, в воде 4.
    fn max_speed(&self, t: &impl Track) -> f64 {
        let water = self.in_water(t);
        if let Some(max) = self.max_speed {
            return if water { max / 2.0 } else { max };
        }
        if self.improved {
            let base = self.max_speed_limit.max(0.0) / 20.0;
            return base * if water { 0.5 } else { 1.0 };
        }
        let base = (if water { 4.0 } else { 8.0 }) / 20.0;
        match self.drag {
            // `MinecartFurnace.getMaxSpeed`.
            Drag::Furnace => base * if water { 0.75 } else { 0.5 },
            _ => base,
        }
    }

    /// `applyNaturalSlowdown` вида вагонетки; `vel[1]` обнуляется.
    fn natural_slowdown(&mut self, water: bool) {
        let [vx, _, vz] = self.vel;
        // `NewMinecartBehavior.getSlowdownFactor`: 0.997 с пассажиром,
        // 0.975 пустая, вместо старых 0.96.
        if self.improved {
            let mut f = if self.ridden || !self.slow_when_empty {
                0.997
            } else {
                0.975
            };
            if water {
                f *= 0.95;
            }
            self.vel = [vx * f, 0.0, vz * f];
            return;
        }
        let (mut vx, mut vz) = match self.drag {
            Drag::Container(signal) => {
                let mut f = 0.98f32 + (15 - signal.min(15) as i32) as f32 * 0.001;
                if water {
                    f *= 0.95;
                }
                self.vel = [vx * f as f64, 0.0, vz * f as f64];
                return;
            }
            Drag::Furnace if self.push[0] * self.push[0] + self.push[1] * self.push[1] > 1.0e-7 => {
                self.push = self.push_along([vx, vz]);
                let (mut x, mut z) = (vx * 0.8 + self.push[0], vz * 0.8 + self.push[1]);
                if water {
                    x *= 0.1;
                    z *= 0.1;
                }
                (x, z)
            }
            Drag::Furnace => (vx * 0.98, vz * 0.98),
            Drag::Plain => (vx, vz),
        };
        let f = if self.ridden || !self.slow_when_empty {
            0.997
        } else {
            0.96
        };
        vx *= f;
        vz *= f;
        if water {
            vx *= 0.95;
            vz *= 0.95;
        }
        self.vel = [vx, 0.0, vz];
    }

    /// `MinecartFurnace.calculateNewPushAlong`: тяга поворачивает вслед за
    /// скоростью, сохраняя длину.
    fn push_along(&self, v: [f64; 2]) -> [f64; 2] {
        let p = self.push;
        let (p2, v2) = (p[0] * p[0] + p[1] * p[1], v[0] * v[0] + v[1] * v[1]);
        if p2 <= 1.0e-4 || v2 <= 0.001 {
            return p;
        }
        // `push.projectedOn(v).normalize().scale(push.length())`
        let k = (p[0] * v[0] + p[1] * v[1]) / v2;
        let q = [v[0] * k, v[1] * k];
        let ql = (q[0] * q[0] + q[1] * q[1]).sqrt();
        if ql < 1.0e-5 {
            return [0.0; 2];
        }
        let l = p2.sqrt();
        [q[0] / ql * l, q[1] / ql * l]
    }

    /// `AbstractMinecart.getCurrentBlockPosOrRailBelow`.
    pub fn rail_pos(&self, t: &impl Track) -> [i32; 3] {
        let p = [floor(self.pos[0]), floor(self.pos[1]), floor(self.pos[2])];
        let below = [p[0], p[1] - 1, p[2]];
        if t.rail(below).is_some() { below } else { p }
    }

    /// Один тик (`OldMinecartBehavior.tick`, серверная ветка). `intent` —
    /// `ServerPlayer.getLastClientMoveIntent` водителя (вектор в мире).
    pub fn tick(&mut self, t: &impl Track, intent: [f64; 2]) -> Step {
        let old = self.pos;
        self.collided = false;
        if !self.no_gravity {
            self.vel[1] -= GRAVITY;
        }
        let pos = self.rail_pos(t);
        let mut step = Step::default();
        if let Some(rail) = t.rail(pos) {
            if self.improved {
                step.rails = self.move_along_track_improved(t, pos, rail, intent);
            } else {
                self.move_along_track(t, pos, rail, intent);
                step.rails.push((pos, rail));
            }
            step.rail = step.rails.last().copied().or(Some((pos, rail)));
        } else {
            self.come_off_track(t);
        }
        // Поворот по пройденному пути; разворот больше 170° — «переворот».
        let (dx, dz) = (old[0] - self.pos[0], old[2] - self.pos[2]);
        let mut yaw = self.yaw;
        if dx * dx + dz * dz > 0.001 {
            yaw = (dz.atan2(dx).to_degrees()) as f32;
            if self.flipped {
                yaw += 180.0;
            }
        }
        let mut d = (yaw - self.yaw).rem_euclid(360.0);
        if d >= 180.0 {
            d -= 360.0;
        }
        if !(-170.0..170.0).contains(&d) {
            yaw += 180.0;
            self.flipped = !self.flipped;
        }
        self.yaw = yaw.rem_euclid(360.0);
        step.collided = self.collided;
        step
    }

    /// `AbstractMinecart.comeOffTrack`.
    fn come_off_track(&mut self, t: &impl Track) {
        let max = self.max_speed(t);
        self.vel[0] = self.vel[0].clamp(-max, max);
        self.vel[2] = self.vel[2].clamp(-max, max);
        if self.on_ground {
            self.vel = std::array::from_fn(|i| self.vel[i] * self.derailed[i]);
        }
        let v = self.vel;
        self.travel(t, v);
        if !self.on_ground {
            self.vel = std::array::from_fn(|i| self.vel[i] * self.flying[i]);
        }
    }

    /// `Entity.move`: почти весь шаг съело столкновение — стоит на месте.
    fn travel(&mut self, t: &impl Track, v: [f64; 3]) {
        let from = self.pos;
        self.slide(t, v);
        let sqr = |v: [f64; 3]| v.iter().map(|c| c * c).sum::<f64>();
        let got = sqr(std::array::from_fn(|i| self.pos[i] - from[i]));
        if got <= 1.0e-7 && sqr(v) - got >= 1.0e-7 {
            self.pos = from;
        }
    }

    /// Шаг по осям: стены и пол — целые клетки.
    fn slide(&mut self, t: &impl Track, v: [f64; 3]) {
        let half = WIDTH / 2.0;
        let blocked = |p: [f64; 3]| {
            let y = floor(p[1] + 0.01);
            [(-half, -half), (-half, half), (half, -half), (half, half)]
                .iter()
                .any(|&(ox, oz)| t.solid([floor(p[0] + ox * 0.99), y, floor(p[2] + oz * 0.99)]))
        };
        for axis in [0, 2] {
            let mut next = self.pos;
            next[axis] += v[axis];
            if blocked(next) {
                self.vel[axis] = 0.0;
                self.collided = true;
            } else {
                self.pos = next;
            }
        }
        let y = self.pos[1] + v[1];
        if v[1] < 0.0 {
            let floor_y = floor(y);
            let cell = [floor(self.pos[0]), floor_y, floor(self.pos[2])];
            if t.solid(cell) && (floor_y + 1) as f64 <= self.pos[1] + 1e-9 {
                self.pos[1] = (floor_y + 1) as f64;
                self.vel[1] = 0.0;
                self.on_ground = true;
                return;
            }
        }
        self.pos[1] = y;
        self.on_ground = false;
    }

    /// `OldMinecartBehavior.getPos`: точка на рельсе под `pos` (с высотой склона).
    pub fn track_point(t: &impl Track, pos: [f64; 3]) -> Option<[f64; 3]> {
        let (i, mut j, k) = (floor(pos[0]), floor(pos[1]), floor(pos[2]));
        if t.rail([i, j - 1, k]).is_some() {
            j -= 1;
        }
        let rail = t.rail([i, j, k])?;
        let (a, b) = rail.shape.exits();
        let x0 = i as f64 + 0.5 + a[0] as f64 * 0.5;
        let y0 = j as f64 + 0.0625 + a[1] as f64 * 0.5;
        let z0 = k as f64 + 0.5 + a[2] as f64 * 0.5;
        let x1 = i as f64 + 0.5 + b[0] as f64 * 0.5;
        let y1 = j as f64 + 0.0625 + b[1] as f64 * 0.5;
        let z1 = k as f64 + 0.5 + b[2] as f64 * 0.5;
        let (ex, ey, ez) = (x1 - x0, (y1 - y0) * 2.0, z1 - z0);
        let s = if ex == 0.0 {
            pos[2] - k as f64
        } else if ez == 0.0 {
            pos[0] - i as f64
        } else {
            ((pos[0] - x0) * ex + (pos[2] - z0) * ez) * 2.0
        };
        let mut y = y0 + ey * s;
        if ey < 0.0 {
            y += 1.0;
        } else if ey > 0.0 {
            y += 0.5;
        }
        Some([x0 + ex * s, y, z0 + ez * s])
    }

    /// `OldMinecartBehavior.moveAlongTrack`.
    fn move_along_track(&mut self, t: &impl Track, pos: [i32; 3], rail: Rail, intent: [f64; 2]) {
        let before = Self::track_point(t, self.pos);
        self.pos[1] = pos[1] as f64;
        let (powered, mut braking) = match rail.kind {
            Kind::Powered(on) => (on, !on),
            _ => (false, false),
        };
        let slope = if self.improved {
            SLOPE.max(self.vel[0].hypot(self.vel[2]) * 0.02)
        } else {
            SLOPE
        };
        let slope = if self.in_water(t) { slope * 0.2 } else { slope };
        match rail.shape {
            Shape::AscendingEast => {
                self.vel[0] -= slope;
                self.pos[1] += 1.0;
            }
            Shape::AscendingWest => {
                self.vel[0] += slope;
                self.pos[1] += 1.0;
            }
            Shape::AscendingNorth => {
                self.vel[2] += slope;
                self.pos[1] += 1.0;
            }
            Shape::AscendingSouth => {
                self.vel[2] -= slope;
                self.pos[1] += 1.0;
            }
            _ => {}
        }
        let (a, b) = rail.shape.exits();
        let (mut ex, mut ez) = ((b[0] - a[0]) as f64, (b[2] - a[2]) as f64);
        let len = (ex * ex + ez * ez).sqrt();
        if self.vel[0] * ex + self.vel[2] * ez < 0.0 {
            ex = -ex;
            ez = -ez;
        }
        let speed = self.vel[0].hypot(self.vel[2]).min(2.0);
        self.vel[0] = speed * ex / len;
        self.vel[2] = speed * ez / len;
        // Водитель толкает стоящую вагонетку (`getLastClientMoveIntent` × 0.001).
        if intent[0] * intent[0] + intent[1] * intent[1] > 0.0
            && self.vel[0] * self.vel[0] + self.vel[2] * self.vel[2] < 0.01
        {
            self.vel[0] += intent[0] * 0.001;
            self.vel[2] += intent[1] * 0.001;
            braking = false;
        }
        if braking {
            if self.vel[0].hypot(self.vel[2]) < 0.03 {
                self.vel = [0.0; 3];
            } else {
                self.vel[0] *= 0.5;
                self.vel[2] *= 0.5;
            }
        }
        let (px, pz) = (pos[0] as f64, pos[2] as f64);
        let x0 = px + 0.5 + a[0] as f64 * 0.5;
        let z0 = pz + 0.5 + a[2] as f64 * 0.5;
        let x1 = px + 0.5 + b[0] as f64 * 0.5;
        let z1 = pz + 0.5 + b[2] as f64 * 0.5;
        let (ex, ez) = (x1 - x0, z1 - z0);
        let s = if ex == 0.0 {
            self.pos[2] - pz
        } else if ez == 0.0 {
            self.pos[0] - px
        } else {
            ((self.pos[0] - x0) * ex + (self.pos[2] - z0) * ez) * 2.0
        };
        self.pos[0] = x0 + ex * s;
        self.pos[2] = z0 + ez * s;
        let m = if self.ridden { 0.75 } else { 1.0 };
        let max = self.max_speed(t);
        let v = [
            (m * self.vel[0]).clamp(-max, max),
            0.0,
            (m * self.vel[2]).clamp(-max, max),
        ];
        self.travel(t, v);
        let cell = |p: [f64; 3]| (floor(p[0]) - pos[0], floor(p[2]) - pos[2]);
        if a[1] != 0 && cell(self.pos) == (a[0], a[2]) {
            self.pos[1] += a[1] as f64;
        } else if b[1] != 0 && cell(self.pos) == (b[0], b[2]) {
            self.pos[1] += b[1] as f64;
        }
        // `applyNaturalSlowdown`: с пассажиром 0.997, пустая 0.96; в воде ещё ×0.95.
        let water = self.in_water(t);
        self.natural_slowdown(water);
        // Сохранение энергии на склоне: скорость от перепада высоты.
        if let (Some(after), Some(before)) = (Self::track_point(t, self.pos), before) {
            let dy = (before[1] - after[1]) * 0.05;
            let h = self.vel[0].hypot(self.vel[2]);
            if h > 0.0 {
                self.vel[0] *= (h + dy) / h;
                self.vel[2] *= (h + dy) / h;
            }
            self.pos[1] = after[1];
        }
        // Переехали в соседнюю клетку: скорость вдоль шага.
        let (nx, nz) = (floor(self.pos[0]), floor(self.pos[2]));
        // `NewMinecartBehavior.restAtVShape`: на стыке двух склонов вниз
        // и вверх при почти нулевой скорости вагонетка останавливается.
        if self.improved
            && self.vel[0] * self.vel[0] + self.vel[2] * self.vel[2] < 0.005
            && rail.shape.is_slope()
            && rail.shape.descending(self.vel)
            && let Some(next) = t.rail([nx, pos[1], nz])
            && !next.shape.is_slope()
            && !next.shape.descending(self.vel)
        {
            self.vel = [0.0; 3];
        }
        if nx != pos[0] || nz != pos[2] {
            let h = self.vel[0].hypot(self.vel[2]);
            self.vel[0] = h * (nx - pos[0]) as f64;
            self.vel[2] = h * (nz - pos[2]) as f64;
        }
        if powered {
            let h = self.vel[0].hypot(self.vel[2]);
            if h > 0.01 {
                self.vel[0] += self.vel[0] / h * 0.06;
                self.vel[2] += self.vel[2] / h * 0.06;
            } else {
                let at = |dx: i32, dz: i32| t.conductor([pos[0] + dx, pos[1], pos[2] + dz]);
                match rail.shape {
                    Shape::EastWest => {
                        if at(-1, 0) {
                            self.vel[0] = 0.02;
                        } else if at(1, 0) {
                            self.vel[0] = -0.02;
                        }
                    }
                    Shape::NorthSouth => {
                        if at(0, -1) {
                            self.vel[2] = 0.02;
                        } else if at(0, 1) {
                            self.vel[2] = -0.02;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `NewMinecartBehavior.moveAlongTrack`: скорость считается по первому
    /// рельсу, затем `stepAlongTrack` проходит несколько рельсов за тик.
    fn move_along_track_improved(
        &mut self,
        t: &impl Track,
        pos: [i32; 3],
        rail: Rail,
        intent: [f64; 2],
    ) -> Vec<([i32; 3], Rail)> {
        self.pos[1] = pos[1] as f64;
        let water = self.in_water(t);
        // `calculateSlopeSpeed`: 0.0078125 или 2 % скорости, в воде ×0.2.
        let slope = SLOPE.max(self.vel[0].hypot(self.vel[2]) * 0.02);
        let slope = if water { slope * 0.2 } else { slope };
        match rail.shape {
            Shape::AscendingEast => self.vel[0] -= slope,
            Shape::AscendingWest => self.vel[0] += slope,
            Shape::AscendingNorth => self.vel[2] += slope,
            Shape::AscendingSouth => self.vel[2] -= slope,
            _ => {}
        }
        let (a, b) = rail.shape.exits();
        let (mut ex, mut ez) = ((b[0] - a[0]) as f64, (b[2] - a[2]) as f64);
        let len = (ex * ex + ez * ez).sqrt();
        if len < 1.0e-9 {
            self.vel = [0.0; 3];
            return vec![(pos, rail)];
        }
        if self.vel[0] * ex + self.vel[2] * ez < 0.0 {
            ex = -ex;
            ez = -ez;
        }
        // `calculatePlayerInputSpeed`.
        if intent[0] * intent[0] + intent[1] * intent[1] > 0.0
            && self.vel[0] * self.vel[0] + self.vel[2] * self.vel[2] < 0.01
        {
            self.vel[0] += intent[0] * 0.001;
            self.vel[2] += intent[1] * 0.001;
            if self.vel[0] * ex + self.vel[2] * ez < 0.0 {
                ex = -ex;
                ez = -ez;
            }
        }
        // `calculateHaltTrackSpeed`: неактивный питаемый рельс тормозит.
        if matches!(rail.kind, Kind::Powered(false)) {
            if self.vel[0].hypot(self.vel[2]) < 0.03 {
                self.vel = [0.0; 3];
            } else {
                self.vel[0] *= 0.5;
                self.vel[2] *= 0.5;
            }
        }
        // `applyNaturalSlowdown` — до движения, как в `calculateTrackSpeed`.
        self.natural_slowdown(water);
        let max = self.max_speed(t);
        let speed = self.vel[0].hypot(self.vel[2]).min(max);
        self.vel = [speed * ex / len, 0.0, speed * ez / len];
        // `calculateBoostTrackSpeed`: активный рельс добавляет 0.06.
        if matches!(rail.kind, Kind::Powered(true)) {
            if speed > 0.01 {
                let h = self.vel[0].hypot(self.vel[2]);
                self.vel[0] += self.vel[0] / h * 0.06;
                self.vel[2] += self.vel[2] / h * 0.06;
            } else {
                let at = |dx: i32, dz: i32| t.conductor([pos[0] + dx, pos[1], pos[2] + dz]);
                match rail.shape {
                    Shape::EastWest => {
                        if at(-1, 0) {
                            self.vel[0] = 0.02;
                        } else if at(1, 0) {
                            self.vel[0] = -0.02;
                        }
                    }
                    Shape::NorthSouth => {
                        if at(0, -1) {
                            self.vel[2] = 0.02;
                        } else if at(0, 1) {
                            self.vel[2] = -0.02;
                        }
                    }
                    _ => {}
                }
            }
        }
        let movement = self.vel[0].hypot(self.vel[2]);
        let rails = self.step_along_track(t, pos, rail, movement);
        if self.vel[0] * self.vel[0] + self.vel[2] * self.vel[2] < 1.0e-8 {
            self.vel = [0.0; 3];
        }
        rails
    }

    /// `NewMinecartBehavior.stepAlongTrack`: проходит рельсы, пока не
    /// израсходован бюджет `movement` (горизонтальные блоки за тик).
    /// Возвращает последний рельс и ставит позицию с учётом высоты склона.
    fn step_along_track(
        &mut self,
        t: &impl Track,
        start_cell: [i32; 3],
        start_rail: Rail,
        movement: f64,
    ) -> Vec<([i32; 3], Rail)> {
        let mut p_y = f64::from(start_cell[1])
            + if start_rail.shape.is_slope() {
                1.0
            } else {
                0.0
            };
        if movement < 1.0e-5 {
            if let Some(q) = Self::track_point(t, [self.pos[0], p_y, self.pos[2]]) {
                self.pos[1] = q[1];
                self.on_ground = true;
            }
            return vec![(start_cell, start_rail)];
        }
        let old = self.pos;
        let mut cell = start_cell;
        let mut rail = start_rail;
        let mut p = [self.pos[0], 0.0, self.pos[2]];
        // Высота отсчёта: на склоне вагонетка идёт по верхней грани.
        let mut left = movement;
        let mut passed = vec![(cell, rail)];
        // Направление движения переносится с рельса на рельс (кривые).
        let mut dir_x = self.vel[0];
        let mut dir_z = self.vel[2];
        for _ in 0..8 {
            if left < 1.0e-5 {
                break;
            }
            let (a, b) = rail.shape.exits();
            let a_pt = [
                f64::from(cell[0]) + 0.5 + f64::from(a[0]) * 0.5,
                f64::from(cell[2]) + 0.5 + f64::from(a[2]) * 0.5,
            ];
            let b_pt = [
                f64::from(cell[0]) + 0.5 + f64::from(b[0]) * 0.5,
                f64::from(cell[2]) + 0.5 + f64::from(b[2]) * 0.5,
            ];
            let mut to = b;
            let mut to_pt = b_pt;
            let mut from_pt = a_pt;
            if dir_x * (b_pt[0] - a_pt[0]) + dir_z * (b_pt[1] - a_pt[1]) < 0.0 {
                to = a;
                to_pt = a_pt;
                from_pt = b_pt;
            }
            let dir = [to_pt[0] - from_pt[0], to_pt[1] - from_pt[1]];
            let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
            if len < 1.0e-9 {
                break;
            }
            let speed = self.vel[0].hypot(self.vel[2]);
            dir_x = dir[0] / len;
            dir_z = dir[1] / len;
            // `stepAlongTrack` выравнивает скорость по текущему рельсу.
            if speed > 0.0 {
                self.vel = [speed * dir_x, 0.0, speed * dir_z];
            }
            let s = (((p[0] - from_pt[0]) * dir[0] + (p[2] - from_pt[1]) * dir[1]) / (len * len))
                .clamp(0.0, 1.0);
            let remain = (1.0 - s) * len;
            if left < remain {
                let s2 = s + left / len;
                p[0] = from_pt[0] + dir[0] * s2;
                p[2] = from_pt[1] + dir[1] * s2;
                break;
            }
            p[0] = to_pt[0];
            p[2] = to_pt[1];
            left -= remain;
            // Верхний выход склона ведёт на рельс выше.
            let uphill = rail.shape.is_slope() && to[1] == 0;
            let next = [
                cell[0] + to[0],
                cell[1] + i32::from(uphill),
                cell[2] + to[2],
            ];
            let Some(next_rail) = t.rail(next) else {
                break;
            };
            // `restAtVShape`: встречный склон останавливает вагонетку.
            if self.vel[0] * self.vel[0] + self.vel[2] * self.vel[2] < 0.005
                && rail.shape.is_slope()
                && rail.shape.descending(self.vel)
                && !next_rail.shape.is_slope()
                && !next_rail.shape.descending(self.vel)
            {
                self.vel = [0.0; 3];
                break;
            }
            cell = next;
            rail = next_rail;
            passed.push((cell, rail));
            p_y = f64::from(cell[1]) + if rail.shape.is_slope() { 1.0 } else { 0.0 };
        }
        self.pos = old;
        self.travel(t, [p[0] - old[0], 0.0, p[2] - old[2]]);
        // Высота рельса под итоговой позицией (или на конце последнего).
        let y_pos = [self.pos[0], p_y, self.pos[2]];
        if let Some(q) =
            Self::track_point(t, y_pos).or_else(|| Self::track_point(t, [p[0], p_y, p[2]]))
        {
            self.pos[1] = q[1];
            self.on_ground = true;
        }
        passed
    }

    /// `NewMinecartBehavior.getCartLerpPosition`: линейная интерполяция
    /// позиции между двумя серверными тиками (клиентский сглаживатель).
    pub fn lerp_position(from: [f64; 3], to: [f64; 3], partial: f32) -> [f64; 3] {
        let t = f64::from(partial.clamp(0.0, 1.0));
        [
            from[0] + (to[0] - from[0]) * t,
            from[1] + (to[1] - from[1]) * t,
            from[2] + (to[2] - from[2]) * t,
        ]
    }
}

/// `ServerPlayer.getLastClientMoveIntent`: клавиши относительно взгляда
/// (`Entity.getInputVector` со скоростью 1).
pub fn move_intent(forward: bool, back: bool, left: bool, right: bool, yaw: f32) -> [f64; 2] {
    let strafe = match (left, right) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    };
    let fwd = match (forward, back) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    };
    let (mut x, mut z) = (strafe, fwd);
    let len2: f64 = x * x + z * z;
    if len2 < 1.0e-7 {
        return [0.0, 0.0];
    }
    if len2 > 1.0 {
        let l = len2.sqrt();
        x /= l;
        z /= l;
    }
    let r = (yaw as f64).to_radians();
    let (s, c) = (r.sin(), r.cos());
    [x * c - z * s, z * c + x * s]
}

/// `PoweredRailBlock.findPoweredRailSignal`: сигнал по цепочке того же рельса
/// не дальше 8 звеньев. `at` — рельс того же типа (`shape`, `powered`), `signal`
/// — `hasNeighborSignal`.
pub fn rail_signal(
    pos: [i32; 3],
    shape: Shape,
    forward: bool,
    depth: u32,
    at: &impl Fn([i32; 3]) -> Option<(Shape, bool)>,
    signal: &impl Fn([i32; 3]) -> bool,
) -> bool {
    if depth >= 8 {
        return false;
    }
    let [mut x, mut y, mut z] = pos;
    let mut below = true;
    let mut line = shape;
    match shape {
        Shape::NorthSouth => z += if forward { 1 } else { -1 },
        Shape::EastWest => x += if forward { -1 } else { 1 },
        Shape::AscendingEast => {
            if forward {
                x -= 1;
            } else {
                x += 1;
                y += 1;
                below = false;
            }
            line = Shape::EastWest;
        }
        Shape::AscendingWest => {
            if forward {
                x -= 1;
                y += 1;
                below = false;
            } else {
                x += 1;
            }
            line = Shape::EastWest;
        }
        Shape::AscendingNorth => {
            if forward {
                z += 1;
            } else {
                z -= 1;
                y += 1;
                below = false;
            }
            line = Shape::NorthSouth;
        }
        Shape::AscendingSouth => {
            if forward {
                z += 1;
                y += 1;
                below = false;
            } else {
                z -= 1;
            }
            line = Shape::NorthSouth;
        }
        _ => {}
    }
    let same = |p: [i32; 3]| -> bool {
        let Some((s, powered)) = at(p) else {
            return false;
        };
        let ns = matches!(
            s,
            Shape::NorthSouth | Shape::AscendingNorth | Shape::AscendingSouth
        );
        let ew = matches!(
            s,
            Shape::EastWest | Shape::AscendingEast | Shape::AscendingWest
        );
        if (line == Shape::EastWest && ns) || (line == Shape::NorthSouth && ew) || !powered {
            return false;
        }
        signal(p) || rail_signal(p, s, forward, depth + 1, at, signal)
    };
    same([x, y, z]) || (below && same([x, y - 1, z]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct World {
        rails: HashMap<[i32; 3], Rail>,
        solid: Vec<[i32; 3]>,
    }

    impl Track for World {
        fn rail(&self, p: [i32; 3]) -> Option<Rail> {
            self.rails.get(&p).copied()
        }
        fn conductor(&self, p: [i32; 3]) -> bool {
            self.solid.contains(&p)
        }
        fn solid(&self, p: [i32; 3]) -> bool {
            self.solid.contains(&p) || p[1] < 0
        }
        fn water(&self, _: [i32; 3]) -> bool {
            false
        }
    }

    fn line(n: i32, kind: Kind) -> World {
        let mut w = World::default();
        for x in 0..n {
            w.rails.insert(
                [x, 0, 0],
                Rail {
                    shape: Shape::EastWest,
                    kind,
                },
            );
        }
        w
    }

    #[test]
    fn slope_descending_matches_velocity() {
        assert!(Shape::AscendingEast.descending([-1.0, 0.0, 0.0]));
        assert!(!Shape::AscendingEast.descending([1.0, 0.0, 0.0]));
        assert!(Shape::AscendingWest.descending([1.0, 0.0, 0.0]));
        assert!(Shape::AscendingNorth.descending([0.0, 0.0, 1.0]));
        assert!(Shape::AscendingSouth.descending([0.0, 0.0, -1.0]));
        assert!(!Shape::EastWest.descending([1.0, 0.0, 0.0]));
    }

    #[test]
    fn cart_sits_on_the_rail_height() {
        let w = line(3, Kind::Plain);
        let p = Cart::track_point(&w, [1.5, 0.3, 0.5]).unwrap();
        assert_eq!(p, [1.5, 0.0625, 0.5]);
    }

    #[test]
    fn pushed_cart_slows_down_and_stays_on_track() {
        let w = line(40, Kind::Plain);
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        c.vel = [0.3, 0.0, 0.0];
        let mut last = c.vel[0];
        for _ in 0..20 {
            c.tick(&w, [0.0; 2]);
            assert!((c.pos[2] - 0.5).abs() < 1e-9, "{c:?}");
            assert!((c.pos[1] - 0.0625).abs() < 1e-9, "{c:?}");
            assert!(c.vel[0] <= last + 1e-12 && c.vel[0] > 0.0, "{c:?}");
            last = c.vel[0];
        }
        // Пустая теряет 4 % за тик.
        assert!((last - 0.3 * 0.96f64.powi(20)).abs() < 0.01, "{last}");
    }

    #[test]
    fn plugin_speed_limit_and_slowdown_replace_the_defaults() {
        let w = line(40, Kind::Plain);
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        assert!((c.max_speed(&w) - 0.4).abs() < 1e-12);
        c.max_speed = Some(1.5);
        c.slow_when_empty = false;
        c.vel = [1.0, 0.0, 0.0];
        c.tick(&w, [0.0; 2]);
        // Шаг не обрезан до 0.4, пустая тормозит как с пассажиром.
        assert!(c.pos[0] > 3.4, "{c:?}");
        assert!((c.vel[0] - 0.997).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn new_behavior_uses_improved_slowdown_and_max_speed() {
        let w = line(40, Kind::Plain);
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        c.improved = true;
        c.max_speed_limit = 12.0;
        c.vel = [0.3, 0.0, 0.0];
        assert!((c.max_speed(&w) - 0.6).abs() < 1e-12);
        c.tick(&w, [0.0; 2]);
        assert!((c.vel[0] - 0.3 * 0.975).abs() < 0.01, "{c:?}");
        // Старое поведение остаётся 0.96.
        let mut old = Cart::new([2.5, 0.0625, 0.5], 0.0);
        old.vel = [0.3, 0.0, 0.0];
        old.tick(&w, [0.0; 2]);
        assert!((old.vel[0] - 0.3 * 0.96).abs() < 0.01, "{old:?}");
    }

    #[test]
    fn new_behavior_follows_a_curve_in_one_tick() {
        let mut w = line(3, Kind::Plain);
        w.rails.insert(
            [3, 0, 0],
            Rail {
                shape: Shape::SouthWest,
                kind: Kind::Plain,
            },
        );
        for z in 1..6 {
            w.rails.insert(
                [3, 0, z],
                Rail {
                    shape: Shape::NorthSouth,
                    kind: Kind::Plain,
                },
            );
        }
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        c.improved = true;
        c.max_speed_limit = 40.0;
        c.vel = [1.5, 0.0, 0.0];
        c.tick(&w, [0.0; 2]);
        // Старое поведение ушло бы по x, новое проходит дугу за тик.
        assert!(c.pos[0] > 3.2 && c.pos[2] > 0.8, "{c:?}");
        assert!((c.pos[1] - 0.0625).abs() < 1e-9, "{c:?}");
    }

    #[test]
    fn new_behavior_crosses_several_rails_per_tick() {
        let w = line(20, Kind::Plain);
        let mut c = Cart::new([0.5, 0.0625, 0.5], 0.0);
        c.improved = true;
        c.max_speed_limit = 40.0;
        c.vel = [1.5, 0.0, 0.0];
        let step = c.tick(&w, [0.0; 2]);
        // 1.5 × 0.975 ≈ 1.46 блока; это больше одного рельса.
        let moved = c.pos[0] - 0.5;
        assert!(moved > 1.2 && moved < 1.6, "{moved} {c:?}");
        assert!((c.pos[2] - 0.5).abs() < 1e-9, "{c:?}");
        assert!(step.rails.len() >= 2, "{step:?}");
    }

    #[test]
    fn step_reports_every_rail_it_passes() {
        let mut w = line(10, Kind::Plain);
        w.rails.insert(
            [1, 0, 0],
            Rail {
                shape: Shape::EastWest,
                kind: Kind::Detector,
            },
        );
        let mut c = Cart::new([0.5, 0.0625, 0.5], 0.0);
        c.improved = true;
        c.max_speed_limit = 40.0;
        c.vel = [1.5, 0.0, 0.0];
        let step = c.tick(&w, [0.0; 2]);
        assert!(step.rails.iter().any(|(p, _)| *p == [0, 0, 0]));
        assert!(step.rails.iter().any(|(p, _)| *p == [1, 0, 0]));
    }

    #[test]
    fn new_behavior_climbs_a_slope() {
        let mut w = line(3, Kind::Plain);
        w.rails.insert(
            [3, 0, 0],
            Rail {
                shape: Shape::AscendingEast,
                kind: Kind::Plain,
            },
        );
        for x in 4..20 {
            w.rails.insert(
                [x, 1, 0],
                Rail {
                    shape: Shape::EastWest,
                    kind: Kind::Plain,
                },
            );
        }
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        c.improved = true;
        c.max_speed_limit = 40.0;
        c.vel = [0.8, 0.0, 0.0];
        for _ in 0..10 {
            c.tick(&w, [0.0; 2]);
        }
        assert!(c.pos[0] > 4.0, "{c:?}");
        assert!((c.pos[1] - 1.0625).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn cart_lerp_matches_partial_ticks() {
        let a = [0.0, 1.0, 2.0];
        let b = [2.0, 3.0, 4.0];
        assert_eq!(Cart::lerp_position(a, b, 0.0), a);
        assert_eq!(Cart::lerp_position(a, b, 1.0), b);
        assert_eq!(Cart::lerp_position(a, b, 0.5), [1.0, 2.0, 3.0]);
        assert_eq!(Cart::lerp_position(a, b, -1.0), a);
        assert_eq!(Cart::lerp_position(a, b, 2.0), b);
    }

    #[test]
    fn moving_cart_shares_speed_with_the_one_ahead() {
        let w = line(40, Kind::Plain);
        let mut a = Cart::new([2.5, 0.0625, 0.5], 0.0);
        let mut b = Cart::new([5.5, 0.0625, 0.5], 0.0);
        a.vel = [0.3, 0.0, 0.0];
        let mut hit = false;
        for _ in 0..40 {
            a.tick(&w, [0.0; 2]);
            b.tick(&w, [0.0; 2]);
            let gap = b.pos[0] - a.pos[0];
            if gap < WIDTH + 0.4 {
                push_pair(&mut a, &mut b);
                hit = true;
            }
        }
        assert!(hit);
        // Удар передал скорость: вторая уехала вперёд, первая почти встала.
        assert!(b.pos[0] > 6.5, "{b:?}");
        assert!(b.vel[0] > a.vel[0], "{a:?} {b:?}");
    }

    #[test]
    fn side_by_side_carts_do_not_push() {
        let mut a = Cart::new([0.5, 0.0625, 0.5], 0.0);
        let mut b = Cart::new([0.5, 0.0625, 1.3], 0.0);
        a.vel = [0.2, 0.0, 0.0];
        push_pair(&mut a, &mut b);
        assert_eq!(b.vel, [0.0; 3]);
    }

    #[test]
    fn container_drag_depends_on_fill() {
        // Пустой сундук: 0.98 + 15·0.001 = 0.995 за тик; полный — 0.98.
        for (signal, f) in [(0u8, 0.995f32), (15, 0.98)] {
            let mut c = Cart::new([0.5, 0.0, 0.5], 0.0);
            c.drag = Drag::Container(signal);
            c.vel = [0.1, 0.0, 0.0];
            c.natural_slowdown(false);
            assert!((c.vel[0] - 0.1 * f as f64).abs() < 1e-9, "{signal}: {c:?}");
        }
    }

    #[test]
    fn furnace_push_drives_cart_at_half_speed() {
        let w = line(60, Kind::Plain);
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        c.drag = Drag::Furnace;
        c.push = [2.0, 0.0];
        let x0 = c.pos[0];
        for _ in 0..40 {
            c.tick(&w, [0.0; 2]);
        }
        // Предел печной — половина обычного: 0.2 блока за тик.
        let moved = c.pos[0] - x0;
        assert!(moved > 7.0 && moved <= 8.0 + 1e-9, "{moved}");
        // Тяга повёрнута вдоль скорости и сохранила длину.
        assert!(
            (c.push[0] - 2.0).abs() < 1e-9 && c.push[1].abs() < 1e-9,
            "{c:?}"
        );
    }

    #[test]
    fn unpowered_rail_brakes_and_powered_rail_boosts() {
        let mut w = line(10, Kind::Plain);
        w.rails.insert(
            [5, 0, 0],
            Rail {
                shape: Shape::EastWest,
                kind: Kind::Powered(false),
            },
        );
        let mut c = Cart::new([5.5, 0.0625, 0.5], 0.0);
        c.vel = [0.2, 0.0, 0.0];
        c.tick(&w, [0.0; 2]);
        assert!(c.vel[0] < 0.1, "тормозит: {c:?}");
        w.rails.insert(
            [5, 0, 0],
            Rail {
                shape: Shape::EastWest,
                kind: Kind::Powered(true),
            },
        );
        let mut c = Cart::new([5.5, 0.0625, 0.5], 0.0);
        c.vel = [0.2, 0.0, 0.0];
        c.tick(&w, [0.0; 2]);
        assert!(c.vel[0] > 0.2, "разгоняет: {c:?}");
    }

    #[test]
    fn powered_rail_starts_cart_away_from_a_block() {
        let mut w = line(10, Kind::Plain);
        w.rails.insert(
            [0, 0, 0],
            Rail {
                shape: Shape::EastWest,
                kind: Kind::Powered(true),
            },
        );
        w.solid.push([-1, 0, 0]);
        let mut c = Cart::new([0.5, 0.0625, 0.5], 0.0);
        c.tick(&w, [0.0; 2]);
        assert!(c.vel[0] > 0.0, "{c:?}");
        for _ in 0..10 {
            c.tick(&w, [0.0; 2]);
        }
        assert!(c.pos[0] > 0.6, "{c:?}");
    }

    #[test]
    fn cart_climbs_a_slope_with_its_speed() {
        let mut w = line(3, Kind::Plain);
        w.rails.insert(
            [3, 0, 0],
            Rail {
                shape: Shape::AscendingEast,
                kind: Kind::Plain,
            },
        );
        for x in 4..8 {
            w.rails.insert(
                [x, 1, 0],
                Rail {
                    shape: Shape::EastWest,
                    kind: Kind::Plain,
                },
            );
        }
        let mut c = Cart::new([1.5, 0.0625, 0.5], 0.0);
        c.vel = [0.4, 0.0, 0.0];
        for _ in 0..15 {
            c.tick(&w, [0.0; 2]);
        }
        assert!(c.pos[0] > 4.0 && (c.pos[1] - 1.0625).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn cart_turns_on_a_curve() {
        let mut w = line(3, Kind::Plain);
        w.rails.insert(
            [3, 0, 0],
            Rail {
                shape: Shape::SouthWest,
                kind: Kind::Plain,
            },
        );
        for z in 1..6 {
            w.rails.insert(
                [3, 0, z],
                Rail {
                    shape: Shape::NorthSouth,
                    kind: Kind::Plain,
                },
            );
        }
        let mut c = Cart::new([1.5, 0.0625, 0.5], 0.0);
        c.vel = [0.3, 0.0, 0.0];
        for _ in 0..20 {
            c.tick(&w, [0.0; 2]);
        }
        assert!(c.pos[2] > 2.0 && (c.pos[0] - 3.5).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn rider_intent_nudges_a_stopped_cart() {
        let w = line(5, Kind::Plain);
        let mut c = Cart::new([2.5, 0.0625, 0.5], 0.0);
        c.ridden = true;
        // Взгляд на запад (yaw 90): вперёд — −x.
        let i = move_intent(true, false, false, false, 90.0);
        assert!((i[0] + 1.0).abs() < 1e-9 && i[1].abs() < 1e-9, "{i:?}");
        c.tick(&w, i);
        assert!(c.vel[0] < 0.0, "{c:?}");
    }

    #[test]
    fn cart_off_rails_falls_to_the_ground() {
        let w = World::default();
        let mut c = Cart::new([0.5, 3.0, 0.5], 0.0);
        for _ in 0..40 {
            c.tick(&w, [0.0; 2]);
        }
        assert!(c.on_ground && c.pos[1] == 0.0, "{c:?}");
    }

    #[test]
    fn powered_rail_signal_runs_eight_rails() {
        // Источник у x=0; рельсы 0..12 на восток.
        let at = |p: [i32; 3]| {
            (p[1] == 0 && p[2] == 0 && (0..12).contains(&p[0])).then_some((Shape::EastWest, true))
        };
        let signal = |p: [i32; 3]| p == [0, 0, 0];
        let lit = |x: i32| {
            signal([x, 0, 0])
                || rail_signal([x, 0, 0], Shape::EastWest, true, 0, &at, &signal)
                || rail_signal([x, 0, 0], Shape::EastWest, false, 0, &at, &signal)
        };
        assert!(lit(8));
        assert!(!lit(9));
    }
}
