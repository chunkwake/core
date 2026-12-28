//! Тело бота: движение игрока, как его считает клиент 26.4.1.
//!
//! Повторены `LocalPlayer.aiStep`, `LivingEntity.travel` и `Entity.move` с их
//! порядком действий и точностью (`float` там, где он в игре), поэтому место
//! бота совпадает с местом настоящего клиента при тех же клавишах; это сверяет
//! тест `walks` по записям с клиента.
//!
//! Не считаются: транспорт, элитры, толчки от мобов, столкновения с лодками и
//! шалкерами, граница мира, поршни и смерть.

use crate::terrain::{Facts, Special, Terrain, normalize};
use chunkwake_mechanics::fluids::Kind;
use std::collections::HashMap;
use std::sync::LazyLock;

pub type Vec3 = [f64; 3];
/// Рамка: нижний угол, затем верхний.
pub type Aabb = [f64; 6];

/// Клавиши и взгляд одного тика.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub shift: bool,
    pub sprint: bool,
    pub yaw: f32,
    pub pitch: f32,
}

impl Keys {
    /// `"up,sprint"`: имена через запятую, лишнее не замечается.
    pub fn parse(names: &str, yaw: f32, pitch: f32) -> Self {
        let has = |key: &str| names.split(',').any(|name| name == key);
        Self {
            up: has("up"),
            down: has("down"),
            left: has("left"),
            right: has("right"),
            jump: has("jump"),
            shift: has("shift"),
            sprint: has("sprint"),
            yaw,
            pitch,
        }
    }

    /// Байт пакета `player_input`.
    pub fn bits(&self) -> u8 {
        [
            self.up,
            self.down,
            self.left,
            self.right,
            self.jump,
            self.shift,
            self.sprint,
        ]
        .iter()
        .enumerate()
        .fold(0, |bits, (i, &on)| bits | u8::from(on) << i)
    }

    /// `KeyboardInput.tick`: влево и вперёд, по диагонали единичной длины.
    fn vector(&self) -> [f32; 2] {
        let side = |a: bool, b: bool| f32::from(i8::from(a) - i8::from(b));
        let (x, y) = (side(self.left, self.right), side(self.up, self.down));
        let length = (x * x + y * y).sqrt();
        if length < 1.0e-4 {
            [0.0; 2]
        } else {
            [x / length, y / length]
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pose {
    Standing,
    Crouching,
    Swimming,
}

impl Pose {
    /// Высота рамки и глаз.
    fn size(self) -> (f32, f32) {
        match self {
            Pose::Standing => (1.8, 1.62),
            Pose::Crouching => (1.5, 1.27),
            Pose::Swimming => (0.6, 0.4),
        }
    }
}

/// Атрибут: основа и модификаторы `(имя, величина, операция)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attribute {
    pub base: f64,
    pub modifiers: Vec<(String, f64, i32)>,
}

impl Attribute {
    /// `AttributeInstance.calculateValue` без ограничений диапазона.
    fn value(&self) -> f64 {
        let of = |op: i32| self.modifiers.iter().filter(move |m| m.2 == op);
        let base = of(0).fold(self.base, |sum, m| sum + m.1);
        let raised = of(1).fold(base, |sum, m| sum + base * m.1);
        of(2).fold(raised, |value, m| value * (1.0 + m.1))
    }
}

/// Возможности игрока из `player_abilities`.
#[derive(Clone, Copy, Debug)]
pub struct Abilities {
    pub flying: bool,
    pub may_fly: bool,
    pub fly_speed: f32,
}

/// Что считает `EntityFluidInteraction` за тик.
#[derive(Clone, Copy, Default, Debug)]
struct Wet {
    height: f64,
    eyes: bool,
}

const SPRINT: &str = "minecraft:sprinting";
const WIDTH: f32 = 0.6;
/// Сдвиг `0.35` ширины из `moveTowardsClosestSpace`.
const CORNER: f64 = 0.35;
const EPS: f64 = 1.0e-7;

static SIN: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..65536)
        .map(|i| (f64::from(i) / 10_430.378_350_470_453).sin() as f32)
        .collect()
});

/// `Mth.sin`.
fn sin(v: f64) -> f32 {
    let at = |v: f64| SIN[((v * 10_430.378_350_470_453 + 0.5) as i64 & 65535) as usize];
    if v >= 0.0 { at(v) } else { -at(-v) }
}

/// `Mth.cos`.
fn cos(v: f64) -> f32 {
    SIN[((v.abs() * 10_430.378_350_470_453 + 16384.0 + 0.5) as i64 & 65535) as usize]
}

fn radians(degrees: f32) -> f64 {
    f64::from(degrees * (std::f64::consts::PI / 180.0) as f32)
}

fn length_sqr(v: Vec3) -> f64 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

fn floor(v: f64) -> i32 {
    v.floor() as i32
}

fn cell_of(p: Vec3) -> [i32; 3] {
    p.map(floor)
}

fn shifted(b: &Aabb, by: Vec3) -> Aabb {
    std::array::from_fn(|i| b[i] + by[i % 3])
}

/// `AABB.expandTowards`.
fn expanded(b: &Aabb, by: Vec3) -> Aabb {
    std::array::from_fn(|i| {
        let grow = by[i % 3];
        if (i < 3) == (grow < 0.0) {
            b[i] + grow
        } else {
            b[i]
        }
    })
}

fn deflated(b: &Aabb, by: f64) -> Aabb {
    std::array::from_fn(|i| if i < 3 { b[i] + by } else { b[i] - by })
}

fn overlap(a: &Aabb, b: &Aabb, eps: f64) -> bool {
    (0..3).all(|i| a[i + 3].min(b[i + 3]) - a[i].max(b[i]) > eps)
}

/// Все клетки рамки: `floor(низ)..=floor(верх)`.
fn cells(b: &Aabb) -> impl Iterator<Item = [i32; 3]> + use<> {
    let (lo, hi): ([i32; 3], [i32; 3]) = (
        std::array::from_fn(|i| floor(b[i])),
        std::array::from_fn(|i| floor(b[i + 3])),
    );
    (lo[0]..=hi[0]).flat_map(move |x| {
        (lo[1]..=hi[1]).flat_map(move |y| (lo[2]..=hi[2]).map(move |z| [x, y, z]))
    })
}

