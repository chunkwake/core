//! Дракон Края: фазы (`boss.enderdragon.phases`), полёт (`EnderDragon.aiStep`)
//! и части тела.
//!
//! `yaw` у дракона развёрнут: он летит туда, где у прочих мобов спина
//! (`moveRelative(0, 0, -1)`), и клиент рисует его по тому же правилу.

use super::*;
use chunkwake_worldgen::carver::{cos, sin};

// `EnderDragonPhase`.
pub const DRAGON_HOLDING: u8 = 0;
pub const DRAGON_STRAFE: u8 = 1;
pub const DRAGON_LANDING_APPROACH: u8 = 2;
pub const DRAGON_LANDING: u8 = 3;
pub const DRAGON_TAKEOFF: u8 = 4;
pub const DRAGON_SITTING_FLAMING: u8 = 5;
pub const DRAGON_SITTING_SCANNING: u8 = 6;
pub const DRAGON_SITTING_ATTACKING: u8 = 7;
pub const DRAGON_CHARGING: u8 = 8;
pub const DRAGON_DYING: u8 = 9;
/// Стартовая фаза и состояние дракона без боя: висит на месте.
pub const DRAGON_HOVERING: u8 = 10;

/// Рёбра графа узлов (`EnderDragon.nodeAdjacency`): бит `j` — путь в узел `j`.
const ADJACENT: [u32; 24] = [
    6146, 8197, 8202, 16404, 32808, 32848, 65696, 131392, 131712, 263424, 526848, 525313, 1581057,
    3166214, 2138120, 6373424, 4358208, 12910976, 9044480, 9706496, 15216640, 13688832, 11763712,
    8257536,
];

const RAD: f32 = 0.017_453_292;
const DEG: f32 = 57.295_776;

/// Голова, шея, туловище, хвост (3) и крылья: ширина и высота.
/// Порядок — номера сущностей клиента: `id + 1 + индекс`.
const PARTS: [(f64, f64); 8] = [
    (1.0, 1.0),
    (3.0, 3.0),
    (5.0, 3.0),
    (2.0, 2.0),
    (2.0, 2.0),
    (2.0, 2.0),
    (4.0, 2.0),
    (4.0, 2.0),
];
/// Сколько номеров сущностей занимает дракон вместе с частями.
pub const DRAGON_IDS: i32 = 1 + PARTS.len() as i32;
pub const DRAGON_HEAD: usize = 0;
pub const DRAGON_NECK: usize = 1;
pub const DRAGON_BODY: usize = 2;
pub const DRAGON_WINGS: [usize; 2] = [6, 7];

/// Часть тела дракона: середина низа и размер.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragonPart {
    pub pos: [f64; 3],
    pub size: (f64, f64),
}

#[chunkwake_units::own_unit]
impl DragonPart {
    /// Рамка, расширенная на `x`/`y` в каждую сторону.
    pub fn grown(&self, x: f64, y: f64) -> ([f64; 3], [f64; 3]) {
        let half = self.size.0 / 2.0 + x;
        let [px, py, pz] = self.pos;
        (
            [px - half, py - y, pz - half],
            [px + half, py + self.size.1 + y, pz + half],
        )
    }
}

/// `Path` по узлам дракона.
#[derive(Clone, Debug, Default, PartialEq)]
struct Route {
    nodes: Vec<[i32; 3]>,
    next: usize,
}

#[chunkwake_units::own_unit]
impl Route {
    fn done(&self) -> bool {
        self.next >= self.nodes.len()
    }
}

/// Состояние фаз и полёта (`EnderDragonPhaseManager`, `DragonFlightHistory`).
#[derive(Clone, Debug, PartialEq)]
pub struct DragonMind {
    /// Фаза, для которой уже вызван `begin`.
    begun: u8,
    nodes: Option<[[i32; 3]; 24]>,
    route: Option<Route>,
    goal: Option<[f64; 3]>,
    /// Направление облёта у `HoldingPattern` и `StrafePlayer`.
    clockwise: [bool; 2],
    /// `yRotA`: угловая скорость.
    turn: f32,
    /// `flightHistory`: высота и поворот 64 последних тиков.
    past: [(f64, f32); 64],
    head: i32,
    prey: Option<u128>,
    charge: i32,
    /// Счётчик тиков текущей фазы.
    time: i32,
    flames: i32,
    /// `sittingDamageReceived`.
    pub sat_through: f32,
    /// Игрок, разбивший кристалл: дракон на облёте кинется на него.
    pub provoked: Option<u128>,
    /// Облако дыхания: живёт не дольше своей фазы.
    pub flame: Option<i32>,
}

