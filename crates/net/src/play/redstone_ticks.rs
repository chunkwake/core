//! Редстоун: отложенные тики, пластины, мишень, датчик света.

use super::*;

/// `TickPriority` диодов: меньше — раньше внутри одного тика.
const EXTREMELY_HIGH: i8 = -3;
const VERY_HIGH: i8 = -2;
const HIGH: i8 = -1;

/// Зачем волна зашла в клетку: `updateShape`, `neighborChanged`, сам
/// изменённый блок, форма провода по диагонали.
const SHAPE: u8 = 1;
const POWER: u8 = 2;
const OWN: u8 = 4;
const WIRE: u8 = 8;
/// Сосед — источник сигнала: он переключает развилки рельсов.
const SOURCE: u8 = 16;
/// Рядом сменился другой блок: даже только что поставленный проверяет опору.
const NEAR: u8 = 32;

/// Клетки одного шага волны в порядке обхода, без повторов: причина и
/// стороны, с которых пришла перемена формы.
#[derive(Default)]
struct Wave {
    list: Vec<([i32; 3], u8, u8)>,
    seen: FastMap<[i32; 3], usize>,
}

#[own_unit]
impl Wave {
    fn push(&mut self, p: [i32; 3], why: u8) {
        self.push_from(p, why, 0);
    }

    fn push_from(&mut self, p: [i32; 3], why: u8, sides: u8) {
        match self.seen.entry(p) {
            std::collections::hash_map::Entry::Occupied(e) => {
                let cell = &mut self.list[*e.get()];
                cell.1 |= why;
                cell.2 |= sides;
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(self.list.len());
                self.list.push((p, why, sides));
            }
        }
    }

    /// Сосед `q` узнаёт, что сменился блок в `p`.
    fn push_beside(&mut self, q: [i32; 3], p: [i32; 3], why: u8) {
        let side = (0..6).find(|&d| crate::redstone::step(q, d) == p);
        self.push_from(q, why, side.map_or(0, |d| 1 << d));
    }

    /// Волна пошла от самой этой клетки.
    fn changed(&self, p: [i32; 3]) -> bool {
        self.seen
            .get(&p)
            .is_some_and(|&i| self.list[i].1 & OWN != 0)
    }

    /// Правка с флагом 1: сам блок и шесть соседей.
    fn full(&mut self, p: [i32; 3]) {
        for (i, q) in crate::redstone::near(p).into_iter().enumerate() {
            self.push_beside(q, p, SHAPE | if i == 0 { OWN } else { POWER | NEAR });
        }
    }

    /// Правка с флагом 2: соседи меняют только форму.
    fn shape(&mut self, p: [i32; 3]) {
        for q in &crate::redstone::near(p)[1..] {
            self.push_beside(*q, p, SHAPE | NEAR);
        }
    }

    /// Группы [`crate::redstone::around`] и [`crate::redstone::near`]
    /// узнаются по началу; остальное — отдельные клетки. Дальние клетки
    /// `around` форму не меняют: до них доходит только сигнал.
    fn extend(&mut self, mut list: &[[i32; 3]]) {
        while let Some(&p) = list.first() {
            let far = crate::redstone::around(p);
            if list.starts_with(&far) {
                for (i, q) in far.into_iter().enumerate() {
                    let why = match i {
                        0 => SHAPE | OWN,
                        1..7 => SHAPE | POWER | SOURCE | NEAR,
                        _ => POWER | WIRE | SOURCE,
                    };
                    self.push_beside(q, p, why);
                }
                list = &list[25..];
            } else if list.starts_with(&crate::redstone::beyond(p)) {
                // `updateNeighborsAt` за опорой: только сигнал. Форму и опору
                // эти клетки не проверяют, поэтому рычаг, поставленный
                // `/setblock` в воздух, остаётся висеть.
                for q in crate::redstone::near(p) {
                    self.push(q, POWER | SOURCE);
                }
                list = &list[8..];
            } else if list.starts_with(&crate::redstone::near(p)) {
                self.full(p);
                list = &list[7..];
            } else {
                self.push(p, SHAPE | POWER | SOURCE);
                list = &list[1..];
            }
        }
    }

    fn parse(list: &[[i32; 3]]) -> Self {
        let mut wave = Self::default();
        wave.extend(list);
        wave
    }
}

/// Блоки, что при установке сами смотрят на сигнал (`onPlace`); остальные
/// ждут, пока их разбудит сосед.
fn on_place(name: &str) -> bool {
    crate::pistons::is_piston(name)
        || name.ends_with("copper_bulb")
        || matches!(
            name,
            "minecraft:tnt"
                | "minecraft:hopper"
                | "minecraft:powered_rail"
                | "minecraft:activator_rail"
        )
}

/// Рамка `AbstractArrow`.
pub(super) const ARROW_SIZE: (f64, f64) = (0.5, 0.5);

/// Стрела или трезубец: летит или торчит — плиту и нить всё равно задевает.
pub(super) fn presses(a: &crate::arrows::Arrow) -> bool {
    !a.thrown && !a.firework && !a.special()
}

/// Череп или голова (`AbstractSkullBlock`).
pub(super) fn is_head(name: &str) -> bool {
    name.ends_with("_skull") || name.ends_with("_head") && name != "minecraft:piston_head"
}

/// Противоположная сторона света по имени.
fn opposite_side(side: &str) -> &'static str {
    match side {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

/// Блок-сущность контейнера по имени блока.
/// `SUN_ANGLE` из таймлайна `OVERWORLD_DAY`, в градусах.
///
/// Ключевые кадры — `6000 → 360°` и `6000 → 0°` на периоде 24000: в полдень
/// угол 0, к следующему полудню 360. Easing —
/// `symmetricCubicBezier(0.362, 0.241)`, то есть `cubicBezier(0.362, 0.241,
/// 0.638, 0.759)`.
pub(super) fn sun_angle(day: f32) -> f32 {
    // Позиция внутри периода, начиная с полудня.
    let t = (day - 6000.0).rem_euclid(24000.0) / 24000.0;
    360.0 * cubic_bezier(0.362, 0.241, 0.241, 0.241, t)
}

/// `EasingType.CubicBezier.apply`: 4 итерации Ньютона, затем бисекция.
pub(super) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    // `curveFromControls`: a = 3v1 - 3v2 + 1, b = -6v1 + 3v2, c = 3v1.
    let (ax, bx, cx) = (3.0 * x1 - 3.0 * x2 + 1.0, -6.0 * x1 + 3.0 * x2, 3.0 * x1);
    let (ay, by, cy) = (3.0 * y1 - 3.0 * y2 + 1.0, -6.0 * y1 + 3.0 * y2, 3.0 * y1);
    let sample = |a: f32, b: f32, c: f32, t: f32| ((a * t + b) * t + c) * t;
    let gradient = |a: f32, b: f32, c: f32, t: f32| (3.0 * a * t + 2.0 * b) * t + c;

    let mut t = x;
    for _ in 0..4 {
        let error = sample(ax, bx, cx, t) - x;
        if error.abs() < 1.0e-5 {
            return sample(ay, by, cy, t);
        }
        let g = gradient(ax, bx, cx, t);
        if g < 1.0e-5 {
            break;
        }
        t -= (error / g).clamp(-0.25, 0.25);
    }
    // `solveTBisect`: половиним отрезок, пока ошибка не станет меньше 1e-5.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    while lo < hi {
        let error = sample(ax, bx, cx, t) - x;
        if error.abs() < 1.0e-5 {
            break;
        }
        if error < 0.0 {
            lo = t;
        } else {
            hi = t;
        }
        t = (hi + lo) / 2.0;
    }
    sample(ay, by, cy, t)
}

