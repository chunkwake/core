//! Редстоун: отложенные тики, пластины, мишень, датчик света.

use super::*;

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
            self.redstone_update(&crate::redstone::around(p));
        });
        lap!(PH_DEFERRED);
        if !self.sim().redstone_ticks.lock().unwrap().is_empty() {
            // Расписание вдалеке не теряется: тик подождёт, пока чанк тикает.
            let due = self.take_ticking(&self.sim().redstone_ticks, now);
            self.run_block_regions(due, move |pos| self.scheduled_tick(pos, now));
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
        spots.extend(
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .filter(|e| e.mob.alive() && self.mob_is_simulated(&simulated, e.mob.pos))
                .map(|e| {
                    [
                        e.mob.pos[0].floor() as i32,
                        e.mob.pos[1].floor() as i32,
                        e.mob.pos[2].floor() as i32,
                    ]
                }),
        );
        spots.extend(self.sim().dropped.lock().unwrap().values().map(|d| {
            [
                d.pos[0].floor() as i32,
                d.pos[1].floor() as i32,
                d.pos[2].floor() as i32,
            ]
        }));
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
                            crate::redstone::is_sculk_sensor(self.state_name(s))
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
            // `SculkSensorBlock.stepOn`: наступили на сенсор — вибрация шага,
            // частота 1, источник — позиция шагнувшего.
            if let Some(state) = self.block(p)
                && crate::redstone::is_sculk_sensor(self.state_name(state))
            {
                let at = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5];
                self.sculk_step_on(p, at);
            }
        }
    }

    /// Игроки на плитах: нажать свободную (`checkPressed`), счёт для утяжелённых.
    pub(super) fn scan_plates(&self) {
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
            return;
        }
        let feet: Vec<[i32; 3]> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| {
                [
                    p.pos[0].floor() as i32,
                    (p.pos[1] + 0.01).floor() as i32,
                    p.pos[2].floor() as i32,
                ]
            })
            .collect();
        // Живые мобы жмут все плиты, как игроки.
        let mut feet = feet;
        feet.extend(
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .filter(|e| e.mob.alive() && self.mob_is_simulated(&simulated, e.mob.pos))
                .map(|e| {
                    let p = e.mob.pos;
                    [
                        p[0].floor() as i32,
                        (p[1] + 0.01).floor() as i32,
                        p[2].floor() as i32,
                    ]
                }),
        );
        // Плиты ищутся флагом состояния: имя блока тут нужно было только для
        // «это плита ли», а имя — это поиск в таблице и срез строки.
        use chunkwake_world::extra as xf;
        let mut on: FastMap<[i32; 3], usize> = FastMap::default();
        // Все клетки под ногами — под одним замком мира, а не `block()` со
        // своим замком на каждого моба. Пустая клетка (столбца нет)
        // перечитывается после через `block()`: в плоском мире это шаблон.
        let mut unsure: Vec<[i32; 3]> = Vec::new();
        self.with_world(|w| {
            for f in feet {
                match w.block(f) {
                    Some(s) => {
                        if chunkwake_world::has_extra(s, xf::PLATE) {
                            *on.entry(f).or_default() += 1;
                        }
                    }
                    None => unsure.push(f),
                }
            }
        });
        for f in unsure {
            if self
                .block(f)
                .is_some_and(|s| chunkwake_world::has_extra(s, xf::PLATE))
            {
                *on.entry(f).or_default() += 1;
            }
        }
        // Предметы жмут деревянные и утяжелённые плиты (каменные — только живые).
        // По клетке — число предметов: блок под стопкой читается один раз, а не на предмет.
        let mut items: FastMap<[i32; 3], usize> = FastMap::default();
        for d in self.sim().dropped.lock().unwrap().values() {
            let f = [
                d.pos[0].floor() as i32,
                (d.pos[1] + 0.01).floor() as i32,
                d.pos[2].floor() as i32,
            ];
            *items.entry(f).or_default() += 1;
        }
        for (f, n) in items {
            if self.block(f).is_some_and(|s| {
                chunkwake_world::has_extra(s, xf::PLATE)
                    && !chunkwake_world::has_extra(s, xf::LIVING_PLATE)
            }) {
                *on.entry(f).or_default() += n;
            }
        }
        let fresh: Vec<[i32; 3]> = on.keys().copied().collect();
        *self.sim().plates.lock().unwrap() = on;
        for p in fresh {
            let Some(state) = self.block(p) else { continue };
            let pl = &self.survival.placement;
            let pressed = pl.prop(state, "powered") == Some("true")
                || pl.prop(state, "power").is_some_and(|v| v != "0");
            // Утяжелённая плита пересчитывает силу каждый тик, пока на ней кто-то есть.
            if !pressed || chunkwake_world::has_extra(state, xf::WEIGHTED_PLATE) {
                self.update_plate(p);
            }
        }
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
        self.redstone_update(&crate::redstone::around(p));
        self.redstone_update(&crate::redstone::around(crate::redstone::step(p, 0)));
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
    pub(super) fn update_daylight(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else { return };
        let pl = &self.survival.placement;
        if self.state_name(state) != "minecraft:daylight_detector" {
            return;
        }
        let inverted = pl.prop(state, "inverted") == Some("true");
        let sky = self.with_world(|w| w.sky_light_at(pos)).unwrap_or(0) as i32;
        let mut target = sky;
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
                self.redstone_update(&crate::redstone::around(crate::redstone::place(pos, 0, 1)));
            }
        } else if rs::is_detector_rail(&name) {
            // `DetectorRailBlock.tick`: пока рельс нажат, перепроверять, стоит
            // ли ещё вагонетка. Вагонеток пока нет, поэтому нажатие снимается
            // на первой же проверке — но правило «сигнал держится, пока есть
            // вагонетка» уже на месте.
            if pl.prop(state, "powered") == Some("true") && !self.detector_rail_pressed(pos) {
                if let Some(off) = pl.with_prop(state, "powered", "false") {
                    self.set_block(pos, off);
                    self.redstone_update(&crate::redstone::around(pos));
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
            if on {
                self.schedule(pos, 2);
            }
            if let Some(n) = pl.with_prop(state, "powered", if on { "true" } else { "false" }) {
                let back = w.observer_back(pos);
                self.set_block(pos, n);
                self.redstone_update(&rs::around(back));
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
                self.redstone_update(&rs::around(pos));
                self.redstone_update(&rs::around(front));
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
                self.redstone_update(&rs::around(rs::step(pos, 1)));
            }
        } else if rs::is_repeater(&name) {
            if w.repeater_locked(pos) {
                return;
            }
            let powered = pl.prop(state, "powered") == Some("true");
            let input = w.repeater_input(pos);
            // К концу задержки вход уже выключен — импульс не проходит.
            if powered == input {
                return;
            }
            let next = if input { "true" } else { "false" };
            if let Some(n) = pl.with_prop(state, "powered", next) {
                let front = w.repeater_front(pos);
                self.set_block(pos, n);
                self.redstone_update(&rs::around(pos));
                self.redstone_update(&rs::around(front));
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
        let mut pending: Vec<[i32; 3]> = origins.to_vec();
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
            if pending.is_empty() {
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
            let mut next: Vec<[i32; 3]> = Vec::new();
            let mut wires = Vec::new();
            // Опоры и форма блоков зависят только от прямых соседей, а
            // `around` отдаёт и дальних (они нужны редстоуну): первые 7
            // позиций каждой группы — сам блок и его соседи.
            let grouped = pending
                .chunks(25)
                .all(|c| c.len() == 25 && c[24] == [c[0][0] + 2, c[0][1], c[0][2]]);
            for (i, &p) in pending.iter().enumerate() {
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
                        next.extend_from_slice(&rs::around(p));
                        continue;
                    }
                } else if (!grouped || i % 25 < 7)
                    && pl.support.reacts(s)
                    && (2..6).all(|d| get(rs::step(p, d)).is_some())
                {
                    match self.neighbour_reaction(p, s, grouped && i % 25 == 0, &at) {
                        block_updates::Reaction::Keep => {}
                        block_updates::Reaction::Put(n) => {
                            put(p, n);
                            next.extend_from_slice(&rs::around(p));
                        }
                        block_updates::Reaction::Changed => {
                            cache.borrow_mut().clear();
                            solved.clear();
                            next.extend_from_slice(&rs::around(p));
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
                    next.extend_from_slice(&rs::around(p));
                }
                if !solved.contains(&p) {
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
                    next.extend_from_slice(&rs::around(p));
                }
            }
            for &p in &pending {
                let s = at(p);
                // Две самые частые проверки — по флагам состояния: имя
                // (срез строки из таблицы) нужно только остальным веткам.
                if rs::openable(self.state_name(s)) {
                    self.refresh_openable(p, true);
                    cache.borrow_mut().clear();
                    continue;
                }
                // Нить и крюк пересчитывают соединения и цепь по соседу.
                if chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE) {
                    self.refresh_tripwire_shape(p);
                    continue;
                }
                // Нотный блок: `updateShape` по вертикальному соседу заново
                // выбирает инструмент (поставили камень под — звук сменился),
                // а `neighborChanged` играет ноту на фронте сигнала.
                if rs::is_note_block(self.state_name(s)) {
                    let tuned = self.note_instrument_at(p, s);
                    if tuned != s {
                        put(p, tuned);
                        next.extend_from_slice(&rs::around(p));
                    }
                    self.note_signal_update(p);
                    continue;
                }
                // У крюка в ванили нет `neighborChanged`: цепь считается
                // только по своему тику, который планирует нить. Немедленный
                // пересчёт здесь дал бы рекурсию через `notifyNeighbors`.
                if chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE_HOOK) {
                    continue;
                }
                if rs::is_torch(self.state_name(s)) {
                    if (pl.prop(s, "lit") == Some("true")) == w.torch_off(p) {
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
                        next.extend_from_slice(&rs::around(p));
                        next.extend_from_slice(&rs::around([p[0], p[1] - 1, p[2]]));
                        if shape.is_slope() {
                            next.extend_from_slice(&rs::around([p[0], p[1] + 1, p[2]]));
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
                        next.extend_from_slice(&rs::around(p));
                    }
                } else if name == "minecraft:tnt" && w.powered(p) {
                    if self.prime_tnt(p, crate::tnt::FUSE, "REDSTONE", None, None) {
                        cache.borrow_mut().clear();
                        next.extend_from_slice(&rs::around(p));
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
                    if w.comparator_target(p) != self.comparator_output(p) {
                        self.reschedule(p, 2);
                    }
                } else if rs::is_repeater(name) {
                    let locked = w.repeater_locked(p);
                    if let Some(n) =
                        pl.with_prop(s, "locked", if locked { "true" } else { "false" })
                        && n != s
                    {
                        put(p, n);
                    }
                    if !locked && (pl.prop(s, "powered") == Some("true")) != w.repeater_input(p) {
                        self.reschedule(p, crate::redstone::repeater_delay(pl, s));
                    }
                }
            }
            next.sort();
            next.dedup();
            pending = next;
        }
    }
}