/// `Shapes.collide` по одной оси.
fn collide_axis(moving: &Aabb, shapes: &[Vec<Aabb>], axis: usize, mut distance: f64) -> f64 {
    for shape in shapes {
        if distance.abs() < EPS {
            return 0.0;
        }
        for b in shape {
            let beside = |i: usize| b[i + 3] > moving[i] + EPS && b[i] < moving[i + 3] - EPS;
            if !beside((axis + 1) % 3) || !beside((axis + 2) % 3) {
                continue;
            }
            if distance > 0.0 {
                let gap = b[axis] - moving[axis + 3];
                if gap >= -EPS {
                    distance = distance.min(gap);
                }
            } else {
                let gap = b[axis + 3] - moving[axis];
                if gap <= EPS {
                    distance = distance.max(gap);
                }
            }
        }
    }
    distance
}

/// `Entity.collideWithShapes`: сначала высота, затем большая из X и Z.
fn collide(movement: Vec3, moving: &Aabb, shapes: &[Vec<Aabb>]) -> Vec3 {
    if shapes.is_empty() {
        return movement;
    }
    let mut done = [0.0; 3];
    let order = if movement[0].abs() < movement[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    };
    for axis in order {
        if movement[axis] != 0.0 {
            done[axis] = collide_axis(&shifted(moving, done), shapes, axis, movement[axis]);
        }
    }
    done
}

pub struct Body {
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub horizontal_collision: bool,
    pub sprinting: bool,
    pub swimming: bool,
    /// `LocalPlayer.crouching`: присел на самом деле, а не просто держит клавишу.
    pub crouching: bool,
    pub pose: Pose,
    pub abilities: Abilities,
    pub attributes: HashMap<String, Attribute>,
    /// Эффекты: имя → уровень с нуля.
    pub effects: HashMap<String, i32>,
    pub food: i32,
    /// Кожаные ботинки: по рыхлому снегу можно ходить.
    pub leather_boots: bool,
    /// Лава в Незере течёт быстрее.
    pub fast_lava: bool,
    /// Возможности поменял сам игрок: их надо отправить серверу.
    pub abilities_changed: bool,
    pub fall_distance: f64,
    keys: Keys,
    minor_collision: bool,
    support: Option<[i32; 3]>,
    /// `onGroundNoBlocks`.
    ground_unknown: bool,
    stuck: Vec3,
    old_pos: Vec3,
    path: Option<(Vec3, Vec3, Vec3)>,
    water: Wet,
    lava: Wet,
    was_underwater: bool,
    in_snow: bool,
    was_in_snow: bool,
    jump_delay: u8,
    sprint_window: u8,
    fly_window: u8,
    /// `xxa` и `zza`.
    push: [f32; 2],
}

impl Body {
    pub fn new(pos: Vec3) -> Self {
        let base = |name: &str, base: f64| {
            let attribute = Attribute {
                base,
                modifiers: Vec::new(),
            };
            (format!("minecraft:{name}"), attribute)
        };
        Self {
            pos,
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
            horizontal_collision: false,
            sprinting: false,
            swimming: false,
            crouching: false,
            pose: Pose::Standing,
            abilities: Abilities {
                flying: false,
                may_fly: false,
                fly_speed: 0.05,
            },
            attributes: HashMap::from([
                base("movement_speed", f64::from(0.1f32)),
                base("sneaking_speed", 0.3),
                base("jump_strength", f64::from(0.42f32)),
                base("gravity", 0.08),
                base("step_height", 0.6),
                base("water_movement_efficiency", 0.0),
                base("movement_efficiency", 0.0),
                base("friction_modifier", 1.0),
                base("air_drag_modifier", 1.0),
                base("scale", 1.0),
            ]),
            effects: HashMap::new(),
            food: 20,
            leather_boots: false,
            fast_lava: false,
            abilities_changed: false,
            fall_distance: 0.0,
            keys: Keys::default(),
            minor_collision: false,
            support: None,
            ground_unknown: false,
            stuck: [0.0; 3],
            old_pos: pos,
            path: None,
            water: Wet::default(),
            lava: Wet::default(),
            was_underwater: false,
            in_snow: false,
            was_in_snow: false,
            jump_delay: 0,
            sprint_window: 0,
            fly_window: 0,
            push: [0.0; 2],
        }
    }

    /// Один тик клиента.
    pub fn tick(&mut self, world: &Terrain, keys: Keys) {
        self.begin(world);
        self.finish(world, keys);
    }

    /// Начало тика — до опроса клавиш: течение, плавание, присед.
    pub fn begin(&mut self, w: &Terrain) {
        self.old_pos = self.pos;
        self.was_underwater = self.water.eyes;
        self.was_in_snow = std::mem::take(&mut self.in_snow);
        self.update_fluids(w);
        self.update_swimming(w);
        if self.fly_window > 0 {
            self.fly_window -= 1;
        }
        self.sprint_window = self.sprint_window.saturating_sub(1);
        self.crouching = !self.abilities.flying
            && !self.swimming
            && self.fits(w, Pose::Crouching)
            && (self.keys.shift || !self.fits(w, Pose::Standing));
    }