impl Default for DragonMind {
    fn default() -> Self {
        Self {
            begun: DRAGON_HOVERING,
            nodes: None,
            route: None,
            goal: None,
            clockwise: [false; 2],
            turn: 0.0,
            past: [(0.0, 0.0); 64],
            head: -1,
            prey: None,
            charge: 0,
            time: 0,
            flames: 0,
            sat_through: 0.0,
            provoked: None,
            flame: None,
        }
    }
}

#[chunkwake_units::own_unit]
impl DragonMind {
    fn record(&mut self, y: f64, yaw: f32) {
        if self.head < 0 {
            self.past = [(y, yaw); 64];
        }
        self.head = (self.head + 1) & 63;
        self.past[self.head as usize] = (y, yaw);
    }

    fn sample(&self, delay: i32) -> (f64, f32) {
        self.past[(self.head - delay) as usize & 63]
    }

    /// `DragonPhaseInstance.begin`.
    fn begin(&mut self, phase: u8) {
        self.begun = phase;
        self.route = None;
        self.goal = None;
        self.prey = None;
        self.charge = 0;
        self.time = 0;
        if phase == DRAGON_SITTING_FLAMING {
            self.flames += 1;
        }
    }

    /// `navigateToNextPathNode`: следующий узел и до 20 блоков над ним.
    fn next_node(&mut self, rand: &mut dyn FnMut() -> f64) {
        if let Some(r) = self.route.as_mut().filter(|r| !r.done()) {
            let [x, y, z] = r.nodes[r.next].map(f64::from);
            r.next += 1;
            self.goal = Some([x, y + rand() * 20.0, z]);
        }
    }

    fn idle(&self) -> bool {
        self.route.as_ref().is_none_or(Route::done)
    }
}

/// `DragonPhaseInstance.isSitting`.
pub fn dragon_sits(phase: u8) -> bool {
    matches!(
        phase,
        DRAGON_SITTING_FLAMING
            | DRAGON_SITTING_SCANNING
            | DRAGON_SITTING_ATTACKING
            | DRAGON_HOVERING
    )
}

/// `EnderDragonPhaseManager.setPhase`.
pub(super) fn dragon_begin(m: &mut Mob, phase: u8) {
    m.dragon_phase = phase;
    m.dragon
        .get_or_insert_with(|| Box::new(DragonMind::default()))
        .begin(phase);
}

/// `EnderDragon.tickPart`: где сейчас части тела.
pub fn dragon_parts(m: &Mob) -> [DragonPart; 8] {
    if let Some(d) = m.dragon.as_deref().filter(|d| d.head >= 0) {
        return parts_of(m, d);
    }
    let mut still = DragonMind::default();
    still.record(m.pos[1], m.yaw);
    parts_of(m, &still)
}

fn parts_of(m: &Mob, mind: &DragonMind) -> [DragonPart; 8] {
    let turned = |rad: f32| (sin(f64::from(rad)), cos(f64::from(rad)));
    let (p5, p10) = (mind.sample(5), mind.sample(10));
    let (ss_tilt, cc_tilt) = turned((p5.0 - p10.0) as f32 * 10.0 * RAD);
    let rot = m.yaw * RAD;
    let (ss1, cc1) = turned(rot);
    let (ss2, cc2) = turned(rot - mind.turn * 0.01);
    let lift = if dragon_sits(m.dragon_phase) {
        -1.0
    } else {
        (p5.0 - mind.sample(0).0) as f32
    };
    let ahead = |far: f32| {
        [
            ss2 * far * cc_tilt,
            lift + ss_tilt * far,
            -cc2 * far * cc_tilt,
        ]
    };
    let tail = |i: i32| {
        let p0 = mind.sample(12 + i * 2);
        let (ss, cc) = turned(rot + physics::wrap(p0.1 - p5.1) * RAD);
        let dd = (i + 1) as f32 * 2.0;
        [
            -(ss1 * 1.5 + ss * dd) * cc_tilt,
            (p0.0 - p5.0 - f64::from((dd + 1.5) * ss_tilt) + 1.5) as f32,
            (cc1 * 1.5 + cc * dd) * cc_tilt,
        ]
    };
    let at = [
        ahead(6.5),
        ahead(5.5),
        [ss1 * 0.5, 0.0, -cc1 * 0.5],
        tail(0),
        tail(1),
        tail(2),
        [cc1 * 4.5, 2.0, ss1 * 4.5],
        [cc1 * -4.5, 2.0, ss1 * -4.5],
    ];
    std::array::from_fn(|i| DragonPart {
        pos: std::array::from_fn(|k| m.pos[k] + f64::from(at[i][k])),
        size: PARTS[i],
    })
}