/// Ось, вдоль которой летел снаряд: 0 — X, 1 — Y, 2 — Z. По ней считается
/// сторона попадания в мишень.
/// Попадание снаряда в мишень, отложенное до выхода из `with_world`.
pub(super) struct TargetHit {
    /// Снаряд (для отмены `ProjectileHitEvent`).
    pub(super) arrow: i32,
    /// Блок, в который попал снаряд.
    pub(super) cell: Option<[i32; 3]>,
    pub(super) pos: [f64; 3],
    pub(super) vel: [f64; 3],
    pub(super) owner: Option<Uuid>,
    pub(super) direct: String,
}

pub(super) fn dominant_axis(vel: [f64; 3]) -> usize {
    let (x, y, z) = (vel[0].abs(), vel[1].abs(), vel[2].abs());
    if y > x && y > z {
        1
    } else if z > x {
        2
    } else {
        0
    }
}

#[own_unit]
impl PlayPlan {
    /// Первая половина тика блоков: отложенные тики (кнопки, факелы,
    /// повторители, лампы, плиты), затем жидкости.
    pub(super) fn tick_blocks(
        &self,
        watch: &mut Option<&mut chunkwake_metrics::profile::Stopwatch>,
    ) {
        use chunkwake_metrics::profile::*;
        // Отметка фазы — только когда профиль включён; без него всё равно.
        macro_rules! lap {
            ($phase:expr) => {
                if let Some(w) = watch.as_deref_mut() {
                    w.lap($phase);
                }
            };
        }
        let now = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed);
        let simulated = self.block_ticking_set();
        let deferred = std::mem::take(&mut *self.sim().deferred_updates.lock().unwrap());
        self.run_block_regions(deferred, move |p| {
            // Правка плагина в нетикающем чанке подождёт своей симуляции.
            if !simulated.is_empty() && !simulated.contains(&(p[0] >> 4, p[2] >> 4)) {
                self.sim().deferred_updates.lock().unwrap().push(p);
                self.mark_work();
                return;
            }
            self.redstone_update(&crate::redstone::near(p));
        });
        lap!(PH_DEFERRED);
        if !self.sim().redstone_ticks.lock().unwrap().is_empty() {
            // Расписание вдалеке не теряется: тик подождёт, пока чанк тикает.
            let due = self.take_ticking(&self.sim().redstone_ticks, now);
            self.sim().redstone_ticks.lock().unwrap().begin(&due);
            // Со своего последнего движения стоявшие могли исчезнуть (`/kill`).
            if due.iter().any(|&p| {
                self.block(p)
                    .is_some_and(|s| chunkwake_world::has_extra(s, chunkwake_world::extra::PLATE))
            }) {
                self.count_plates();
            }
            self.run_block_regions(due, move |pos| {
                self.sim().redstone_ticks.lock().unwrap().ran(pos);
                self.scheduled_tick(pos, now);
            });
        }
        lap!(PH_SCHEDULED);
        self.tick_fluids(now);
        lap!(PH_FLUIDS);
    }

    /// На чём стоят сущности после своего движения: нити, порталы, плиты
    /// (`entityInside`).
    pub(super) fn scan_steps(&self) {
        self.scan_tripwires();
        self.scan_portals();
        self.scan_entity_portals();
        self.scan_plates();
    }

    /// Отложить тик блока в `pos` через `delay` тиков, если ещё не отложен.
    pub(super) fn schedule(&self, pos: [i32; 3], delay: u64) {
        self.enqueue_tick(pos, delay, false);
    }

    /// Смена входа диода: срок тика становится `delay` от текущего тика.
    pub(super) fn reschedule(&self, pos: [i32; 3], delay: u64) {
        self.enqueue_tick(pos, delay, true);
    }

    /// Прогоняет наступившие позиции по регионам. По умолчанию — как
    /// раньше; в Folia-режиме (`CHUNKWAKE_FOLIA=1`) — параллельно, один
    /// регион на задачу, с очередью межрегиональных правок, применяемой
    /// после фазы в порядке регионов.
    pub(super) fn run_block_regions(&self, mut due: Vec<[i32; 3]>, tick: impl Fn([i32; 3]) + Sync) {
        if !folia_enabled() || due.len() < 2 {
            for p in due {
                tick(p);
            }
            return;
        }
        due.sort_unstable_by_key(|p| block_region(*p));
        due.dedup();
        {
            static MAX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let prev = MAX.fetch_max(due.len(), std::sync::atomic::Ordering::Relaxed);
            if due.len() > prev {
                tracing::info!(due = due.len(), "folia: parallel block regions (max)");
            }
        }
        let mut out: Vec<([i32; 3], u32)> = Vec::new();
        let parts = crate::par::regions_strict(
            &mut due,
            |p| block_region(*p),
            |slice| {
                let region = block_region(slice[0]);
                FOLIA_EDIT.with(|c| {
                    *c.borrow_mut() = Some(FoliaEditCtx {
                        region,
                        queue: Vec::new(),
                    });
                });
                for &p in slice.iter() {
                    tick(p);
                }
                FOLIA_EDIT
                    .with(|c| c.borrow_mut().take())
                    .map(|c| c.queue)
                    .unwrap_or_default()
            },
        );
        for q in parts {
            out.extend(q);
        }
        out.sort_by_key(|(p, _)| block_region(*p));
        for (p, state) in out {
            self.set_block(p, state);
        }
    }

    /// Тик с приоритетом (`TickPriority`), если он ещё не стоит.
    fn schedule_as(&self, pos: [i32; 3], delay: u64, priority: i8) {
        let at = self.server_ticks.load(Ordering::Relaxed) + delay;
        self.sim()
            .redstone_ticks
            .lock()
            .unwrap()
            .schedule_as(pos, at, priority);
        self.mark_work();
    }

    /// `DiodeBlock.shouldPrioritize`: перед диодом другой диод, повёрнутый не
    /// навстречу.
    fn diode_leads(&self, front: [i32; 3], facing: Option<&str>) -> bool {
        let pl = &self.survival.placement;
        self.block(front).is_some_and(|s| {
            let name = self.state_name(s);
            (crate::redstone::is_repeater(name) || crate::redstone::is_comparator(name))
                && pl.prop(s, "facing") != facing.map(opposite_side)
        })
    }

    /// Соседи блока `p` после обычной правки; `old` — что здесь стояло.
    /// Провод и факел будят и соседей соседей, источник сильного сигнала —
    /// соседей своей опоры, контейнер — компараторы.
    pub(super) fn wake(&self, p: [i32; 3], old: u32) {
        let mut out = Vec::new();
        self.wake_into(&mut out, p, old);
        self.redstone_update(&out);
    }

    /// Блок сменил только состояние, а не вид.
    pub(super) fn wake_near(&self, p: [i32; 3]) {
        self.wake(p, self.block(p).unwrap_or(AIR));
    }

    pub(super) fn wake_into(&self, out: &mut Vec<[i32; 3]>, p: [i32; 3], old: u32) {
        use crate::redstone as rs;
        let pl = &self.survival.placement;
        let now = self.block(p).unwrap_or(AIR);
        let far = |s: u32| {
            let name = self.state_name(s);
            rs::is_wire(name) || rs::is_torch(name)
        };
        if far(now) || far(old) {
            out.extend_from_slice(&rs::around(p));
            return;
        }
        out.extend_from_slice(&rs::near(p));
        if rs::is_signal_source(self.state_name(now)) || rs::is_signal_source(self.state_name(old))
        {
            // Источник сигнала переключает развилки рельсов.
            out.extend(
                rs::near(p)
                    .into_iter()
                    .skip(1)
                    .filter(|&q| self.block(q).is_some_and(|s| pl.support.is_rail(s))),
            );
        }
        for s in [old, now] {
            if let Some(q) = rs::strong_target(pl, s, p) {
                out.extend_from_slice(&rs::beyond(q));
            }
            if old == now {
                break;
            }
        }
        if self.analog_at(p, 2).is_some() {
            self.comparators_near(out, p);
        }
    }

    /// `Level.updateNeighbourForOutputSignal`: компараторы сбоку и за
    /// проводником.
    fn comparators_near(&self, out: &mut Vec<[i32; 3]>, p: [i32; 3]) {
        use crate::redstone as rs;
        let comparator = |q: [i32; 3]| {
            self.block(q)
                .is_some_and(|s| rs::is_comparator(self.state_name(s)))
        };
        for d in 2..6 {
            let q = rs::step(p, d);
            if comparator(q) {
                out.push(q);
            } else if let Some(s) = self.block(q)
                && rs::conductor_block(&self.survival.placement, s, self.state_name(s))
                && comparator(rs::step(q, d))
            {
                out.push(rs::step(q, d));
            }
        }
    }

    /// Содержимое блок-сущности в `p` сменилось (`BlockEntity.setChanged`).
    pub(super) fn contents_changed(&self, p: [i32; 3]) {
        let mut out = Vec::new();
        self.comparators_near(&mut out, p);
        if !out.is_empty() {
            self.redstone_update(&out);
        }
    }

    pub(super) fn enqueue_tick(&self, pos: [i32; 3], delay: u64, replace: bool) {
        let at = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed) + delay;
        self.sim()
            .redstone_ticks
            .lock()
            .unwrap()
            .schedule(pos, at, replace);
        self.mark_work();
    }

    /// Есть ли кому, кроме игроков, наступить на нить или плиту: живой моб в
    /// тикающем чанке или предмет. Замки берутся по одному.
    pub(super) fn any_presser(&self, simulated: &FastSet<(i32, i32)>) -> bool {
        let mobs = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .any(|e| e.mob.alive() && self.mob_is_simulated(simulated, e.mob.pos))
        };
        mobs || !self.sim().dropped.lock().unwrap().is_empty()
            || self.sim().arrows.lock().unwrap().values().any(presses)
    }

    /// `TripWireBlock.entityInside`: нить под сущностью включается.
    ///
    /// Ванила зовёт `entityInside` при каждом движении сущности, то есть на
    /// каждом тике, и проверяет только ту клетку, где сущность оказалась.
    /// Здесь так же: клетки берутся из позиций игроков, мобов и предметов,
    /// и только те, где действительно лежит нить.
    pub(super) fn scan_tripwires(&self) {
        // Быстрый выход: никто не двигается — нечего обходить.
        // `hub.players` отпускаем до `live`: порядок `hub.players` -> `live`
        // нарушил бы канонический (`live` раньше), дав deadlock в параллели.
        let simulated = self.simulated_set();
        let others = self.any_presser(&simulated);
        let collecting: Vec<(Uuid, [f64; 3])> = {
            let players = self.hub.players.lock().unwrap();
            if !others && players.values().all(|p| !p.collects) {
                return;
            }
            players
                .values()
                .filter(|p| p.collects)
                .map(|p| (p.entry.uuid, p.pos))
                .collect()
        };
        let mut spots: Vec<[i32; 3]> = {
            let live = self.live.lock().unwrap();
            collecting
                .iter()
                .filter(|(uuid, _)| live.get(uuid).is_some_and(|l| l.health > 0.0))
                .map(|(_, p)| {
                    [
                        p[0].floor() as i32,
                        p[1].floor() as i32,
                        p[2].floor() as i32,
                    ]
                })
                .collect()
        };
        // Нить задевают коробкой, а не только клеткой ног. У мобов её уже
        // прощупал свой тик: здесь только те, кто её касается.
        let mut cover = |pos: [f64; 3], (width, height): (f64, f64)| {
            let r = width / 2.0 - 1e-5;
            let a = [pos[0] - r, pos[1] + 1e-5, pos[2] - r].map(|v| v.floor() as i32);
            let b = [pos[0] + r, pos[1] + height - 1e-5, pos[2] + r].map(|v| v.floor() as i32);
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    spots.extend((a[2]..=b[2]).map(|z| [x, y, z]));
                }
            }
        };
        for e in self.sim().mobs.lock().unwrap().values() {
            if e.trigger && e.mob.alive() && self.mob_is_simulated(&simulated, e.mob.pos) {
                cover(e.mob.pos, e.mob.size());
            }
        }
        for d in self.sim().dropped.lock().unwrap().values() {
            cover(d.pos, (0.25, 0.25));
        }
        for a in self.sim().arrows.lock().unwrap().values() {
            if presses(a) {
                cover(a.pos, ARROW_SIZE);
            }
        }
        // Отбор кандидатов — под одним замком мира: раньше каждая клетка под
        // каждым мобом читалась двумя-тремя `block()` со своим замком, а
        // сортировались все клетки, хотя нить или сенсор есть в единицах.
        // Кандидаты обрабатываются в том же порядке (сортировка, dedup), и
        // блок перед действием перечитывается, как раньше. Пустая клетка
        // (`None`: столбца нет) остаётся кандидатом — ниже его прочтёт
        // `block()`.
        let rare_ready = chunkwake_world::rare_flags_ready();
        let support = &self.survival.placement.support;
        let dripleaf = |s: u32| support.habit(s) == crate::support::Habit::Dripleaf;
        let mut spots: Vec<[i32; 3]> = self.with_world(|w| {
            spots
                .into_iter()
                .filter(|&p| {
                    w.block(p).is_none_or(|s| {
                        if dripleaf(s) {
                            true
                        } else if rare_ready {
                            chunkwake_world::has_rare(
                                s,
                                chunkwake_world::rare::TRIPWIRE
                                    | chunkwake_world::rare::SCULK_SENSOR,
                            )
                        } else {
                            let name = self.state_name(s);
                            crate::redstone::is_sculk_sensor(name)
                                || crate::redstone::is_sculk_shrieker(name)
                        }
                    })
                })
                .collect()
        });
        if spots.is_empty() {
            return;
        }
        spots.sort();
        spots.dedup();
        for p in spots {
            // Лист большого капельника: ноги стоят в его же клетке (15/16).
            if self.block(p).is_some_and(dripleaf) {
                let c = p.map(f64::from);
                let leaf = [c[0], c[1] + 0.6876, c[2]];
                for by in self.tokens_in(leaf, [c[0] + 1.0, c[1] + 1.0, c[2] + 1.0]) {
                    let y = self.token_feet(&by).unwrap_or(c[1]);
                    if y < c[1] + 1.0 {
                        self.step_on_dripleaf(p, y, &by);
                    }
                }
                let item = self
                    .sim()
                    .dropped
                    .lock()
                    .unwrap()
                    .iter()
                    .find_map(|(id, i)| {
                        let near =
                            |a: usize| i.pos[a] + 0.125 > c[a] && i.pos[a] - 0.125 < c[a] + 1.0;
                        let rests = i.on_ground && i.pos[1] > leaf[1] && i.pos[1] < c[1] + 1.0;
                        (rests && near(0) && near(2)).then_some((*id, i.pos[1]))
                    });
                if let Some((id, y)) = item {
                    let by = self.object_token(id, "minecraft:item");
                    self.step_on_dripleaf(p, y, &by);
                }
                continue;
            }
            // Нить занимает ту же клетку, что и ноги сущности.
            if self
                .block(p)
                .is_some_and(|s| chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE))
            {
                let pl = &self.survival.placement;
                let state = self.block(p).unwrap_or(AIR);
                let attached = pl.prop(state, "attached") == Some("true");
                let powered = pl.prop(state, "powered") == Some("true");
                // Уже включённая нить ждёт своего тика: `entityInside` в
                // ванили выходит, если `powered` или тик уже запланирован.
                let (low, high) = if attached {
                    (0.0625, 0.15625)
                } else {
                    (0.0, 0.5)
                };
                if !powered
                    && self.tripwire_pressed(p, attached)
                    && self.press_allowed(
                        p,
                        [p[0] as f64, p[1] as f64 + low, p[2] as f64],
                        [p[0] as f64 + 1.0, p[1] as f64 + high, p[2] as f64 + 1.0],
                    )
                {
                    self.tripwire_check(p);
                }
            }
            self.sculk_step_on(p);
        }
    }

    /// Игроки на плитах: нажать свободную (`checkPressed`), счёт для утяжелённых.
    pub(super) fn scan_plates(&self) {
        for p in self.count_plates() {
            let Some(state) = self.block(p) else { continue };
            let pl = &self.survival.placement;
            let pressed = pl.prop(state, "powered") == Some("true")
                || pl.prop(state, "power").is_some_and(|v| v != "0");
            // Нажатая ждёт своего тика, утяжелённая — тоже (`entityInside`).
            if !pressed {
                self.update_plate(p);
            }
        }
    }

    /// Пересчитать, кто стоит на каких плитах; занятые плиты.
    fn count_plates(&self) -> Vec<[i32; 3]> {
        // Некого проверять — плит касаться не нужно. Раньше здесь каждый тик
        // собирались пустые списки, брался замок и `plates` заменялся пустым
        // словарём, то есть простой сервер платил за полный обход.
        let simulated = self.simulated_set();
        let idle = !self.any_presser(&simulated) && {
            let players = self.hub.players.lock().unwrap();
            players.values().all(|p| !p.collects)
        };
        if idle {
            if !self.sim().plates.lock().unwrap().is_empty() {
                self.sim().plates.lock().unwrap().clear();
            }
            return Vec::new();
        }
        // Плиту жмёт коробка сущности, а не её клетка: `TOUCH_AABB` —
        // 1/16..15/16 на четверть блока вверх. Плиты ищутся флагом состояния.
        use chunkwake_world::extra as xf;
        let mut bodies: Vec<([f64; 3], f64, bool)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| (p.pos, 0.3, true))
            .collect();
        bodies.extend(
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .filter(|e| e.mob.alive() && self.mob_is_simulated(&simulated, e.mob.pos))
                .map(|e| (e.mob.pos, e.mob.size().0 / 2.0, true)),
        );
        // Предметы жмут деревянные и утяжелённые плиты, каменные — только живые.
        bodies.extend(
            self.sim()
                .dropped
                .lock()
                .unwrap()
                .values()
                .map(|d| (d.pos, 0.125, false)),
        );
        bodies.extend(
            self.sim()
                .arrows
                .lock()
                .unwrap()
                .values()
                .filter(|a| presses(a))
                .map(|a| (a.pos, ARROW_SIZE.0 / 2.0, false)),
        );
        let mut on: FastMap<[i32; 3], usize> = FastMap::default();
        // Все клетки под ногами — под одним замком мира. Пустая клетка
        // (столбца нет) перечитывается после через `block()`.
        let mut unsure: Vec<([i32; 3], bool)> = Vec::new();
        let sinks = |s: u32, living: bool| {
            chunkwake_world::has_extra(s, xf::PLATE)
                && (living || !chunkwake_world::has_extra(s, xf::LIVING_PLATE))
        };
        const EDGE: f64 = 1.0 / 16.0;
        self.with_world(|w| {
            for (pos, half, living) in bodies {
                let y = pos[1].floor();
                if pos[1] - y >= 0.25 {
                    continue;
                }
                let span = |v: f64| {
                    let lo = (v - half - 1.0 + EDGE).floor() as i32 + 1;
                    let hi = (v + half - EDGE).ceil() as i32 - 1;
                    lo..=hi
                };
                for x in span(pos[0]) {
                    for z in span(pos[2]) {
                        let c = [x, y as i32, z];
                        match w.block(c) {
                            Some(s) if sinks(s, living) => *on.entry(c).or_default() += 1,
                            Some(_) => {}
                            None => unsure.push((c, living)),
                        }
                    }
                }
            }
        });
        for (c, living) in unsure {
            if self.block(c).is_some_and(|s| sinks(s, living)) {
                *on.entry(c).or_default() += 1;
            }
        }
        let fresh: Vec<[i32; 3]> = on.keys().copied().collect();
        *self.sim().plates.lock().unwrap() = on;
        fresh
    }

    /// Пересчитать плиту (`checkPressed`): сила, звук, соседи, повторная проверка.
    pub(super) fn update_plate(&self, p: [i32; 3]) {
        let Some(state) = self.block(p) else { return };
        if !chunkwake_world::has_extra(state, chunkwake_world::extra::PLATE) {
            return;
        }
        // Имя нужно только дальше и только одно: строки на каждую проверку
        // плиты в тике не было смысла аллоцировать.
        let name = self.state_name(state);
        let weighted = chunkwake_world::has_extra(state, chunkwake_world::extra::WEIGHTED_PLATE);
        let pl = &self.survival.placement;
        let count = self
            .sim()
            .plates
            .lock()
            .unwrap()
            .get(&p)
            .copied()
            .unwrap_or(0);
        let mut power = crate::redstone::plate_power(name, count);
        let was = if weighted {
            pl.prop(state, "power")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        } else if pl.prop(state, "powered") == Some("true") {
            15
        } else {
            0
        };
        if was == 0
            && power > 0
            && !self.press_allowed(
                p,
                [p[0] as f64 + 0.0625, p[1] as f64, p[2] as f64 + 0.0625],
                [
                    p[0] as f64 + 0.9375,
                    p[1] as f64 + 0.25,
                    p[2] as f64 + 0.9375,
                ],
            )
        {
            power = 0;
        }
        if was != power {
            power = self.redstone_event(p, was, power);
        }
        let (old, next) = if weighted {
            let old: i32 = pl
                .prop(state, "power")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            (old, pl.with_prop(state, "power", &power.to_string()))
        } else {
            let old = if pl.prop(state, "powered") == Some("true") {
                15
            } else {
                0
            };
            (
                old,
                pl.with_prop(state, "powered", if power > 0 { "true" } else { "false" }),
            )
        };
        if power > 0 {
            self.schedule(p, crate::redstone::plate_ticks(name));
        }
        if (old > 0) == (power > 0) && old == power {
            return;
        }
        if let Some(next) = next {
            self.set_block(p, next);
        }
        if (old > 0) != (power > 0) {
            self.block_sound(
                None,
                &crate::redstone::plate_sound(name, power > 0),
                p,
                1.0,
                1.0,
            );
            self.emit_vibration(
                [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5],
                if power > 0 {
                    "minecraft:block_activate"
                } else {
                    "minecraft:block_deactivate"
                },
            );
        }
        self.redstone_update(&crate::redstone::near(p));
        self.redstone_update(&crate::redstone::near(crate::redstone::step(p, 0)));
    }

    /// Отложенный тик блока: кнопка отжимается, факел гаснет или загорается,
    /// повторитель переключается, лампа гаснет, плита проверяется.
    /// `TargetBlock.updateRedstoneOutput`: попадание выставляет `power` по
    /// расстоянию от центра блока и планирует сброс.
    ///
    /// Ось попадания — та, куда летела стрела; `dist` считается по двум
    /// другим осям, поэтому центр даёт 15, край — 1.
    pub(super) fn target_hit(
        &self,
        arrow: i32,
        pos: [f64; 3],
        vel: [f64; 3],
        owner: Option<Uuid>,
        direct: &str,
    ) {
        let mut at = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        // Снаряд останавливается у самой грани, поэтому `pos` может лежать
        // ещё в предыдущем блоке. Как и ванильный `BlockHitResult`, берём блок
        // за ближайшей гранью по направлению движения.
        if !self
            .block(at)
            .is_some_and(|s| self.state_name(s) == "minecraft:target")
        {
            let mut best: Option<(f64, usize, i32)> = None;
            for axis in 0..3 {
                if vel[axis].abs() < 1e-9 {
                    continue;
                }
                let f = pos[axis] - pos[axis].floor();
                let (t, dir) = if vel[axis] > 0.0 {
                    (1.0 - f, 1)
                } else {
                    (f, -1)
                };
                if best.is_none_or(|(bt, _, _)| t < bt) {
                    best = Some((t, axis, dir));
                }
            }
            if let Some((_, axis, dir)) = best {
                let mut cand = at;
                cand[axis] += dir;
                if self
                    .block(cand)
                    .is_some_and(|s| self.state_name(s) == "minecraft:target")
                {
                    at = cand;
                }
            }
        }
        let Some(state) = self.block(at) else { return };
        let name = self.state_name(state);
        if name != "minecraft:target" {
            return;
        }
        let axis = dominant_axis(vel);
        let frac = |v: f64| (v - v.floor() - 0.5).abs();
        let (dx, dy, dz) = (frac(pos[0]), frac(pos[1]), frac(pos[2]));
        // `TargetBlock.getRedstoneStrength`: по оси попадания берутся две
        // другие оси — Y → (X, Z), Z → (X, Y), X → (Y, Z).
        let dist = match axis {
            1 => dx.max(dz),
            2 => dx.max(dy),
            _ => dy.max(dz),
        };
        // `Mth.ceil(15 * Mth.clamp((0.5 - dist) / 0.5, 0, 1))`, минимум 1.
        let strength = ((0.5 - dist) / 0.5).clamp(0.0, 1.0);
        let mut power = (15.0 * strength).ceil().max(1.0) as i32;
        if self.wants(Event::TargetHit) {
            let face = match axis {
                0 if vel[0] > 0.0 => "WEST",
                0 => "EAST",
                2 if vel[2] > 0.0 => "NORTH",
                2 => "SOUTH",
                _ if vel[1] > 0.0 => "DOWN",
                _ => "UP",
            };
            let reply = self.sync_event(Event::TargetHit, || {
                format!(
                    "{} {face} {power} E:{arrow}:{direct}:{}",
                    world_events::xyz(at),
                    entity_uuid(arrow)
                )
            });
            match reply.as_deref() {
                Some("c") => return,
                Some(r) => power = r.parse().map_or(power, |v: i32| v.clamp(0, 15)),
                None => {}
            }
        }
        let pl = &self.survival.placement;
        let Some(next) = pl.with_prop(state, "power", &power.to_string()) else {
            return;
        };
        self.set_block(at, next);
        self.update_power(next, at);
        // `ACTIVATION_TICKS_ARROWS` 20 для стрел, 8 для прочих снарядов.
        if let Some(uuid) = owner {
            self.award_stat(uuid, "minecraft:custom", "minecraft:target_hit", 1);
            let horizontal = self.player_at(uuid).map_or(0.0, |(p, _, _)| {
                ((pos[0] - p[0]).powi(2) + (pos[2] - p[2]).powi(2)).sqrt()
            });
            self.advancement_target_hit(uuid, power, horizontal);
        }
        let arrow = matches!(
            direct,
            "minecraft:arrow" | "minecraft:spectral_arrow" | "minecraft:trident"
        );
        self.schedule(at, if arrow { 20 } else { 8 });
    }

    /// `DaylightDetectorBlock.updateSignalStrength`: сила сигнала — небесный
    /// свет в клетке, у инвертированного датчика — дополнение до 15.
    ///
    /// Угол солнца берётся из таймлайна `OVERWORLD_DAY`: ключевые кадры
    /// `6000 → 0°` и `6000 → 360°` (к следующему полудню) с easing
    /// `symmetricCubicBezier(0.362, 0.241)`. После полудня (`π..2π`) угол
    /// тянется к `2π` с весом 0.2, и `power` умножается на косинус.
    /// `DaylightDetectorBlock.tickEntity`: раз в 20 тиков мира.
    pub(super) fn tick_daylight(&self) {
        if self.game_time().rem_euclid(20) != 0 {
            return;
        }
        let list: Vec<[i32; 3]> = self
            .sim()
            .daylight
            .lock()
            .unwrap()
            .iter()
            .copied()
            .collect();
        if list.is_empty() {
            return;
        }
        let ticking = self.block_ticking_set();
        for p in list {
            match self.block(p) {
                Some(s) if self.state_name(s) == "minecraft:daylight_detector" => {
                    if ticking.is_empty() || ticking.contains(&(p[0] >> 4, p[2] >> 4)) {
                        self.update_daylight(p);
                    }
                }
                _ => {
                    self.sim().daylight.lock().unwrap().remove(&p);
                }
            }
        }
    }

    pub(super) fn update_daylight(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else { return };
        let pl = &self.survival.placement;
        if self.state_name(state) != "minecraft:daylight_detector" {
            return;
        }
        let inverted = pl.prop(state, "inverted") == Some("true");
        let sky = self.with_world(|w| w.sky_light_at(pos)).unwrap_or(0) as i32;
        let weather = self.vars.weather();
        let darken = self.sky_darken_now(self.active_dim(), weather.rain, weather.thunder);
        let mut target = (sky - darken).max(0);
        if inverted {
            target = 15 - target;
        } else if target > 0 {
            let day = self.day_time.load(Ordering::Relaxed).rem_euclid(24000) as f32;
            let mut angle = sun_angle(day) * (std::f32::consts::PI / 180.0);
            let offset = if angle < std::f32::consts::PI {
                0.0
            } else {
                std::f32::consts::PI * 2.0
            };
            angle += (offset - angle) * 0.2;
            target = (target as f32 * angle.cos()).round() as i32;
        }
        let target = target.clamp(0, 15);
        let Some(next) = pl.with_prop(state, "power", &target.to_string()) else {
            return;
        };
        if next != state {
            self.set_block(pos, next);
            self.update_power(next, pos);
        }
    }

    pub(crate) fn scheduled_tick(&self, pos: [i32; 3], now: u64) {
        use crate::redstone as rs;
        let Some(state) = self.block(pos) else { return };
        if self.is_kind(state, kinds::LEAVES) {
            self.leaves_tick(pos, state);
            return;
        }
        if self.is_kind(state, kinds::SCAFFOLD) {
            self.scaffolding_tick(pos, state);
            return;
        }
        if self.support_tick(pos, state) {
            return;
        }
        let name = self.state_name(state).to_owned();
        if name == "minecraft:water" || name == "minecraft:bubble_column" {
            self.bubble_tick(pos, state);
            return;
        }
        if name == "minecraft:brittle_ice" || self.cauldron_drip(pos, state) {
            return;
        }
        if name == dried_ghast::NAME {
            self.dried_ghast_tick(pos, state);
            return;
        }
        if name == "minecraft:frosted_ice" {
            self.frosted_ice_tick(pos, state);
            return;
        }
        // `FrogspawnBlock.tick`: без воды под икрой — сломать, иначе вылупить
        // 2–5 головастиков со звуком `block.frogspawn.hatch`.
        if name == "minecraft:frogspawn" {
            if self.frogspawn_survives(pos) {
                self.hatch_frogspawn(pos);
            } else if let Some(air) = self.survival.block_defaults.get("minecraft:air").copied() {
                self.set_block(pos, air);
            }
            return;
        }
        // `FarmlandBlock.tick`: солидный блок сверху — вернуть базовый блок.
        if name == "minecraft:farmland" {
            let above = [pos[0], pos[1] + 1, pos[2]];
            if self.block(above).is_some_and(|s| {
                crate::soil::farmland_cover_breaks(
                    self.survival.placement.solid(s),
                    self.state_name(s),
                )
            }) && let Some(&dirt) = self.survival.block_defaults.get("minecraft:dirt")
            {
                self.fade_block(pos, dirt);
            }
            return;
        }
        // `BushBlock.tick`: грядки под культурой больше нет — сломать с дропом.
        if crate::soil::needs_farmland_support(&name) {
            let below = [pos[0], pos[1] - 1, pos[2]];
            if !self
                .block(below)
                .is_some_and(|s| self.state_name(s) == "minecraft:farmland")
            {
                self.pop_block(pos, state);
            }
            return;
        }
        let pl = &self.survival.placement;
        let at = |p: [i32; 3]| self.block(p).unwrap_or(AIR);
        let w = rs::World {
            pl,
            at: &at,
            output: &|p| self.redstone_output(p),
            analog: &|p, d| self.analog_at(p, d),
            frame: &|q, d| self.item_frame_signal(q, d),
        };
        if name == "minecraft:composter" {
            // `ComposterBlock.tick`: запланированный с 7-го уровня тик
            // переводит компостер в 8 и играет `block.composter.ready`.
            if pl.prop(state, "level") == Some("7")
                && let Some(next) = pl.with_prop(state, "level", "8")
            {
                self.set_block(pos, next);
                self.block_sound(None, "minecraft:block.composter.ready", pos, 1.0, 1.0);
            }
            return;
        }
        if matches!(
            name.as_str(),
            "minecraft:open_eyeblossom" | "minecraft:closed_eyeblossom"
        ) {
            self.eyeblossom_tick(pos, state, false);
        } else if rs::is_button(&name) {
            if pl.prop(state, "powered") == Some("true")
                && let Some(off) = pl.with_prop(state, "powered", "false")
            {
                self.set_block(pos, off);
                let (sound, v, p) = rs::click_sound(&name, false);
                self.block_sound(None, &sound, pos, v, p);
                self.update_power(off, pos);
                self.emit_vibration(
                    [
                        pos[0] as f64 + 0.5,
                        pos[1] as f64 + 0.5,
                        pos[2] as f64 + 0.5,
                    ],
                    "minecraft:block_deactivate",
                );
            }
        } else if crate::fire::is_fire(&name) {
            self.fire_tick(pos, state);
        } else if rs::is_plate(&name) {
            self.update_plate(pos);
        } else if rs::is_tripwire(&name) {
            // `TripWireBlock.tick`: перепроверить, стоит ли кто-то на нити.
            if pl.prop(state, "powered") == Some("true") {
                self.tripwire_check(pos);
            }
        } else if rs::is_sculk_shrieker(&name) {
            self.shrieker_tick(pos, state);
        } else if rs::is_sculk_sensor(&name) {
            // `SculkSensorBlock.tick`: активный гаснет, отдохнувший — в покой.
            let phase =
                rs::SculkPhase::parse(pl.prop(state, "sculk_sensor_phase").unwrap_or("inactive"));
            match rs::sculk_tick(phase) {
                rs::SculkTick::Deactivate => self.deactivate_sculk(pos, state),
                rs::SculkTick::Reset => {
                    if let Some(next) = pl.with_prop(state, "sculk_sensor_phase", "inactive") {
                        self.set_block(pos, next);
                        // `sculk_clicking_stop` только не в воде.
                        if pl.prop(state, "waterlogged") != Some("true") {
                            let pitch = rand::random::<f32>() * 0.2 + 0.8;
                            self.block_sound(
                                None,
                                "minecraft:block.sculk_sensor.clicking_stop",
                                pos,
                                1.0,
                                pitch,
                            );
                        }
                    }
                }
                rs::SculkTick::Nothing => {}
            }
        } else if rs::is_tripwire_hook(&name) {
            // `TripWireHookBlock.tick`: полный пересчёт цепи.
            self.tripwire_hook_state(pos, false, true, -1, None);
        } else if rs::is_lightning_rod(&name) {
            // `LightningRodBlock.tick`: погасить после импульса.
            if let Some(off) = pl.with_prop(state, "powered", "false") {
                self.set_block(pos, off);
                self.lightning_rod_neighbours(pos, off);
            }
        } else if rs::is_lectern(&name) {
            // `LecternBlock.tick`: снять сигнал перелистывания.
            if let Some(off) = pl.with_prop(state, "powered", "false") {
                self.set_block(pos, off);
                self.wake_near(pos);
            }
        } else if rs::is_detector_rail(&name) {
            // `DetectorRailBlock.tick`: пока рельс нажат, перепроверять, стоит
            // ли ещё вагонетка. Вагонеток пока нет, поэтому нажатие снимается
            // на первой же проверке — но правило «сигнал держится, пока есть
            // вагонетка» уже на месте.
            if pl.prop(state, "powered") == Some("true") && !self.detector_rail_pressed(pos) {
                if let Some(off) = pl.with_prop(state, "powered", "false") {
                    self.set_block(pos, off);
                    self.redstone_update(&crate::redstone::near(pos));
                }
            } else if pl.prop(state, "powered") == Some("true") {
                self.schedule(pos, crate::redstone::DETECTOR_RAIL_CHECK_PERIOD);
            }
        } else if crate::pistons::is_piston(&name) {
            self.check_piston(pos);
        } else if name == "minecraft:dispenser" || name == "minecraft:dropper" {
            self.dispense(pos);
        } else if name == crafter::CRAFTER {
            self.crafter_craft(pos);
        } else if rs::is_observer(&name) {
            // Импульс: включиться на 2 тика, затем погаснуть.
            let on = pl.prop(state, "powered") != Some("true");
            if let Some(n) = pl.with_prop(state, "powered", if on { "true" } else { "false" }) {
                let back = w.observer_back(pos);
                self.set_block(pos, n);
                if on {
                    // После правки: следующий наблюдатель успевает встать раньше.
                    self.schedule(pos, 2);
                }
                self.redstone_update(&rs::beyond(back));
            }
        } else if name == "minecraft:target" {
            // `TargetBlock.ACTIVATION_TICKS_*`: через свой срок `power`
            // возвращается в ноль.
            if let Some(off) = pl.with_prop(state, "power", "0") {
                self.set_block(pos, off);
                self.update_power(off, pos);
            }
        } else if name == "minecraft:daylight_detector" {
            // `DaylightDetectorBlock.updateSignalStrength`: цель — небесный
            // свет в клетке, дальше `power` от угла солнца.
            self.update_daylight(pos);
        } else if rs::is_comparator(&name) {
            let out = w.comparator_target(pos);
            let old = self.comparator_output(pos);
            let powered = if out > 0 { "true" } else { "false" };
            if out != old || pl.prop(state, "powered") != Some(powered) {
                self.sim().comparators.lock().unwrap().insert(pos, out);
                let mut nbt = self.block_entity(pos).map(|b| b.nbt).unwrap_or_default();
                nbt.insert("OutputSignal".into(), Tag::Int(out));
                self.set_block_entity(
                    pos,
                    Some(BlockEntity {
                        id: "minecraft:comparator".into(),
                        nbt,
                    }),
                );
                if let Some(n) = pl.with_prop(state, "powered", powered) {
                    self.set_block(pos, n);
                }
                let front = w.repeater_front(pos);
                self.redstone_update(&rs::beyond(front));
            }
        } else if rs::is_lamp(&name) {
            if pl.prop(state, "lit") == Some("true")
                && !w.powered(pos)
                && let Some(off) = pl.with_prop(state, "lit", "false")
            {
                self.set_block(pos, off);
            }
        } else if rs::is_torch(&name) {
            let lit = pl.prop(state, "lit") == Some("true");
            let off = w.torch_off(pos);
            // `isToggledTooFrequently`: 8 переключений за 60 тиков — перегорел.
            let mut toggles = self.sim().torch_toggles.lock().unwrap();
            let list = toggles.entry(pos).or_default();
            list.retain(|&t| t + rs::BURNOUT_WINDOW > now);
            let mut cools = self.sim().torch_cool.lock().unwrap();
            let next = if lit && off {
                list.push(now);
                if list.len() >= rs::BURNOUT_COUNT {
                    let pitch = 2.6 + (rand::random::<f32>() - rand::random::<f32>()) * 0.8;
                    self.block_sound(None, rs::BURNOUT, pos, 0.5, pitch);
                    cools.insert(pos, now + rs::BURNOUT_COOLDOWN);
                    self.schedule(pos, rs::BURNOUT_COOLDOWN);
                }
                Some("false")
            } else if !lit && !off && cools.get(&pos).is_some_and(|until| *until > now) {
                None
            } else if !lit && !off && list.len() < rs::BURNOUT_COUNT {
                cools.remove(&pos);
                Some("true")
            } else {
                None
            };
            drop(cools);
            if list.is_empty() {
                toggles.remove(&pos);
            }
            drop(toggles);
            if let Some(v) = next
                && let Some(n) = pl.with_prop(state, "lit", v)
            {
                self.set_block(pos, n);
                self.redstone_update(&rs::around(pos));
            }
        } else if rs::is_repeater(&name) {
            if w.repeater_locked(pos) {
                return;
            }
            let powered = pl.prop(state, "powered") == Some("true");
            let input = w.repeater_input(pos);
            if powered && input {
                return;
            }
            // Выключенный повторитель включается и без входа: короткий импульс
            // растягивается до своей задержки (`DiodeBlock.tick`).
            let next = if powered { "false" } else { "true" };
            if let Some(n) = pl.with_prop(state, "powered", next) {
                let front = w.repeater_front(pos);
                self.set_block(pos, n);
                if !powered && !input {
                    self.schedule_as(pos, rs::repeater_delay(pl, state), VERY_HIGH);
                }
                self.redstone_update(&rs::beyond(front));
            }
        } else if command_blocks::is_command_block(&name) {
            self.command_block_tick(pos, state, &w);
        }
    }

    /// Изменение около `origins`: опоры компонентов, форма и сила проводов,
    /// реакция дверей, ламп, факелов и повторителей (`neighborChanged`).
    pub(super) fn redstone_update(&self, origins: &[[i32; 3]]) {
        use crate::redstone as rs;
        let pl = &self.survival.placement;
        let mut pending = Wave::parse(origins);
        // Блоки волны: один лок мира на позицию, а не на каждый запрос сигнала.
        let cache: std::cell::RefCell<FastMap<[i32; 3], Option<u32>>> = Default::default();
        let get = |p: [i32; 3]| *cache.borrow_mut().entry(p).or_insert_with(|| self.block(p));
        let put = |p: [i32; 3], n: u32| {
            self.set_block(p, n);
            cache.borrow_mut().insert(p, Some(n));
        };
        // Провода, чья сеть уже решена в этом вызове: повторный `solve` дал бы то же.
        let mut solved: FastSet<[i32; 3]> = FastSet::default();
        for _ in 0..64 {
            if pending.list.is_empty() {
                break;
            }
            let at = |p: [i32; 3]| get(p).unwrap_or(AIR);
            let w = rs::World {
                pl,
                at: &at,
                output: &|p| self.redstone_output(p),
                analog: &|p, d| self.analog_at(p, d),
                frame: &|q, d| self.item_frame_signal(q, d),
            };
            let mut next = Wave::default();
            let mut wires = Vec::new();
            for &(p, why, sides) in &pending.list {
                let s = at(p);
                if s == AIR {
                    continue;
                }
                if pl.support.is_empty() {
                    // Опора в незагруженном чанке — не трогать.
                    if w.supported(p) == Some(false)
                        && (0..6).all(|d| get(rs::step(p, d)).is_some())
                    {
                        self.pop_block(p, s);
                        cache.borrow_mut().clear();
                        solved.clear();
                        next.full(p);
                        continue;
                    }
                } else if why & SHAPE != 0
                    && pl.support.reacts(s)
                    && (2..6).all(|d| get(rs::step(p, d)).is_some())
                {
                    let reaction = if pl.support.is_portal(s) {
                        self.portal_reaction(p, s, &|q| pending.changed(q))
                    } else {
                        self.neighbour_reaction(p, s, why & (OWN | NEAR) == OWN, sides, &at)
                    };
                    match reaction {
                        block_updates::Reaction::Keep => {}
                        block_updates::Reaction::Put(n) => {
                            put(p, n);
                            next.shape(p);
                        }
                        block_updates::Reaction::Changed => {
                            cache.borrow_mut().clear();
                            solved.clear();
                            let mut list = Vec::new();
                            self.wake_into(&mut list, p, s);
                            next.extend(&list);
                            continue;
                        }
                    }
                }
                if !rs::is_wire(self.state_name(s)) {
                    continue;
                }
                let shape = w.wire_shape(p);
                let mut n = s;
                for (i, v) in shape.iter().enumerate() {
                    if let Some(m) = pl.with_prop(n, rs::DIRS[i + 2], v) {
                        n = m;
                    }
                }
                if n != s {
                    solved.clear();
                    put(p, n);
                    next.shape(p);
                    // `updateIndirectNeighbourShapes`: провода по диагонали.
                    for d in 2..6 {
                        let q = rs::step(p, d);
                        next.push(rs::step(q, 0), WIRE);
                        next.push(rs::step(q, 1), WIRE);
                    }
                }
                if why & (POWER | OWN) != 0 && !solved.contains(&p) {
                    wires.push(p);
                }
            }
            // Изменённые провода сети — одним событием плагинам.
            let mut changes = Vec::new();
            for (p, power) in w.solve(&wires) {
                solved.insert(p);
                let old: i32 = pl
                    .prop(at(p), "power")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                if old != power {
                    changes.push((p, old, power));
                }
            }
            let powers = if changes.is_empty() {
                Vec::new()
            } else {
                self.redstone_events(&changes)
            };
            for (&(p, _, _), power) in changes.iter().zip(powers) {
                let s = at(p);
                if let Some(n) = pl.with_prop(s, "power", &power.to_string())
                    && n != s
                {
                    put(p, n);
                    next.extend(&rs::around(p));
                }
            }
            for &(p, why, _) in &pending.list {
                let s = at(p);
                // `RailBlock.updateState`: сигнал переключает развилку.
                if why & SOURCE != 0 && pl.support.is_rail(s) && pl.rail_switches(p, &at) {
                    for (q, n) in pl.rails(p, w.powered(p), &at) {
                        if n != at(q) {
                            put(q, n);
                            next.full(q);
                        }
                    }
                    continue;
                }
                // Нить пересчитывает соединения по соседу.
                if chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE) {
                    self.refresh_tripwire_shape(p);
                    cache.borrow_mut().remove(&p);
                    continue;
                }
                // Нотный блок: сосед сверху или снизу меняет инструмент.
                if why & SHAPE != 0 && rs::is_note_block(self.state_name(s)) {
                    let tuned = self.note_instrument_at(p, s);
                    if tuned != s {
                        put(p, tuned);
                        next.shape(p);
                    }
                }
                // Проигрыватель замечает сундук над собой.
                if why & (SHAPE | POWER) != 0 && self.state_name(s) == jukebox::JUKEBOX {
                    let updated = self.jukebox_refreshed(p, s);
                    if updated != s {
                        put(p, updated);
                        next.shape(p);
                    }
                }
                if why & POWER == 0 && (why & OWN == 0 || !on_place(self.state_name(s))) {
                    continue;
                }
                // `PistonHeadBlock.neighborChanged`: голова передаёт сигнал
                // основанию.
                if self.state_name(s) == "minecraft:piston_head" {
                    if let Some(f) = pl.prop(s, "facing").and_then(rs::dir_index) {
                        self.check_piston(rs::step(p, f ^ 1));
                    }
                    continue;
                }
                // Две самые частые проверки — по флагам состояния: имя
                // (срез строки из таблицы) нужно только остальным веткам.
                if rs::openable(self.state_name(s)) {
                    self.refresh_openable(p, true);
                    cache.borrow_mut().clear();
                    continue;
                }
                // `BellBlock.neighborChanged`: сигнал звонит в колокол.
                if self.state_name(s) == "minecraft:bell" {
                    self.bell_signal(p, s, w.powered(p));
                    cache.borrow_mut().remove(&p);
                    continue;
                }
                // `neighborChanged` нотного блока играет ноту на фронте.
                if rs::is_note_block(self.state_name(s)) {
                    self.note_signal_update(p);
                    cache.borrow_mut().remove(&p);
                    continue;
                }
                // У крюка в ванили нет `neighborChanged`: цепь считается
                // только по своему тику, который планирует нить. Немедленный
                // пересчёт здесь дал бы рекурсию через `notifyNeighbors`.
                if chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE_HOOK) {
                    continue;
                }
                if rs::is_torch(self.state_name(s)) {
                    if (pl.prop(s, "lit") == Some("true")) == w.torch_off(p)
                        && !self.sim().redstone_ticks.lock().unwrap().will_tick(p)
                    {
                        self.schedule(p, 2);
                    }
                    continue;
                }
                let name = self.state_name(s);
                // `CommandBlock.neighborChanged`: фронт сигнала и авто-повтор.
                if command_blocks::is_command_block(name) {
                    self.command_block_update(p, &w);
                    continue;
                }
                // `PoweredRailBlock.updateState`: свой сигнал или сигнал по
                // цепочке того же рельса до 8 звеньев.
                if (name == "minecraft:powered_rail" || name == "minecraft:activator_rail")
                    && let Some(shape) = pl.prop(s, "shape").and_then(crate::minecart::Shape::parse)
                {
                    let rail_at = |q: [i32; 3]| {
                        let t = at(q);
                        if self.state_name(t) != name {
                            return None;
                        }
                        let sh = crate::minecart::Shape::parse(pl.prop(t, "shape")?)?;
                        Some((sh, pl.prop(t, "powered") == Some("true")))
                    };
                    let signal = |q: [i32; 3]| w.powered(q);
                    let on = w.powered(p)
                        || crate::minecart::rail_signal(p, shape, true, 0, &rail_at, &signal)
                        || crate::minecart::rail_signal(p, shape, false, 0, &rail_at, &signal);
                    if on != (pl.prop(s, "powered") == Some("true"))
                        && let Some(n) =
                            pl.with_prop(s, "powered", if on { "true" } else { "false" })
                    {
                        put(p, n);
                        next.full(p);
                        next.full([p[0], p[1] - 1, p[2]]);
                        if shape.is_slope() {
                            next.full([p[0], p[1] + 1, p[2]]);
                        }
                    }
                } else if rs::is_lamp(name) {
                    let lit = pl.prop(s, "lit") == Some("true");
                    let powered = w.powered(p);
                    if powered && !lit {
                        if self.redstone_event(p, 0, 15) == 15
                            && let Some(n) = pl.with_prop(s, "lit", "true")
                        {
                            put(p, n);
                        }
                    } else if !powered && lit {
                        self.schedule(p, 4);
                    }
                } else if rs::is_torch(name) {
                    if (pl.prop(s, "lit") == Some("true")) == w.torch_off(p) {
                        self.schedule(p, 2);
                    }
                } else if crate::pistons::is_piston(name) {
                    self.check_piston(p);
                    cache.borrow_mut().clear();
                    solved.clear();
                } else if name == "minecraft:hopper" {
                    // Сигнал выключает воронку (`HopperBlock.checkPoweredState`).
                    let enabled = if w.powered(p) { "false" } else { "true" };
                    if let Some(n) = pl.with_prop(s, "enabled", enabled)
                        && n != s
                    {
                        put(p, n);
                    }
                    let now = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed);
                    self.sim()
                        .hopper_ticks
                        .lock()
                        .unwrap()
                        .schedule(p, now, false);
                    self.mark_work();
                } else if name.ends_with("copper_bulb") {
                    // `CopperBulbBlock.checkAndFlip`: фронт сигнала
                    // переключает свет, спад только снимает `powered`.
                    let powered = w.powered(p);
                    if powered != (pl.prop(s, "powered") == Some("true")) {
                        let lit = pl.prop(s, "lit") == Some("true");
                        let mut n = s;
                        if powered {
                            let sound = if lit { "turn_off" } else { "turn_on" };
                            let sound = format!("minecraft:block.copper_bulb.{sound}");
                            self.block_sound(None, &sound, p, 1.0, 1.0);
                            n = pl
                                .with_prop(n, "lit", if lit { "false" } else { "true" })
                                .unwrap_or(n);
                        }
                        n = pl
                            .with_prop(n, "powered", if powered { "true" } else { "false" })
                            .unwrap_or(n);
                        put(p, n);
                        next.full(p);
                    }
                } else if name == "minecraft:tnt" && w.powered(p) {
                    if self.prime_tnt(p, crate::tnt::FUSE, "REDSTONE", None, None) {
                        cache.borrow_mut().clear();
                        next.full(p);
                    }
                } else if self.is_kind(s, kinds::SHELF) {
                    if self.power_shelf(p, s, w.powered(p)) {
                        cache.borrow_mut().clear();
                        next.full(p);
                    }
                } else if is_head(name) {
                    // `AbstractSkullBlock.neighborChanged`: правка с флагом 2.
                    let on = if w.powered(p) { "true" } else { "false" };
                    if let Some(n) = pl.with_prop(s, "powered", on).filter(|&n| n != s) {
                        put(p, n);
                    }
                } else if name == crafter::CRAFTER {
                    // `CrafterBlock.neighborChanged`: фронт — крафт через 4
                    // тика, спад гасит `triggered` и `crafting`.
                    let powered = w.powered(p);
                    let triggered = pl.prop(s, "triggered") == Some("true");
                    if powered && !triggered {
                        self.schedule(p, crate::hoppers::DISPENSE_DELAY);
                        if let Some(n) = pl.with_prop(s, "triggered", "true") {
                            put(p, n);
                        }
                        self.crafter_set_triggered(p, true);
                    } else if !powered && triggered {
                        if let Some(n) = pl
                            .with_prop(s, "triggered", "false")
                            .and_then(|n| pl.with_prop(n, "crafting", "false"))
                        {
                            put(p, n);
                        }
                        self.crafter_set_triggered(p, false);
                    }
                } else if name == "minecraft:dispenser" || name == "minecraft:dropper" {
                    // Фронт сигнала (и квази-связность сверху) — выдать через 4 тика.
                    let powered = w.powered(p) || w.powered(rs::step(p, 1));
                    let triggered = pl.prop(s, "triggered") == Some("true");
                    if powered != triggered {
                        if powered {
                            self.schedule(p, crate::hoppers::DISPENSE_DELAY);
                        }
                        if let Some(n) =
                            pl.with_prop(s, "triggered", if powered { "true" } else { "false" })
                        {
                            put(p, n);
                        }
                    }
                } else if rs::is_comparator(name) {
                    let target = w.comparator_target(p);
                    if !self.sim().redstone_ticks.lock().unwrap().will_tick(p)
                        && (target != self.comparator_output(p)
                            || (target > 0) != (pl.prop(s, "powered") == Some("true")))
                    {
                        let first = self.diode_leads(w.repeater_front(p), pl.prop(s, "facing"));
                        self.schedule_as(p, 2, if first { HIGH } else { 0 });
                    }
                } else if rs::is_repeater(name) {
                    let locked = w.repeater_locked(p);
                    if let Some(n) =
                        pl.with_prop(s, "locked", if locked { "true" } else { "false" })
                        && n != s
                    {
                        put(p, n);
                    }
                    let powered = pl.prop(s, "powered") == Some("true");
                    if !locked
                        && powered != w.repeater_input(p)
                        && !self.sim().redstone_ticks.lock().unwrap().will_tick(p)
                    {
                        let priority =
                            if self.diode_leads(w.repeater_front(p), pl.prop(s, "facing")) {
                                EXTREMELY_HIGH
                            } else if powered {
                                VERY_HIGH
                            } else {
                                HIGH
                            };
                        self.schedule_as(p, crate::redstone::repeater_delay(pl, s), priority);
                    }
                }
            }
            pending = next;
        }
    }
}