    /// Остальная часть тика с новыми клавишами.
    pub fn finish(&mut self, w: &Terrain, keys: Keys) {
        let before = std::mem::replace(&mut self.keys, keys);
        (self.yaw, self.pitch) = (keys.yaw, keys.pitch);
        let forward = |k: &Keys| k.vector()[1] > 1.0e-5;
        for (dx, dz) in [(-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (1.0, 1.0)] {
            let side = f64::from(self.width()) * CORNER;
            self.squeeze_out(w, self.pos[0] + dx * side, self.pos[2] + dz * side);
        }
        if before.shift || keys.down {
            self.sprint_window = 0;
        }
        if self.can_start_sprinting() {
            if !forward(&before) {
                if self.sprint_window > 0 {
                    self.sprinting = true;
                } else {
                    // Настройка `sprintWindow` по умолчанию.
                    self.sprint_window = 7;
                }
            }
            if keys.sprint {
                self.sprinting = true;
            }
        }
        if self.sprinting {
            let stop = if self.swimming {
                !self.sprint_possible(true)
                    || self.water.height <= 0.0
                    || !forward(&keys) && !self.on_ground && !keys.shift
            } else {
                !self.sprint_possible(self.abilities.flying)
                    || !forward(&keys)
                    || self.horizontal_collision && !self.minor_collision
            };
            if stop {
                self.sprinting = false;
            }
        }
        if self.abilities.may_fly && !before.jump && keys.jump {
            if self.fly_window == 0 {
                self.fly_window = 7;
            } else if !self.swimming {
                self.abilities.flying = !self.abilities.flying;
                if self.abilities.flying && self.on_ground {
                    self.jump(w);
                }
                self.abilities_changed = true;
                self.fly_window = 0;
            }
        }
        if self.water.height > 0.0 && keys.shift && !self.abilities.flying {
            self.vel[1] += f64::from(-0.04f32);
        }
        if self.abilities.flying {
            let way = i8::from(keys.jump) - i8::from(keys.shift);
            if way != 0 {
                self.vel[1] += f64::from(f32::from(way) * self.abilities.fly_speed * 3.0);
            }
            self.fall_distance = 0.0;
        }
        self.live(w);
        if self.on_ground && self.abilities.flying {
            self.abilities.flying = false;
            self.abilities_changed = true;
        }
        self.update_pose(w);
    }

    /// `LivingEntity.aiStep`.
    fn live(&mut self, w: &Terrain) {
        self.jump_delay = self.jump_delay.saturating_sub(1);
        if self.vel[0] * self.vel[0] + self.vel[2] * self.vel[2] < 9.0e-6 {
            (self.vel[0], self.vel[2]) = (0.0, 0.0);
        }
        if self.vel[1].abs() < 0.003 {
            self.vel[1] = 0.0;
        }
        self.push = self.modified_input();
        if self.keys.jump && !self.abilities.flying {
            let deep = if self.on_ground {
                self.jump_threshold()
            } else {
                0.0
            };
            if self.water.height > deep || self.lava.height > deep {
                self.vel[1] += f64::from(0.04f32);
            } else if self.on_ground && self.jump_delay == 0 {
                self.jump(w);
                self.jump_delay = 10;
            }
        } else {
            self.jump_delay = 0;
        }
        if self.effects.contains_key("minecraft:slow_falling")
            || self.effects.contains_key("minecraft:levitation")
        {
            self.fall_distance = 0.0;
        }
        self.path = None;
        self.travel(w);
        self.touch_blocks(w);
    }

    /// Значение атрибута; бег на клиенте — свой модификатор скорости.
    pub fn attribute(&self, name: &str) -> f64 {
        self.attributes
            .get(&format!("minecraft:{name}"))
            .map_or(0.0, Attribute::value)
    }

    fn speed(&self) -> f32 {
        let mut speed = self
            .attributes
            .get("minecraft:movement_speed")
            .cloned()
            .unwrap_or_default();
        speed.modifiers.retain(|m| m.0 != SPRINT);
        if self.sprinting {
            speed.modifiers.push((SPRINT.into(), f64::from(0.3f32), 2));
        }
        speed.value() as f32
    }

    fn gravity(&self) -> f64 {
        let gravity = self.attribute("gravity");
        if self.vel[1] <= 0.0 && self.effects.contains_key("minecraft:slow_falling") {
            gravity.min(0.01)
        } else {
            gravity
        }
    }

    fn width(&self) -> f32 {
        WIDTH * self.attribute("scale") as f32
    }

    fn frame(&self, pose: Pose, at: Vec3) -> Aabb {
        let scale = self.attribute("scale") as f32;
        let (half, height) = (
            f64::from(WIDTH * scale / 2.0),
            f64::from(pose.size().0 * scale),
        );
        [
            at[0] - half,
            at[1],
            at[2] - half,
            at[0] + half,
            at[1] + height,
            at[2] + half,
        ]
    }

    /// Рамка игрока сейчас.
    pub fn bounds(&self) -> Aabb {
        self.frame(self.pose, self.pos)
    }

    fn eye_height(&self) -> f32 {
        self.pose.size().1 * self.attribute("scale") as f32
    }

    fn jump_threshold(&self) -> f64 {
        if self.eye_height() < 0.4 { 0.0 } else { 0.4 }
    }

    /// Коробки блока для этого игрока: леса и рыхлый снег зависят от того,
    /// где он и что делает.
    fn shape(&self, w: &Terrain, p: [i32; 3], facts: Facts, state: u32) -> Vec<Aabb> {
        let above = |top: f64| self.pos[1] > f64::from(p[1]) + top - f64::from(1.0e-5f32);
        let boxes: &[Aabb] = match facts.special {
            Special::Scaffolding => {
                const LEG: f64 = 0.125;
                const STABLE: &[Aabb] = &[
                    [0.0, 0.875, 0.0, 1.0, 1.0, 1.0],
                    [0.0, 0.0, 0.0, LEG, 1.0, LEG],
                    [1.0 - LEG, 0.0, 0.0, 1.0, 1.0, LEG],
                    [0.0, 0.0, 1.0 - LEG, LEG, 1.0, 1.0],
                    [1.0 - LEG, 0.0, 1.0 - LEG, 1.0, 1.0, 1.0],
                ];
                let is = |key, value| w.book.placement.prop(state, key) == Some(value);
                if above(1.0) && !self.keys.shift {
                    STABLE
                } else if !is("distance", "0") && is("bottom", "true") && above(0.0) {
                    &[[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]]
                } else {
                    &[]
                }
            }
            Special::PowderSnow => {
                const FALLING: &[Aabb] = &[[0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0]];
                if self.fall_distance > 2.5 {
                    FALLING
                } else if self.leather_boots && above(1.0) && !self.keys.shift {
                    &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]
                } else {
                    &[]
                }
            }
            _ => w.book.physics.boxes_of(state),
        };
        let at = p.map(f64::from);
        boxes.iter().map(|b| shifted(b, at)).collect()
    }