/// `DragonStrafePlayerPhase`: точка вылета шара — чуть позади головы.
pub fn dragon_mouth(m: &Mob) -> [f64; 3] {
    let head = dragon_parts(m)[DRAGON_HEAD].pos;
    let yaw = f64::from(m.yaw * RAD);
    [
        head[0] + f64::from(sin(yaw)),
        head[1] + 1.0,
        head[2] - f64::from(cos(yaw)),
    ]
}

/// `Level.getHeightmapPos`: первая свободная клетка над колонкой.
fn column_top(w: &World, x: i32, z: i32) -> i32 {
    let mut y = w.min_y + 383;
    while y >= w.min_y && (w.shape)([x, y, z]).is_empty() && !(w.water)([x, y, z]) {
        y -= 1;
    }
    y + 1
}

/// `EnderDragon.findClosestNode`: три кольца — 12 узлов в 60 блоках, 8 в 40
/// (на 10 выше) и 4 в 20.
fn build_nodes(w: &World) -> [[i32; 3]; 24] {
    use std::f64::consts::PI;
    std::array::from_fn(|i| {
        let (radius, step, n, up) = match i {
            0..12 => (60.0f32, PI / 12.0, i, 5),
            12..20 => (40.0, PI / 8.0, i - 12, 15),
            _ => (20.0, PI / 4.0, i - 20, 5),
        };
        let angle = f64::from(2.0 * (-PI as f32 + step as f32 * n as f32));
        let x = (radius * cos(angle)).floor() as i32;
        let z = (radius * sin(angle)).floor() as i32;
        [x, (column_top(w, x, z) + up).max(73), z]
    })
}

fn node_dist2(a: [i32; 3], b: [i32; 3]) -> f32 {
    let d = |i: usize| (b[i] - a[i]) as f32;
    d(0) * d(0) + d(1) * d(1) + d(2) * d(2)
}

/// Первый узел, доступный дракону: без кристаллов внешнее кольцо закрыто.
fn first_node(m: &Mob) -> usize {
    if m.dragon_crystals > 0 { 0 } else { 12 }
}

fn closest_node(m: &Mob, nodes: &[[i32; 3]; 24], at: [f64; 3]) -> i32 {
    let at = at.map(|v| v.floor() as i32);
    let (mut best, mut found) = (10_000.0f32, 0);
    for (i, node) in nodes.iter().enumerate().skip(first_node(m)) {
        let d = node_dist2(*node, at);
        if d < best {
            (best, found) = (d, i as i32);
        }
    }
    found
}

/// `EnderDragon.findPath`: A* по графу узлов; `last` дописывается в конец.
fn find_route(
    m: &Mob,
    nodes: &[[i32; 3]; 24],
    from: i32,
    to: i32,
    last: Option<[i32; 3]>,
) -> Option<Route> {
    let (from, to) = (from as usize, to as usize);
    let far = |a: usize, b: usize| node_dist2(nodes[a], nodes[b]).sqrt();
    let mut heap = NodeHeap::default();
    let mut g = [0.0f32; 24];
    let mut came = [usize::MAX; 24];
    let mut closed = 0u32;
    heap.insert(from, far(from, to));
    let mut end = from;
    let mut arrived = false;
    while let Some(open) = heap.pop() {
        if open == to {
            (end, arrived) = (to, true);
            break;
        }
        if far(open, to) < far(end, to) {
            end = open;
        }
        closed |= 1 << open;
        for next in first_node(m)..24 {
            if ADJACENT[open] & (1 << next) == 0 || closed & (1 << next) != 0 {
                continue;
            }
            let cost = g[open] + far(open, next);
            if heap.has(next) && cost >= g[next] {
                continue;
            }
            came[next] = open;
            g[next] = cost;
            heap.put(next, cost + far(next, to));
        }
    }
    if !arrived && end == from {
        return None;
    }
    let mut way: Vec<[i32; 3]> = last.into_iter().collect();
    while end != usize::MAX {
        way.push(nodes[end]);
        end = came[end];
    }
    way.reverse();
    Some(Route {
        nodes: way,
        next: 0,
    })
}