    /// `BlockCollisions`: формы блоков, задетые рамкой, с их клетками.
    fn collisions(
        &self,
        w: &Terrain,
        near: &Aabb,
        suffocating: bool,
    ) -> Vec<([i32; 3], Vec<Aabb>)> {
        // Забор выше своей клетки, поэтому и ряд снизу.
        let mut wide = deflated(near, -EPS);
        wide[1] -= 1.0;
        cells(&wide)
            .filter_map(|p| {
                let state = w.block(p);
                if state == 0 {
                    return None;
                }
                let facts = w.book.facts(state);
                if suffocating && !facts.suffocating {
                    return None;
                }
                let shape = self.shape(w, p, facts, state);
                let hit = match shape.as_slice() {
                    // Полный куб игра проверяет без допуска.
                    [one] if (0..3).all(|i| one[i + 3] - one[i] == 1.0) => overlap(one, near, 0.0),
                    parts => parts.iter().any(|b| overlap(b, near, EPS)),
                };
                hit.then_some((p, shape))
            })
            .collect()
    }

    fn shapes(&self, w: &Terrain, near: &Aabb) -> Vec<Vec<Aabb>> {
        let hits = self.collisions(w, near, false);
        hits.into_iter().map(|(_, shape)| shape).collect()
    }

    fn free(&self, w: &Terrain, near: &Aabb) -> bool {
        self.collisions(w, near, false).is_empty()
    }

    fn fits(&self, w: &Terrain, pose: Pose) -> bool {
        self.free(w, &deflated(&self.frame(pose, self.pos), EPS))
    }

    /// `EntityFluidInteraction.update` и снос течением.
    fn update_fluids(&mut self, w: &Terrain) {
        (self.water, self.lava) = (Wet::default(), Wet::default());
        let near = deflated(&self.bounds(), 0.001);
        let eye = self.pos[1] + f64::from(self.eye_height());
        let column = [floor(self.pos[0]), floor(self.pos[2])];
        // Толчок воды и лавы: высота, сумма, число клеток.
        let mut current = [(0.0f64, [0.0f64; 3], 0u32); 2];
        let touched: [std::ops::Range<i32>; 3] =
            std::array::from_fn(|i| floor(near[i])..near[i + 3].ceil() as i32);
        for x in touched[0].clone() {
            for y in touched[1].clone() {
                for z in touched[2].clone() {
                    let p = [x, y, z];
                    let Some(fluid) = w.fluid(p) else { continue };
                    let bottom = f64::from(y);
                    let top = bottom + f64::from(w.fluid_height(p, fluid));
                    if top < near[1] {
                        continue;
                    }
                    let (wet, flow) = match fluid.kind {
                        Kind::Water => (&mut self.water, &mut current[0]),
                        Kind::Lava => (&mut self.lava, &mut current[1]),
                    };
                    if [x, z] == column && eye >= bottom {
                        // `getHeightForCamera`: под крышкой источник полный.
                        let lid = fluid.source && w.facts([x, y + 1, z]).sturdy & 1 == 1;
                        let height = if lid { 1.0 } else { top - bottom };
                        wet.eyes |= eye <= bottom + height;
                    }
                    wet.height = wet.height.max(top - self.pos[1]);
                    let mut way = w.flow(p, fluid);
                    flow.0 = flow.0.max(wet.height);
                    if flow.0 < 0.4 {
                        way = way.map(|c| c * flow.0);
                    }
                    flow.1 = std::array::from_fn(|i| flow.1[i] + way[i]);
                    flow.2 += 1;
                }
            }
        }
        if self.abilities.flying {
            return;
        }
        let mut push = [0.0; 3];
        let lava = if self.fast_lava {
            0.007
        } else {
            0.002_333_333_333_333_333_5
        };
        for ((_, sum, count), scale) in current.into_iter().zip([0.014, lava]) {
            if count != 0 && length_sqr(sum) >= f64::from(1.0e-5f32) {
                let mean = 1.0 / f64::from(count);
                push = std::array::from_fn(|i| push[i] + sum[i] * mean * scale);
            }
        }
        let after = [self.vel[0] + push[0], self.vel[2] + push[2]];
        let strength = length_sqr(push).sqrt();
        const LEAST: f64 = 0.004_500_000_000_000_000_5;
        if after[0] * after[0] + after[1] * after[1] < 9.0e-6
            && strength > f64::from(1.0e-5f32)
            && strength < LEAST
        {
            push = normalize(push).map(|c| c * LEAST);
        }
        self.vel = std::array::from_fn(|i| self.vel[i] + push[i]);
    }

    fn update_swimming(&mut self, w: &Terrain) {
        self.swimming = !self.abilities.flying
            && self.sprinting
            && if self.swimming {
                self.water.height > 0.0
            } else {
                self.water.eyes
                    && w.fluid(cell_of(self.pos))
                        .is_some_and(|f| f.kind == Kind::Water)
            };
    }

    /// `LocalPlayer.moveTowardsClosestSpace`: из стены к ближней пустой клетке.
    fn squeeze_out(&mut self, w: &Terrain, x: f64, z: f64) {
        let own = self.bounds();
        let blocked = |body: &Self, x: i32, z: i32| {
            let (x, z) = (f64::from(x), f64::from(z));
            let area = [x, own[1], z, x + 1.0, own[4], z + 1.0];
            !body.collisions(w, &deflated(&area, EPS), true).is_empty()
        };
        let (cx, cz) = (floor(x), floor(z));
        if !blocked(self, cx, cz) {
            return;
        }
        let (dx, dz) = (x - f64::from(cx), z - f64::from(cz));
        let mut best: Option<(f64, [i32; 2])> = None;
        for (way, distance) in [
            ([-1, 0], dx),
            ([1, 0], 1.0 - dx),
            ([0, -1], dz),
            ([0, 1], 1.0 - dz),
        ] {
            if best.is_none_or(|b| distance < b.0) && !blocked(self, cx + way[0], cz + way[1]) {
                best = Some((distance, way));
            }
        }
        if let Some((_, [x, z])) = best {
            if x != 0 {
                self.vel[0] = 0.1 * f64::from(x);
            } else {
                self.vel[2] = 0.1 * f64::from(z);
            }
        }
    }

    fn sprint_possible(&self, shallow: bool) -> bool {
        (self.food > 6 || self.abilities.may_fly)
            && !self.effects.contains_key("minecraft:blindness")
            && (shallow || self.water.height <= 0.0 || self.was_underwater)
    }

    /// `isMovingSlowly`: присел или ползёт.
    fn slow(&self) -> bool {
        self.crouching || self.pose == Pose::Swimming && self.water.height <= 0.0
    }

    fn can_start_sprinting(&self) -> bool {
        !self.sprinting
            && self.keys.vector()[1] > 1.0e-5
            && self.sprint_possible(self.abilities.flying)
            && (!self.slow() || self.water.eyes)
    }

    /// `LocalPlayer.modifyInput`.
    fn modified_input(&self) -> [f32; 2] {
        let input = self.keys.vector();
        if input == [0.0; 2] {
            return input;
        }
        let mut input = input.map(|c| c * 0.98);
        if self.slow() {
            let slow = self.attribute("sneaking_speed") as f32;
            input = input.map(|c| c * slow);
        }
        let length = (input[0] * input[0] + input[1] * input[1]).sqrt();
        if length <= 0.0 {
            return input;
        }
        let way = input.map(|c| c * (1.0 / length));
        let (x, y) = (way[0].abs(), way[1].abs());
        let tan = if y > x { x / y } else { y / x };
        let square = (1.0 + tan * tan).sqrt();
        way.map(|c| c * (length * square).min(1.0))
    }

    fn jump(&mut self, w: &Terrain) {
        let boost = self
            .effects
            .get("minecraft:jump_boost")
            .map_or(0.0, |&level| 0.1f32 * (level as f32 + 1.0));
        let here = w.book.physics.jump[w.block(cell_of(self.pos)) as usize];
        let factor = if here == 1.0 {
            w.book.physics.jump[w.block(self.below(w, 0.500001)) as usize]
        } else {
            here
        };
        let power = self.attribute("jump_strength") as f32 * factor + boost;
        if power <= 1.0e-5 {
            return;
        }
        self.vel[1] = f64::from(power).max(self.vel[1]);
        if self.sprinting {
            let angle = radians(self.yaw);
            self.vel[0] += f64::from(-sin(angle)) * 0.2;
            self.vel[2] += f64::from(cos(angle)) * 0.2;
        }
    }

    /// `Entity.getOnPos`: блок под ногами на глубине `offset`.
    fn below(&self, w: &Terrain, offset: f32) -> [i32; 3] {
        let y = floor(self.pos[1] - f64::from(offset));
        match self.support {
            Some(p) if offset <= 1.0e-5 => p,
            Some(p) => {
                let facts = w.facts(p);
                // Калитка и стена держат на любой глубине, забор — до половины.
                let name = w.book.placement.name(w.block(p)).unwrap_or("");
                let fence = name.ends_with("_fence");
                if facts.tall && (!fence || offset <= 0.5) {
                    p
                } else {
                    [p[0], y, p[2]]
                }
            }
            None => [floor(self.pos[0]), y, floor(self.pos[2])],
        }
    }

    /// `Entity.checkSupportingBlock`.
    fn find_support(&mut self, w: &Terrain, movement: Vec3) {
        if !self.on_ground {
            self.ground_unknown = false;
            self.support = None;
            return;
        }
        let b = self.bounds();
        let feet = [b[0], b[1] - 1.0e-6, b[2], b[3], b[1], b[5]];
        let nearest = |area: &Aabb| {
            let mut best: Option<(f64, [i32; 3])> = None;
            for (p, _) in self.collisions(w, area, false) {
                let away = (0..3)
                    .map(|i| (f64::from(p[i]) + 0.5 - self.pos[i]).powi(2))
                    .sum::<f64>();
                // `Vec3i.compareTo`: высота, затем Z, затем X.
                let key = |p: [i32; 3]| (p[1], p[2], p[0]);
                if best.is_none_or(|(d, q)| away < d || away == d && key(q) < key(p)) {
                    best = Some((away, p));
                }
            }
            best.map(|b| b.1)
        };
        let mut found = nearest(&feet);
        if found.is_some() || self.ground_unknown {
            self.support = found;
        } else {
            found = nearest(&shifted(&feet, [-movement[0], 0.0, -movement[2]]));
            self.support = found;
        }
        self.ground_unknown = found.is_none();
    }

    fn climbing(&self, w: &Terrain) -> bool {
        if self.abilities.flying {
            return false;
        }
        let p = cell_of(self.pos);
        if w.facts(p).climbable {
            return true;
        }
        let of = |p| w.block(p);
        let pl = &w.book.placement;
        let (here, under) = (of(p), of([p[0], p[1] - 1, p[2]]));
        pl.name(here).is_some_and(|n| n.ends_with("_trapdoor"))
            && pl.prop(here, "open") == Some("true")
            && pl.name(under) == Some("minecraft:ladder")
            && pl.prop(under, "facing") == pl.prop(here, "facing")
    }

    /// `Entity.moveRelative`.
    fn accelerate(&mut self, speed: f32) {
        let input = [f64::from(self.push[0]), 0.0, f64::from(self.push[1])];
        let length = length_sqr(input);
        if length < 1.0e-7 {
            return;
        }
        let input = if length > 1.0 {
            normalize(input)
        } else {
            input
        };
        let [x, _, z] = input.map(|c| c * f64::from(speed));
        let angle = radians(self.yaw);
        let (sin, cos) = (f64::from(sin(angle)), f64::from(cos(angle)));
        self.vel[0] += x * cos - z * sin;
        self.vel[2] += z * cos + x * sin;
    }

    /// `Player.travel`.
    fn travel(&mut self, w: &Terrain) {
        if self.swimming {
            // `getLookAngle().y`.
            let look = f64::from(-sin(radians(self.pitch)));
            let pull = if look < -0.2 { 0.085 } else { 0.06 };
            let above = [self.pos[0], self.pos[1] + 1.0 - 0.1, self.pos[2]];
            if look <= 0.0 || self.keys.jump || w.fluid(cell_of(above)).is_some() {
                self.vel[1] += (look - self.vel[1]) * pull;
            }
        }
        let before = self.vel[1];
        if self.abilities.flying {
            self.travel_air(w);
            self.vel[1] = before * 0.6;
        } else if self.water.height > 0.0 {
            self.travel_water(w);
        } else if self.lava.height > 0.0 {
            self.travel_lava(w);
        } else {
            self.travel_air(w);
        }
    }