/// `BinaryHeap` поиска пути: порядок равных узлов — ванильный.
#[derive(Default)]
struct NodeHeap {
    order: Vec<usize>,
    f: [f32; 24],
}

#[chunkwake_units::own_unit]
impl NodeHeap {
    fn has(&self, n: usize) -> bool {
        self.order.contains(&n)
    }

    fn insert(&mut self, n: usize, f: f32) {
        self.f[n] = f;
        self.order.push(n);
        self.up(self.order.len() - 1);
    }

    /// `changeCost` для стоящего в куче, `insert` для нового.
    fn put(&mut self, n: usize, f: f32) {
        let Some(at) = self.order.iter().position(|&v| v == n) else {
            return self.insert(n, f);
        };
        let old = std::mem::replace(&mut self.f[n], f);
        if f < old {
            self.up(at);
        } else {
            self.down(at);
        }
    }

    fn pop(&mut self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let top = self.order.swap_remove(0);
        if !self.order.is_empty() {
            self.down(0);
        }
        Some(top)
    }

    fn up(&mut self, mut i: usize) {
        while i > 0 {
            let parent = (i - 1) >> 1;
            if self.f[self.order[i]] >= self.f[self.order[parent]] {
                break;
            }
            self.order.swap(i, parent);
            i = parent;
        }
    }

    fn down(&mut self, mut i: usize) {
        let cost = |h: &Self, i: usize| h.order.get(i).map_or(f32::INFINITY, |&n| h.f[n]);
        loop {
            let left = 2 * i + 1;
            if left >= self.order.len() {
                break;
            }
            let child = if cost(self, left) < cost(self, left + 1) {
                left
            } else {
                left + 1
            };
            if cost(self, child) >= cost(self, i) {
                break;
            }
            self.order.swap(i, child);
            i = child;
        }
    }
}

/// `nextInt(bound)` через поток `Senses::rand`.
fn roll(rand: &mut dyn FnMut() -> f64, bound: i32) -> i32 {
    (rand() * f64::from(bound)) as i32
}

/// Угол между курсом дракона и точкой (`+ 0.5`, как в фазах), градусы.
pub(super) fn aim_angle(m: &Mob, to: [f64; 3]) -> f32 {
    let (dx, dz) = (to[0] - m.pos[0], to[2] - m.pos[2]);
    let len = (dx * dx + dz * dz).sqrt();
    let yaw = f64::from(m.yaw * RAD);
    let dot = if len < 1.0e-5 {
        0.0
    } else {
        (f64::from(sin(yaw)) * dx - f64::from(cos(yaw)) * dz) / len
    } as f32;
    (f64::from(dot).acos() * f64::from(DEG)) as f32 + 0.5
}

/// `Level.getNearestPlayer(TargetingConditions.forCombat())`.
fn nearest(
    s: &Senses,
    at: [f64; 3],
    from: Option<([f64; 3], [f64; 3], f64)>,
    fits: impl Fn(&Prey) -> bool,
) -> Option<Prey> {
    s.players
        .iter()
        .filter(|p| !s.untouchable.contains(&p.uuid) && fits(p))
        .filter(|p| {
            from.is_none_or(|(pos, eye, range)| {
                dist2(p.pos, pos) <= range * range
                    && dist2(p.eye(), eye) <= 128.0 * 128.0
                    && (s.sight)(eye, p.eye())
            })
        })
        .min_by(|a, b| dist2(a.pos, at).total_cmp(&dist2(b.pos, at)))
        .copied()
}

/// Дальше 150 или ближе 10 блоков от цели (цели нет — тоже).
fn needs_goal(m: &Mob, d: &DragonMind) -> bool {
    !(100.0..=22500.0).contains(&d.goal.map_or(0.0, |g| dist2(g, m.pos)))
}

/// Обход кольца: соседний узел, раз в 8 — разворот и половина круга.
fn round_the_ring(m: &Mob, d: &mut DragonMind, which: usize, outer: bool, s: &mut Senses) {
    if d.idle() {
        let nodes = d.nodes.expect("узлы построены в начале тика");
        let from = closest_node(m, &nodes, m.pos);
        let mut to = from;
        if roll(s.rand, 8) == 0 {
            d.clockwise[which] = !d.clockwise[which];
            to += 6;
        }
        to += if d.clockwise[which] { 1 } else { -1 };
        d.route = find_route(m, &nodes, from, ring_node(to, outer), None);
        if let Some(r) = &mut d.route {
            r.next += 1;
        }
    }
    d.next_node(s.rand);
}