    fn travel_air(&mut self, w: &Terrain) {
        // `computeModifiedFriction`.
        let modified = |friction: f32, by: f32| (1.0 - (1.0 - friction) * by).clamp(0.0, 1.0);
        let under = self.below(w, 0.500001);
        let ground = if self.on_ground {
            let own = w.book.physics.friction[w.block(under) as usize];
            modified(own, self.attribute("friction_modifier") as f32)
        } else {
            1.0
        };
        let speed = if self.on_ground {
            let speed = self.speed();
            if f64::from(ground) > 0.6 {
                speed * (0.21600002 / (ground * ground * ground))
            } else {
                speed
            }
        } else if self.abilities.flying {
            self.abilities.fly_speed * if self.sprinting { 2.0 } else { 1.0 }
        } else if self.sprinting {
            0.025999999
        } else {
            0.02
        };
        self.accelerate(speed);
        if self.climbing(w) {
            self.fall_distance = 0.0;
            let most = f64::from(0.15f32);
            self.vel[0] = self.vel[0].clamp(-most, most);
            self.vel[2] = self.vel[2].clamp(-most, most);
            self.vel[1] = self.vel[1].max(-most);
            let scaffolding = w.facts(cell_of(self.pos)).special == Special::Scaffolding;
            if self.vel[1] < 0.0 && !scaffolding && self.keys.shift {
                self.vel[1] = 0.0;
            }
        }
        self.shift(w, self.vel);
        if (self.horizontal_collision || self.keys.jump)
            && (self.climbing(w) || self.was_in_snow && self.leather_boots)
        {
            self.vel[1] = 0.2;
        }
        if let Some(&level) = self.effects.get("minecraft:levitation") {
            self.vel[1] += (0.05 * f64::from(level + 1) - self.vel[1]) * 0.2;
        } else if w.has_chunk(under[0] >> 4, under[2] >> 4) {
            self.vel[1] -= self.gravity();
        } else {
            self.vel[1] = -0.1;
        }
        let by = self.attribute("air_drag_modifier") as f32;
        let friction = f64::from(ground * modified(0.91, by));
        self.vel[0] *= friction;
        self.vel[1] *= f64::from(modified(0.98, by));
        self.vel[2] *= friction;
    }

    fn travel_water(&mut self, w: &Terrain) {
        const DRAG: f32 = 0.8;
        let (falling, height, gravity) = (self.vel[1] <= 0.0, self.pos[1], self.gravity());
        let mut slow = if self.sprinting { 0.9 } else { DRAG };
        let mut speed = 0.02f32;
        let mut walker = self.attribute("water_movement_efficiency") as f32;
        if !self.on_ground {
            walker *= 0.5;
        }
        if walker > 0.0 {
            slow += (0.54600006 - slow) * walker;
            speed += (self.speed() - speed) * walker;
        }
        if self.effects.contains_key("minecraft:dolphins_grace") {
            slow = 0.96;
        }
        self.accelerate(speed);
        self.shift(w, self.vel);
        if self.horizontal_collision && self.climbing(w) {
            self.vel[1] = 0.2;
        }
        self.vel[0] *= f64::from(slow);
        self.vel[1] *= f64::from(DRAG);
        self.vel[2] *= f64::from(slow);
        self.sink(gravity, falling);
        self.leap_out(w, height);
    }

    fn travel_lava(&mut self, w: &Terrain) {
        const DRAG: f64 = 0.5;
        let (falling, height, gravity) = (self.vel[1] <= 0.0, self.pos[1], self.gravity());
        self.accelerate(0.02);
        self.shift(w, self.vel);
        if self.lava.height > self.jump_threshold() {
            self.vel = self.vel.map(|c| c * DRAG);
        } else {
            self.vel[0] *= DRAG;
            self.vel[1] *= f64::from(0.8f32);
            self.vel[2] *= DRAG;
            self.sink(gravity, falling);
        }
        if gravity != 0.0 {
            self.vel[1] += -gravity / 4.0;
        }
        self.leap_out(w, height);
    }

    /// `getFluidFallingAdjustedMovement`.
    fn sink(&mut self, gravity: f64, falling: bool) {
        if gravity == 0.0 || self.sprinting {
            return;
        }
        let y = self.vel[1];
        let slow = falling && (y - 0.005).abs() >= 0.003 && (y - gravity / 16.0).abs() < 0.003;
        self.vel[1] = if slow { -0.003 } else { y - gravity / 16.0 };
    }

    /// `jumpOutOfFluid`: на берег.
    fn leap_out(&mut self, w: &Terrain, height: f64) {
        if !(self.keys.jump || self.swimming) || !self.horizontal_collision {
            return;
        }
        let up = self.vel[1] + f64::from(0.6f32) - self.pos[1] + height;
        let target = shifted(&self.bounds(), [self.vel[0], up, self.vel[2]]);
        // `containsAnyLiquid`: клетки рамки с округлением вверх.
        let dry = (floor(target[0])..target[3].ceil() as i32).all(|x| {
            (floor(target[1])..target[4].ceil() as i32).all(|y| {
                (floor(target[2])..target[5].ceil() as i32).all(|z| w.fluid([x, y, z]).is_none())
            })
        });
        if dry && self.free(w, &target) {
            self.vel[1] = f64::from(0.3f32);
        }
    }

    /// `Player.maybeBackOffFromEdge`: присевший не сходит с края.
    fn hold_edge(&self, w: &Terrain, delta: Vec3) -> Vec3 {
        let step = self.attribute("step_height") as f32;
        let fall = |x: f64, z: f64, depth: f64| {
            let b = self.bounds();
            let area = [
                b[0] + EPS + x,
                b[1] - depth - EPS,
                b[2] + EPS + z,
                b[3] - EPS + x,
                b[1],
                b[5] - EPS + z,
            ];
            self.free(w, &area)
        };
        let deep = f64::from(step);
        if self.abilities.flying
            || delta[1] > 0.0
            || !self.keys.shift
            || !(self.on_ground
                || self.fall_distance < deep && !fall(0.0, 0.0, deep - self.fall_distance))
        {
            return delta;
        }
        const STEP: f64 = 0.05;
        let shorter = |d: f64| {
            if d.abs() <= STEP {
                0.0
            } else {
                d - d.signum() * STEP
            }
        };
        let [mut x, y, mut z] = delta;
        while x != 0.0 && fall(x, 0.0, deep) {
            x = shorter(x);
        }
        while z != 0.0 && fall(0.0, z, deep) {
            z = shorter(z);
        }
        while x != 0.0 && z != 0.0 && fall(x, z, deep) {
            (x, z) = (shorter(x), shorter(z));
        }
        [x, y, z]
    }