/// Номер узла на внешнем кольце (12) или на среднем (8).
fn ring_node(n: i32, outer: bool) -> i32 {
    if outer {
        n.rem_euclid(12)
    } else {
        ((n - 12) & 7) + 12
    }
}

/// `DragonStrafePlayerPhase.setTarget`.
fn strafe(m: &mut Mob, d: &mut DragonMind, p: &Prey, s: &mut Senses) {
    m.dragon_phase = DRAGON_STRAFE;
    d.begin(DRAGON_STRAFE);
    d.prey = Some(p.uuid);
    let nodes = d.nodes.expect("узлы построены в начале тика");
    let cell = p.pos.map(|v| v.floor() as i32);
    let (dx, dz) = (f64::from(cell[0]) - m.pos[0], f64::from(cell[2]) - m.pos[2]);
    let y = (p.pos[1] + above_prey((dx * dx + dz * dz).sqrt())).floor() as i32;
    let from = closest_node(m, &nodes, m.pos);
    let to = closest_node(m, &nodes, p.pos);
    d.route = find_route(m, &nodes, from, to, Some([cell[0], y, cell[2]]));
    if let Some(r) = &mut d.route {
        r.next += 1;
        d.next_node(s.rand);
    }
}

/// На сколько выше игрока держится дракон в `flat` блоках от него.
fn above_prey(flat: f64) -> f64 {
    (f64::from(0.4f32) + flat / 80.0 - 1.0).min(10.0)
}

/// `EnderDragon.aiStep` на сервере: фаза, поворот, перемещение.
pub(super) fn dragon_ai_step(m: &mut Mob, w: &World, s: &mut Senses) {
    m.no_gravity = true;
    // `EnderDragon` пролетает сквозь блоки (и ломает их, `checkWalls`).
    m.no_physics = true;
    m.yaw = physics::wrap(m.yaw);
    let mut mind = m.dragon.take().unwrap_or_default();
    let d = &mut *mind;
    d.record(m.pos[1], m.yaw);
    if d.nodes.is_none() && !matches!(m.dragon_phase, DRAGON_HOVERING | DRAGON_DYING) {
        d.nodes = Some(build_nodes(w));
    }
    // Фазу могли сменить снаружи: бой, плагин или загрузка.
    if d.begun != m.dragon_phase {
        d.begin(m.dragon_phase);
    }
    if let Some(uuid) = d.provoked.take()
        && m.dragon_phase == DRAGON_HOLDING
        && let Some(p) = nearest(s, m.pos, None, |p| p.uuid == uuid)
    {
        strafe(m, d, &p, s);
    }
    let phase = m.dragon_phase;
    phase_tick(m, d, w, s);
    if m.dragon_phase != phase {
        phase_tick(m, d, w, s);
    }
    if m.dragon_phase != DRAGON_SITTING_FLAMING
        && let Some(cloud) = d.flame.take()
    {
        m.out.push(Out::DragonBreathEnd(cloud));
    }
    fly(m, d);
    m.head_yaw = m.yaw;
    m.pitch = 0.0;
    m.zza = 0.0;
    m.xxa = 0.0;
    m.dragon = Some(mind);
}