    /// `Entity.collide`: столкновение и подъём на ступеньку.
    fn collided(&self, w: &Terrain, movement: Vec3) -> Vec3 {
        let own = self.bounds();
        if length_sqr(movement) == 0.0 {
            return movement;
        }
        let plain = collide(movement, &own, &self.shapes(w, &expanded(&own, movement)));
        let hit: [bool; 3] = std::array::from_fn(|i| movement[i] != plain[i]);
        let landed = hit[1] && movement[1] < 0.0;
        let step = self.attribute("step_height") as f32;
        if step <= 0.0 || !(landed || self.on_ground) || !(hit[0] || hit[2]) {
            return plain;
        }
        let ground = if landed {
            shifted(&own, [0.0, plain[1], 0.0])
        } else {
            own
        };
        let mut near = expanded(&ground, [movement[0], f64::from(step), movement[2]]);
        if !landed {
            near[1] += f64::from(-1.0e-5f32);
        }
        let shapes = self.shapes(w, &near);
        let mut heights: Vec<f32> = shapes
            .iter()
            .flatten()
            .flat_map(|b| [b[1], b[4]])
            .map(|y| (y - ground[1]) as f32)
            .filter(|&h| h >= 0.0 && h != plain[1] as f32 && h <= step)
            .collect();
        heights.sort_by(f32::total_cmp);
        heights.dedup();
        let flat = |v: Vec3| v[0] * v[0] + v[2] * v[2];
        for height in heights {
            let raised = collide(
                [movement[0], f64::from(height), movement[2]],
                &ground,
                &shapes,
            );
            if flat(raised) > flat(plain) {
                return [raised[0], raised[1] - (own[1] - ground[1]), raised[2]];
            }
        }
        plain
    }

    /// `Entity.move`.
    fn shift(&mut self, w: &Terrain, mut delta: Vec3) {
        if length_sqr(self.stuck) > 1.0e-7 {
            delta = std::array::from_fn(|i| delta[i] * self.stuck[i]);
            self.stuck = [0.0; 3];
            self.vel = [0.0; 3];
        }
        delta = self.hold_edge(w, delta);
        let movement = self.collided(w, delta);
        let length = length_sqr(movement);
        if length > 1.0e-7 || length_sqr(delta) - length < 1.0e-7 {
            let to = std::array::from_fn(|i| self.pos[i] + movement[i]);
            self.path = Some((self.pos, to, delta));
            self.pos = to;
        }
        // `Mth.equal`: допуск 1.0E-5F.
        let differs = |i: usize| (delta[i] - movement[i]).abs() >= f64::from(1.0e-5f32);
        let (hit_x, hit_z) = (differs(0), differs(2));
        self.horizontal_collision = hit_x || hit_z;
        let vertical = delta[1] != movement[1];
        self.on_ground = vertical && delta[1] < 0.0;
        self.find_support(w, movement);
        self.minor_collision = self.horizontal_collision && self.glancing(movement);
        let under = w.facts(self.below(w, 0.2));
        if vertical || self.horizontal_collision {
            self.bounce(under, (hit_x, vertical, hit_z), movement);
        }
        if !self.abilities.flying {
            let slow = self.block_speed(w);
            self.vel[0] *= slow;
            self.vel[2] *= slow;
        }
    }

    /// `LivingEntity.getBlockSpeedFactor`.
    fn block_speed(&self, w: &Terrain) -> f64 {
        let speed = &w.book.physics.speed;
        let state = w.block(cell_of(self.pos));
        let here = speed[state as usize];
        let name = w.book.placement.name(state).unwrap_or("");
        let factor =
            if here == 1.0 && !matches!(name, "minecraft:water" | "minecraft:bubble_column") {
                speed[w.block(self.below(w, 0.500001)) as usize]
            } else {
                here
            };
        // `Mth.lerp(movement_efficiency, factor, 1)`.
        let free = self.attribute("movement_efficiency") as f32;
        f64::from(factor + free * (1.0 - factor))
    }

    /// `LocalPlayer.isHorizontalCollisionMinor`: стена задета вскользь.
    fn glancing(&self, movement: Vec3) -> bool {
        let angle = radians(self.yaw);
        let (sin, cos) = (f64::from(sin(angle)), f64::from(cos(angle)));
        let (x, z) = (f64::from(self.push[0]), f64::from(self.push[1]));
        let want = [x * cos - z * sin, z * cos + x * sin];
        let (a, b) = (
            want[0] * want[0] + want[1] * want[1],
            movement[0] * movement[0] + movement[2] * movement[2],
        );
        let least = f64::from(1.0e-5f32);
        if a < least || b < least {
            return false;
        }
        let dot = want[0] * movement[0] + want[1] * movement[2];
        (dot / (a * b).sqrt()).acos() < f64::from(0.13962634f32)
    }

    /// `Entity.restituteMovementAfterCollisions`.
    fn bounce(&mut self, under: Facts, (x, y, z): (bool, bool, bool), movement: Vec3) {
        let was = self.vel;
        if x {
            self.vel[0] = -was[0] * 0.0;
        }
        if z {
            self.vel[2] = -was[2] * 0.0;
        }
        if !y {
            return;
        }
        let gravity = self.gravity();
        let bounce = if self.on_ground
            && -was[1] > gravity
            && !self.keys.shift
            && !under.suppresses_bounce
        {
            f64::from(under.bounce)
        } else {
            0.0
        };
        self.vel[1] = if bounce > 0.0 {
            let part = movement[1] / was[1];
            let by = self.attribute("air_drag_modifier") as f32;
            let air = f64::from((1.0 - (1.0 - 0.98f32) * by).clamp(0.0, 1.0));
            (part * gravity - was[1]) * (1.0 + part * (air - 1.0)) * bounce
        } else {
            0.0
        };
    }