/// Полёт к цели фазы.
fn fly(m: &mut Mob, d: &mut DragonMind) {
    let Some(goal) = d.goal else { return };
    let to: [f64; 3] = std::array::from_fn(|i| goal[i] - m.pos[i]);
    let far = to[0] * to[0] + to[1] * to[1] + to[2] * to[2];
    let flat = (to[0] * to[0] + to[2] * to[2]).sqrt();
    let max = f64::from(match m.dragon_phase {
        DRAGON_LANDING => 1.5f32,
        DRAGON_CHARGING | DRAGON_DYING => 3.0,
        DRAGON_HOVERING => 1.0,
        _ => 0.6,
    });
    let climb = if flat > 0.0 {
        (to[1] / flat).clamp(-max, max)
    } else {
        to[1]
    };
    m.vel[1] += climb * 0.1;
    m.yaw = physics::wrap(m.yaw);
    let aim = unit(to);
    let yaw = f64::from(m.yaw * RAD);
    let dir = unit([f64::from(sin(yaw)), m.vel[1], f64::from(-cos(yaw))]);
    let dot = ((dot3(dir, aim) as f32 + 0.5) / 1.5).max(0.0);
    if to[0].abs() > 1.0e-5 || to[2].abs() > 1.0e-5 {
        let want = 180.0 - path::atan2(to[0], to[2]) as f32 * DEG;
        let delta = physics::wrap(want - m.yaw).clamp(-50.0, 50.0);
        d.turn = d.turn * 0.8 + delta * turn_speed(m);
        m.yaw += d.turn * 0.1;
    }
    let span = (2.0 / (far + 1.0)) as f32;
    let push = f64::from(0.06 * (dot * span + (1.0 - span)));
    let yaw = f64::from(m.yaw * RAD);
    m.vel[0] += push * f64::from(sin(yaw));
    m.vel[2] -= push * f64::from(cos(yaw));
    // `inWall`: сквозь несокрушимое дракон идёт медленнее.
    let k = if m.dragon_in_wall {
        f64::from(0.8f32)
    } else {
        1.0
    };
    for i in 0..3 {
        m.pos[i] += m.vel[i] * k;
    }
    let slide = 0.8 + 0.15 * (dot3(unit(m.vel), dir) + 1.0) / 2.0;
    m.vel[0] *= slide;
    m.vel[1] *= f64::from(0.91f32);
    m.vel[2] *= slide;
}