    /// `Entity.applyEffectsFromBlocks`: на чём стоит и что задел по дороге.
    fn touch_blocks(&mut self, w: &Terrain) {
        if self.on_ground && w.facts(self.below(w, 0.2)).special == Special::Slime {
            let fall = self.vel[1].abs();
            if fall < 0.1 && !self.keys.shift {
                let slow = 0.4 + fall * 0.2;
                self.vel[0] *= slow;
                self.vel[2] *= slow;
            }
        }
        let still = [0.0; 3];
        let (from, to, order) = self.path.unwrap_or((self.old_pos, self.pos, still));
        let mut seen = Vec::new();
        let mut washed = false;
        let axes = if order[0].abs() < order[2].abs() {
            [1, 2, 0]
        } else {
            [1, 0, 2]
        };
        let mut at = from;
        for (i, axis) in axes.into_iter().enumerate() {
            let mut next = at;
            next[axis] = to[axis];
            // Без движения хватает одной проверки места.
            if next == at && !(i == 0 && from == to) {
                continue;
            }
            let (a, b) = (self.frame(self.pose, at), self.frame(self.pose, next));
            let swept: Aabb = std::array::from_fn(|i| {
                if i < 3 {
                    a[i].min(b[i])
                } else {
                    a[i].max(b[i])
                }
            });
            for p in cells(&deflated(&swept, f64::from(1.0e-5f32))) {
                let facts = w.facts(p);
                if let Some(fluid) = facts.fluid {
                    let top = f64::from(p[1]) + f64::from(w.fluid_height(p, fluid));
                    washed |= fluid.kind == Kind::Water && swept[1] < top;
                }
                if facts.special != Special::None && !seen.contains(&p) {
                    seen.push(p);
                    let here = overlap(
                        &deflated(&b, f64::from(1.0e-5f32)),
                        &std::array::from_fn(|i| f64::from(p[i % 3] + i32::from(i > 2))),
                        0.0,
                    );
                    self.inside(w, p, facts.special, here);
                }
            }
            at = next;
        }
        let fallen = to[1] - from[1];
        if fallen < 0.0 {
            self.fall_distance -= fallen;
        }
        if washed || self.water.height > 0.0 {
            self.fall_distance = 0.0;
        } else if self.lava.height > 0.0 {
            self.fall_distance *= 0.5;
        }
        if self.on_ground {
            self.fall_distance = 0.0;
        }
    }

    /// `Block.entityInside`.
    fn inside(&mut self, w: &Terrain, p: [i32; 3], special: Special, here: bool) {
        // Летающего в творческом режиме паутина и кусты не держат.
        let stick = |body: &mut Self, by: Vec3| {
            if !body.abilities.flying {
                body.fall_distance = 0.0;
                body.stuck = by;
            }
        };
        match special {
            Special::Web => stick(self, [0.25, f64::from(0.05f32), 0.25]),
            Special::Berries => stick(self, [f64::from(0.8f32), 0.75, f64::from(0.8f32)]),
            Special::PowderSnow => {
                if w.facts(cell_of(self.pos)).special == Special::PowderSnow {
                    stick(self, [f64::from(0.9f32), 1.5, f64::from(0.9f32)]);
                }
                self.in_snow = true;
            }
            Special::Honey => self.slide(p),
            Special::BubbleUp | Special::BubbleDown if here => {
                let above = w.block([p[0], p[1] + 1, p[2]]);
                let open = w.book.physics.boxes_of(above).is_empty()
                    && w.book.facts(above).fluid.is_none();
                let y = self.vel[1];
                self.vel[1] = match (special == Special::BubbleDown, open) {
                    (true, true) => (y - 0.03).max(-0.9),
                    (true, false) => (y - 0.03).max(-0.3),
                    (false, true) => (y + 0.1).min(1.8),
                    (false, false) => (y + 0.06).min(0.7),
                };
                if !open {
                    self.fall_distance = 0.0;
                }
            }
            _ => {}
        }
    }

    /// `HoneyBlock.doSlideMovement`: сползание по стене из мёда.
    fn slide(&mut self, p: [i32; 3]) {
        let drag = f64::from(0.98f32);
        let old = self.vel[1] / drag + 0.08;
        if self.on_ground || self.pos[1] > f64::from(p[1]) + 0.9375 - EPS || old >= -0.08 {
            return;
        }
        let away = |i: usize| (f64::from(p[i]) + 0.5 - self.pos[i]).abs();
        let reach = 0.4375 + f64::from(self.width() / 2.0);
        if away(0) + EPS <= reach && away(2) + EPS <= reach {
            return;
        }
        if old < -0.13 {
            self.vel[0] *= -0.05 / old;
            self.vel[2] *= -0.05 / old;
        }
        self.vel[1] = (-0.05 - 0.08) * drag;
        self.fall_distance = 0.0;
    }

    fn update_pose(&mut self, w: &Terrain) {
        if !self.fits(w, Pose::Swimming) {
            return;
        }
        let want = if self.swimming {
            Pose::Swimming
        } else if self.keys.shift && !self.abilities.flying {
            Pose::Crouching
        } else {
            Pose::Standing
        };
        self.pose = [want, Pose::Crouching]
            .into_iter()
            .find(|&pose| self.fits(w, pose))
            .unwrap_or(Pose::Swimming);
    }

    /// `Relative.ROTATE_DELTA`: скорость поворачивается вместе со взглядом.
    pub fn turn_motion(&mut self, pitch: f32, yaw: f32) {
        // `Math.toRadians` считает в `double`, `Vec3.xRot` берёт `float`.
        let angle = |degrees: f32| f64::from(f64::from(degrees).to_radians() as f32);
        let turn = |a: f64, b: f64, angle: f64| {
            let (sin, cos) = (f64::from(sin(angle)), f64::from(cos(angle)));
            (a * cos + b * sin, b * cos - a * sin)
        };
        let [x, y, z] = self.vel;
        let (y, z) = turn(y, z, angle(pitch));
        let (x, z) = turn(x, z, angle(yaw));
        self.vel = [x, y, z];
    }

    /// Глубина воды от ног и под водой ли глаза.
    pub fn water(&self) -> (f64, bool) {
        (self.water.height, self.water.eyes)
    }
}