/// `DragonPhaseInstance.getTurnSpeed`.
fn turn_speed(m: &Mob) -> f32 {
    let speed = m.vel[0].hypot(m.vel[2]) as f32 + 1.0;
    let dist = speed.min(40.0);
    if m.dragon_phase == DRAGON_LANDING {
        dist / speed
    } else {
        0.7 / dist / speed
    }
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `Vec3.normalize`.
fn unit(v: [f64; 3]) -> [f64; 3] {
    let len = dot3(v, v).sqrt();
    if len < f64::from(1.0e-5f32) {
        [0.0; 3]
    } else {
        v.map(|c| c / len)
    }
}

/// `DragonPhaseInstance.doServerTick`.
fn phase_tick(m: &mut Mob, d: &mut DragonMind, w: &World, s: &mut Senses) {
    let set = |m: &mut Mob, d: &mut DragonMind, phase: u8| {
        m.dragon_phase = phase;
        d.begin(phase);
    };
    let egg = || [0, column_top(w, 0, 0), 0];
    match m.dragon_phase {
        DRAGON_HOLDING => {
            if !needs_goal(m, d) {
                return;
            }
            if d.route.as_ref().is_some_and(Route::done) {
                let crystals = m.dragon_crystals.max(0);
                if roll(s.rand, crystals + 3) == 0 {
                    return set(m, d, DRAGON_LANDING_APPROACH);
                }
                let egg = egg().map(f64::from);
                if let Some(p) = nearest(s, egg, None, |_| true) {
                    let near = dist2(egg.map(|v| v + 0.5), p.pos) / 512.0;
                    if roll(s.rand, (near + 2.0) as i32) == 0 || roll(s.rand, crystals + 2) == 0 {
                        return strafe(m, d, &p, s);
                    }
                }
            }
            round_the_ring(m, d, 0, m.dragon_crystals >= 0, s);
        }
        DRAGON_STRAFE => strafe_tick(m, d, s),
        DRAGON_LANDING_APPROACH => {
            if !needs_goal(m, d) {
                return;
            }
            if d.idle() {
                let nodes = d.nodes.expect("узлы построены в начале тика");
                let egg = egg();
                let from = closest_node(m, &nodes, m.pos);
                // Заходит с противоположной от игрока стороны.
                let side = match nearest(s, egg.map(f64::from), None, |_| true) {
                    Some(p) => {
                        let aim = unit([p.pos[0], 0.0, p.pos[2]]);
                        [-aim[0] * 40.0, 105.0, -aim[2] * 40.0]
                    }
                    None => [40.0, f64::from(egg[1]), 0.0],
                };
                let to = closest_node(m, &nodes, side);
                d.route = find_route(m, &nodes, from, to, Some(egg));
                if let Some(r) = &mut d.route {
                    r.next += 1;
                }
            }
            d.next_node(s.rand);
            if d.route.as_ref().is_some_and(Route::done) {
                set(m, d, DRAGON_LANDING);
            }
        }
        DRAGON_LANDING => {
            let goal = *d
                .goal
                .get_or_insert_with(|| [0.5, f64::from(egg()[1]), 0.5]);
            if dist2(goal, m.pos) < 1.0 {
                d.flames = 0;
                set(m, d, DRAGON_SITTING_SCANNING);
            }
        }
        DRAGON_TAKEOFF => {
            // `firstTick`: сначала путь, а улетев на 10 блоков — на круг.
            if d.time > 0 && d.route.is_some() {
                let egg = egg().map(|v| f64::from(v) + 0.5);
                if dist2(egg, m.pos) >= 100.0 {
                    set(m, d, DRAGON_HOLDING);
                }
                return;
            }
            d.time = 1;
            let nodes = d.nodes.expect("узлы построены в начале тика");
            let from = closest_node(m, &nodes, m.pos);
            let look = takeoff_look(m, egg());
            let to = closest_node(m, &nodes, [-look[0] * 40.0, 105.0, -look[1] * 40.0]);
            d.route = find_route(m, &nodes, from, ring_node(to, m.dragon_crystals > 0), None);
            if let Some(r) = &mut d.route {
                r.next += 1;
            }
            d.next_node(s.rand);
        }
        DRAGON_SITTING_FLAMING => {
            d.time += 1;
            if d.time >= 200 {
                let next = if d.flames >= 4 {
                    DRAGON_TAKEOFF
                } else {
                    DRAGON_SITTING_SCANNING
                };
                set(m, d, next);
            } else if d.time == 10 {
                let head = parts_of(m, d)[DRAGON_HEAD].pos;
                let look = unit([head[0] - m.pos[0], 0.0, head[2] - m.pos[2]]);
                m.out.push(Out::DragonBreathAt([
                    head[0] + look[0] * 2.5,
                    head[1] + 0.5,
                    head[2] + look[2] * 2.5,
                ]));
            }
        }
        DRAGON_SITTING_SCANNING => scan_tick(m, d, s),
        DRAGON_SITTING_ATTACKING => {
            d.time += 1;
            if d.time > 40 {
                set(m, d, DRAGON_SITTING_FLAMING);
            }
        }
        DRAGON_CHARGING => {
            let recovering = d.time > 0;
            if recovering {
                d.time += 1;
            }
            if d.goal.is_none() || recovering && d.time > 10 {
                set(m, d, DRAGON_HOLDING);
            } else if needs_goal(m, d) {
                d.time += 1;
            }
        }
        // Летит к подиуму, пока не окажется в 10 блоках (или дальше 150).
        DRAGON_DYING => {
            let goal = *d
                .goal
                .get_or_insert_with(|| [0.5, f64::from(egg()[1]), 0.5]);
            if (100.0..=22500.0).contains(&dist2(goal, m.pos)) {
                m.health = 1.0;
            } else {
                m.health = 0.0;
                m.death_time = 1;
            }
        }
        DRAGON_HOVERING => {
            d.goal.get_or_insert(m.pos);
        }
        _ => set(m, d, DRAGON_HOLDING),
    }
}

/// `EnderDragon.getHeadLookVector` на взлёте: взгляд вверх тем круче, чем
/// ближе подиум (`x`, `z`).
fn takeoff_look(m: &Mob, egg: [i32; 3]) -> [f64; 2] {
    let far = dist2(egg.map(|v| f64::from(v) + 0.5), m.pos).sqrt() as f32;
    let pitch = -(6.0 / (far / 4.0).max(1.0)) * 1.5 * 5.0;
    let flat = f64::from(cos(f64::from(pitch * RAD)));
    let yaw = f64::from(-m.yaw * RAD);
    [f64::from(sin(yaw)) * flat, f64::from(cos(yaw)) * flat]
}

/// `DragonStrafePlayerPhase.doServerTick`.
fn strafe_tick(m: &mut Mob, d: &mut DragonMind, s: &mut Senses) {
    let prey = d
        .prey
        .and_then(|t| s.players.iter().find(|p| p.uuid == t).copied());
    let Some(p) = prey else {
        m.dragon_phase = DRAGON_HOLDING;
        d.begin(DRAGON_HOLDING);
        return;
    };
    if d.route.as_ref().is_some_and(Route::done) {
        let flat = (p.pos[0] - m.pos[0]).hypot(p.pos[2] - m.pos[2]);
        d.goal = Some([p.pos[0], p.pos[1] + above_prey(flat), p.pos[2]]);
    }
    if needs_goal(m, d) {
        round_the_ring(m, d, 1, m.dragon_crystals > 0, s);
    }
    if dist2(p.pos, m.pos) < 4096.0 && (s.sight)(m.eye(), p.eye()) {
        d.charge += 1;
        if d.charge >= 5 && aim_angle(m, p.pos) < 10.0 {
            m.out.push(Out::DragonFireball { target: p.uuid });
            m.dragon_phase = DRAGON_HOLDING;
            d.begin(DRAGON_HOLDING);
        }
    } else if d.charge > 0 {
        d.charge -= 1;
    }
}

/// `DragonSittingScanningPhase.doServerTick`.
fn scan_tick(m: &mut Mob, d: &mut DragonMind, s: &mut Senses) {
    d.time += 1;
    let eye = m.eye();
    let y = m.pos[1];
    let close = nearest(s, m.pos, Some((m.pos, eye, 20.0)), |p| {
        (p.pos[1] - y).abs() <= 10.0
    });
    if let Some(p) = close {
        if d.time > 25 {
            m.dragon_phase = DRAGON_SITTING_ATTACKING;
            d.begin(DRAGON_SITTING_ATTACKING);
        } else if aim_angle(m, p.pos) > 10.0 {
            let head = parts_of(m, d)[DRAGON_HEAD].pos;
            let (dx, dz) = (p.pos[0] - head[0], p.pos[2] - head[2]);
            let want = 180.0 - path::atan2(dx, dz) as f32 * DEG;
            let delta = physics::wrap(want - m.yaw).clamp(-100.0, 100.0);
            let far = dx.hypot(dz) as f32 + 1.0;
            d.turn = d.turn * 0.8 + delta * (0.7 / far.min(40.0) / far);
            m.yaw += d.turn;
        }
    } else if d.time >= 100 {
        // Никого рядом: рывок к видимому игроку в 150 блоках или взлёт.
        let far = nearest(s, m.pos, Some((m.pos, eye, 150.0)), |_| true);
        m.dragon_phase = if far.is_some() {
            DRAGON_CHARGING
        } else {
            DRAGON_TAKEOFF
        };
        d.begin(m.dragon_phase);
        d.goal = far.map(|p| p.pos);
    }
}

/// `EnderDragon.hurt`: какая доля удара доходит до дракона. `head` — удар
/// пришёлся в голову или шею; `None` — удар не засчитан совсем.
pub(super) fn dragon_blow(m: &Mob, src: &Source, amount: f32, head: bool) -> Option<f32> {
    if m.dragon_phase == DRAGON_DYING {
        return None;
    }
    let kind = src.kind.strip_prefix("minecraft:").unwrap_or(src.kind);
    if matches!(kind, "generic_kill" | "out_of_world") {
        return Some(amount);
    }
    // `#cannot_hurt_perching_ender_dragon`: снаряды.
    let shot = matches!(kind, "arrow" | "thrown" | "trident" | "wind_charge");
    if shot && dragon_sits(m.dragon_phase) {
        return None;
    }
    // `#always_hurts_ender_dragons` (взрывы) или удар игрока.
    let blast = matches!(
        kind,
        "fireworks" | "explosion" | "player_explosion" | "bad_respawn_point"
    );
    let struck = src.attacker.is_some()
        && matches!(
            kind,
            "player_attack"
                | "sweep"
                | "mace_smash"
                | "spear"
                | "arrow"
                | "trident"
                | "thrown"
                | "wind_charge"
                | "fireball"
                | "magic"
                | "indirect_magic"
                | "thorns"
        );
    if !blast && !struck {
        return None;
    }
    let amount = if head {
        amount
    } else {
        amount / 4.0 + amount.min(1.0)
    };
    (amount >= 0.01).then_some(amount)
}

/// После удара: сидящий дракон, потеряв четверть здоровья, взлетает.
pub(super) fn dragon_hurt(m: &mut Mob, lost: f32) {
    if !dragon_sits(m.dragon_phase) {
        return;
    }
    let limit = 0.25 * m.max_health();
    let mind = m
        .dragon
        .get_or_insert_with(|| Box::new(DragonMind::default()));
    mind.sat_through += lost;
    if mind.sat_through > limit {
        mind.sat_through = 0.0;
        dragon_begin(m, DRAGON_TAKEOFF);
    }
}
