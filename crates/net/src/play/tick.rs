//! Тик сервера и его фазы.

use super::*;

/// Вернуть системе страницы кучи, которыми владеет текущий поток.
///
/// Аллокатор у каждого потока свой, и страницы, освобождённые другими,
/// возвращает только их владелец. Выбирает аллокатор сборка сервера, поэтому
/// поток тика получает от неё готовую функцию.
pub static THREAD_TRIM: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Приёмник профиля по фазам: секунда и замеры.
///
/// Функция, а не ссылка на `Live`: `net` не должен знать про `chunkwake-metrics`
/// ничего сверх типов замеров, а тесты и лаборатория подключают свой приёмник
/// или обходятся без него.
pub type ProfileSink = Arc<dyn Fn(u64, &[f32; chunkwake_metrics::PHASE_COUNT]) + Send + Sync>;

/// `/debug start`: куда писать профиль и сколько тиков уже записано.
pub struct DebugProfile {
    pub(super) path: std::path::PathBuf,
    pub(super) file: std::io::BufWriter<std::fs::File>,
    pub(super) ticks: u32,
}

#[chunkwake_units::own_unit]
impl DebugProfile {
    /// Создаёт файл рядом с миром: `debug/<время>.txt`.
    pub fn create(dir: &std::path::Path) -> Option<Self> {
        let dir = dir.join("debug");
        std::fs::create_dir_all(&dir).ok()?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = dir.join(format!("profile-{stamp}.txt"));
        let file = std::fs::File::create(&path).ok()?;
        Some(Self {
            path,
            file: std::io::BufWriter::new(file),
            ticks: 0,
        })
    }

    pub(super) fn write(&mut self, tick: u64, work_ms: f64) {
        use std::io::Write;
        if self.ticks < 20 * 60 * 5 && writeln!(self.file, "{tick}\t{work_ms:.3}").is_ok() {
            self.ticks += 1;
        }
    }
}

/// Поток генерации уступает обычному тику: ядра заняты, но не в ущерб ему.
#[cfg(windows)]
pub(crate) fn background_priority() {
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn SetThreadPriority(handle: *mut std::ffi::c_void, priority: i32) -> i32;
    }
    /// `THREAD_PRIORITY_BELOW_NORMAL`.
    const BELOW_NORMAL: i32 = -1;
    // SAFETY: псевдо-дескриптор текущего потока (-2), меняется только его приоритет.
    unsafe {
        SetThreadPriority(GetCurrentThread(), BELOW_NORMAL);
    }
}

#[cfg(not(windows))]
pub(crate) fn background_priority() {}

#[own_unit]
impl PlayPlan {
    /// Номер последнего серверного тика: один на все измерения.
    pub fn server_tick(&self) -> u64 {
        self.server_ticks.load(Ordering::Relaxed)
    }

    /// Один тик мира. Отдельный метод, а не тело `spawn_tick`: его зовут и
    /// бенчмарки, и тесты, и по нему же видно, где стоит ранний выход простоя.
    ///
    /// Фазы меряются `Instant` на рабочем тике всегда: медленный тик должен
    /// назвать виновника без `/debug start`. Замок профиля при этом не берётся,
    /// пока профиль выключен. Простой (пустые очереди) по-прежнему не меряем:
    /// там чтение часов дороже самого тика.
    pub fn tick_once(&self) {
        use chunkwake_metrics::profile::*;
        // Счётчик тиков — один на сервер, как `ServerLevel.tick` у ванили:
        // раньше его двигал `tick_redstone` каждого измерения, и задержки
        // блоков в Аду/Краю/динамических мирах умножались на число миров.
        self.server_ticks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let started = Instant::now();
        let profiling = self.profiling.load(Ordering::Relaxed);
        if self.paused_when_empty() {
            // Как у Paper: мир стоит, а планировщик плагинов идёт.
            if let Some(h) = self.hooks() {
                h.tick(0.0);
            }
            self.ticks.lock().unwrap().last_interval_ms(started);
            return;
        }
        // Простой: никого нет и все очереди пусты — тик сводится к времени.
        if self.idle() {
            self.advance_time();
            if profiling {
                let mut watch = Stopwatch::start();
                // Вся работа такого тика — часы мира: подсистемы не запускались,
                // и приписывать время им нельзя.
                watch.lap(PH_TIME);
                self.record_tick(started, Some(&watch));
            } else {
                // Простой не замеряется, но отметку интервала всё равно
                // сдвигаем: иначе его длительность припишется первому
                // рабочему тику и попадёт в `gap` — в `/tps`, `late` и worst gap.
                self.ticks.lock().unwrap().last_interval_ms(started);
            }
            return;
        }
        let mut watch = Stopwatch::start();
        let measured = self.run_phases(Some(&mut watch), started);
        // Работа кончилась? Следующий тик снова станет простым: пересчёт
        // здесь, потому что только здесь видны все очереди после фаз.
        self.recompute_work();
        if measured {
            watch.lap(PH_TIME);
        }
        self.record_tick(started, measured.then_some(&watch));
    }

    /// Все подсистемы за тик, с отметкой времени после каждой.
    ///
    /// `false` — фазы не сняты (несколько измерений параллельно: одни часы
    /// нельзя делить между потоками).
    pub(super) fn run_phases(
        &self,
        mut watch: Option<&mut chunkwake_metrics::profile::Stopwatch>,
        tick_started: std::time::Instant,
    ) -> bool {
        use chunkwake_metrics::profile::*;
        let lap = |phase: usize, watch: &mut Option<&mut chunkwake_metrics::profile::Stopwatch>| {
            if let Some(w) = watch.as_deref_mut() {
                w.lap(phase);
            }
        };
        // У каждого мира свой тик, как `ServerLevel.tick` у ванили: фазы ниже
        // идут под `with_dim`, поэтому `sim()`, блоки и рассылки — его.
        // Один `watch` нельзя делить между потоками: под параллелью профиль
        // отключается. Порядок захвата блокировок в тик-пути канонический
        // (docs/lock-order.md), поэтому измерения можно тикать одновременно.
        crate::mobs::HURT.store(false, Ordering::Relaxed);
        let dims = self.ticking_dims();
        let parallel = parallel_dims() && dims.len() > 1;
        let measured = watch.is_some() && !parallel;
        if parallel {
            watch = None;
            std::thread::scope(|scope| {
                let handles: Vec<_> = dims
                    .iter()
                    .map(|&dim| {
                        scope.spawn(move || {
                            let mut none: Option<&mut chunkwake_metrics::profile::Stopwatch> = None;
                            with_dim(dim, || self.run_dim_phases(&mut none));
                        })
                    })
                    .collect();
                for handle in handles {
                    let _ = handle.join();
                }
            });
        } else {
            for dim in dims {
                with_dim(dim, || self.run_dim_phases(&mut watch));
            }
        }
        self.flush_blocks();
        lap(PH_BLOCKS, &mut watch);
        self.flush_moves();
        self.tick_player_triggers();
        self.tick_advancements();
        self.tick_crowds();
        self.tick_bodies();
        self.tick_shoulders();
        lap(PH_MOVES, &mut watch);
        if let Some(h) = self.hooks() {
            h.tick(tick_started.elapsed().as_secs_f64() * 1000.0);
        }
        lap(PH_PLUGINS, &mut watch);
        self.advance_time();
        self.tick_sleep();
        measured
    }

    /// Миры, которые тикают: оверворлд всегда (как и раньше — по нему
    /// работают тесты и лаборатория без игроков), остальные — если там есть
    /// игрок или `/forceload`. Чанки пустого мира у ванили выгружены.
    pub(super) fn ticking_dims(&self) -> Vec<Dimension> {
        let occupied: FastSet<Dimension> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .map(|p| p.dimension)
            .collect();
        let mut dims: Vec<Dimension> = self
            .dims
            .iter()
            .filter(|(dim, state)| {
                state.enabled.load(std::sync::atomic::Ordering::Acquire)
                    && (**dim == Dimension::Overworld
                        || occupied.contains(dim)
                        || !state.sim.forced.lock().unwrap().is_empty())
            })
            .map(|(dim, _)| *dim)
            .collect();
        dims.sort();
        dims
    }

    /// Пачка `/forceload` за тик: команда только ставит чанк в очередь.
    pub(super) fn drain_force_queue(&self) {
        const BUDGET: usize = 16;
        let batch: Vec<(i32, i32)> = {
            let mut queue = self.sim().force_queue.lock().unwrap();
            let n = queue.len().min(BUDGET);
            queue.drain(..n).collect()
        };
        for (x, z) in batch {
            if self.chunk_forced((x, z)) {
                self.load_chunk(x, z, true);
            }
        }
    }

    /// Фазы тика одного мира.
    pub(super) fn run_dim_phases(
        &self,
        watch: &mut Option<&mut chunkwake_metrics::profile::Stopwatch>,
    ) {
        use chunkwake_metrics::profile::*;
        let lap = |phase: usize, watch: &mut Option<&mut chunkwake_metrics::profile::Stopwatch>| {
            if let Some(w) = watch.as_deref_mut() {
                w.lap(phase);
            }
        };
        self.flush_light();
        self.refresh_simulated();
        self.admit_arrived();
        self.watch_lifecycle();
        self.drain_force_queue();
        self.tick_game_tests();
        lap(PH_REFRESH, watch);
        // Порядок `ServerLevel.tick`: функции по расписанию, отложенные тики
        // блоков и жидкостей, чанки (появление мобов, случайные тики),
        // события блоков, сущности, блок-сущности. От него зависят задержки
        // схем: поршень толкает в свой тик, а доезжает после сущностей.
        let sim = self.sim();
        sim.handling_tick.store(true, Ordering::Relaxed);
        self.tick_scheduled_functions();
        {
            let _edit = self.world_edit.lock().unwrap();
            self.tick_blocks(watch);
        }
        self.raid_tick();
        self.tick_natural_spawn();
        self.tick_phantom_spawner();
        if self.active_dim() == Dimension::Overworld {
            self.patrol_tick();
            self.siege_tick();
        }
        lap(PH_ANIMALS, watch);
        self.tick_random_blocks();
        self.tick_precipitation();
        lap(PH_RANDOM, watch);
        {
            let _edit = self.world_edit.lock().unwrap();
            self.run_block_events();
        }
        lap(PH_PISTONS, watch);
        sim.handling_tick.store(false, Ordering::Relaxed);
        // Жители с диска и из `/summon` тикают уже в этот тик.
        self.admit_villagers();
        // Сущности тикают по старшинству: мобы стоят раньше своих снарядов и
        // выпавших вещей, а созданное в этой фазе ждёт следующего тика.
        sim.newborn.store(
            self.next_entity_id.load(Ordering::Relaxed),
            Ordering::Relaxed,
        );
        self.drain_knockbacks();
        self.drain_wounds();
        self.drop_deaths();
        self.tick_mobs();
        self.raid_joins();
        self.tick_villagers();
        lap(PH_MOBS, watch);
        self.tick_items();
        lap(PH_ITEMS, watch);
        self.tick_arrows();
        self.tick_eyes();
        lap(PH_ARROWS, watch);
        self.tick_area_clouds();
        self.tick_tnt();
        self.tick_armor_stands();
        self.tick_falling_blocks();
        self.tick_lightning();
        // Второй обход — только если в этот тик кого-то ранили.
        if crate::mobs::HURT.load(Ordering::Relaxed) {
            self.drain_knockbacks();
            self.drain_wounds();
            self.drop_deaths();
        }
        self.tick_pregnant_frogs();
        self.tick_minecarts();
        self.tick_boats();
        self.vehicle_tick_events();
        self.tick_leashes();
        self.tick_fishing();
        self.tick_item_frames();
        self.tick_paintings();
        self.tick_props();
        self.carry_loose();
        self.drain_lifecycle();
        self.tick_beacons();
        self.tick_conduits();
        self.tick_bells();
        lap(PH_MOBS, watch);
        self.tick_animals();
        lap(PH_ANIMALS, watch);
        self.tick_orbs();
        lap(PH_ORBS, watch);
        {
            let _edit = self.world_edit.lock().unwrap();
            self.scan_steps();
            lap(PH_PLATES, watch);
            self.finish_moves(self.server_ticks.load(Ordering::Relaxed));
            lap(PH_PISTONS, watch);
            self.tick_hoppers();
            self.tick_daylight();
            if self.server_ticks.load(Ordering::Relaxed).is_multiple_of(5) {
                self.recheck_lids();
            }
            lap(PH_HOPPERS, watch);
        }
        self.tick_furnaces();
        lap(PH_FURNACES, watch);
        self.tick_brewing();
        self.tick_campfires();
        self.tick_hives();
        self.tick_jukeboxes();
        self.tick_crafters();
        self.tick_trial_blocks();
        lap(PH_CAMPFIRES, watch);
        self.tick_copper_chests();
        self.tick_dragon_fight();
        self.tick_dragons();
        self.tick_shriekers();
        self.tick_bosses();
        self.tick_vibrations();
        lap(PH_WORLD, watch);
        self.publish_tracked();
        lap(PH_TRACKING, watch);
    }

    /// Медленный тик: фазы и размеры карт, без замка профиля.
    ///
    /// Порог тот же, что раньше у `slow tick` — дольше пяти обычных тиков.
    /// В строке только фазы от 1 мс, по убыванию: по ней видно, мобы это,
    /// жидкости или редстоун.
    pub(super) fn log_slow_tick(
        &self,
        work_ms: f64,
        watch: Option<&chunkwake_metrics::profile::Stopwatch>,
    ) {
        let (mobs, sim, fluids, arrows) = self.tick_pressure();
        let tnt: usize = self
            .dims
            .values()
            .map(|state| state.sim.tnt.lock().unwrap().len())
            .sum();
        let phases = watch
            .map(|w| {
                use chunkwake_metrics::profile::{PHASE_COUNT, PHASES};
                let marks = w.marks();
                let mut idx: Vec<usize> = (0..PHASE_COUNT).filter(|&i| marks[i] >= 1.0).collect();
                if idx.is_empty()
                    && let Some(i) = (0..PHASE_COUNT).max_by(|&a, &b| marks[a].total_cmp(&marks[b]))
                    && marks[i] > 0.0
                {
                    idx.push(i);
                }
                idx.sort_by(|&a, &b| marks[b].total_cmp(&marks[a]));
                idx.into_iter()
                    .map(|i| format!("{}={:.0}", PHASES[i], marks[i]))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        tracing::debug!(
            "slow tick: {work_ms:.0} ms mobs={mobs} sim={sim} fluids={fluids} arrows={arrows} tnt={tnt} {phases}"
        );
    }

    /// Живые мобы, чанки симуляции, очередь жидкостей и стрелы по всем мирам.
    pub(super) fn tick_pressure(&self) -> (usize, usize, usize, usize) {
        let mut mobs = 0usize;
        let mut sim = 0usize;
        let mut fluids = 0usize;
        let mut arrows = 0usize;
        for state in self.dims.values() {
            mobs += state.sim.mobs.lock().unwrap().len();
            sim += state.simulated.lock().unwrap().len();
            fluids += state.sim.fluid_ticks.lock().unwrap().len();
            arrows += state.sim.arrows.lock().unwrap().len();
        }
        (mobs, sim, fluids, arrows)
    }

    /// Замер тика: MSPT, интервал, профиль `/debug` и профиль по фазам.
    ///
    /// Интервал считается между **началами** тиков: `started` — это момент
    /// старта текущего тика, поэтому `last_interval_ms` вызывается первым,
    /// до добавления замера.
    pub(super) fn record_tick(
        &self,
        started: Instant,
        watch: Option<&chunkwake_metrics::profile::Stopwatch>,
    ) {
        let now = Instant::now();
        let work = now.duration_since(started).as_secs_f64() * 1000.0;
        let mut ticks = self.ticks.lock().unwrap();
        let gap = ticks.last_interval_ms(started);
        ticks.record(work, gap);
        let tick = ticks.total();
        drop(ticks);
        if work > (TICK * 5).as_secs_f64() * 1000.0 {
            self.log_slow_tick(work, watch);
        }
        // Профиль включают командой `/debug start`: без него замок не берётся
        // вовсе (на пустом сервере это половина цены тика).
        if !self.profiling.load(Ordering::Relaxed) {
            return;
        }
        let Some(watch) = watch else { return };
        if let Some(profile) = self.debug_profile.lock().unwrap().as_mut() {
            profile.write(tick, work);
        }
        // Секунда профиля — по тем же часам, что и снимок метрик.
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Some(sink) = self.profile_sink.lock().unwrap().as_ref() {
            sink(at, &watch.marks());
        }
    }

    /// Ничего не может случиться в этом тике: нет игроков, сущностей и
    /// отложенной работы. `advance_time` всё равно идёт — часы мира должны
    /// тикать, даже когда в мире никого нет.
    ///
    /// Проверка — одно атомарное чтение: флаг ставят все, кто добавляет работу,
    /// а в конце каждого рабочего тика он пересчитывается
    /// ([`Self::recompute_work`]). Пробовать здесь десяток мьютексов значило
    /// платить за простой больше, чем за сам тик.
    /// `MinecraftServer.tickServer`: пустой сервер через заданное время встаёт.
    fn paused_when_empty(&self) -> bool {
        let limit = self.empty_pause.limit();
        if limit == 0 {
            return false;
        }
        let empty = self.hub.players.lock().unwrap().is_empty()
            && self.ticks.lock().unwrap().sprint_left() == 0;
        let Some(ticks) = self.empty_pause.count(empty) else {
            return false;
        };
        if ticks == limit {
            tracing::info!("Server empty for {} seconds, pausing", limit / 20);
            self.request_save();
        }
        true
    }

    /// `pause-when-empty-seconds`: ноль и меньше — не останавливаться.
    pub fn set_pause_when_empty(&self, seconds: i32) {
        self.empty_pause.seconds.store(seconds, Ordering::Relaxed);
    }

    pub(super) fn idle(&self) -> bool {
        !self.work_pending.load(Ordering::Relaxed) && self.hooks().is_none()
    }

    /// Отмечает, что появилась работа (сущность, игрок, отложенный тик).
    pub(super) fn mark_work(&self) {
        self.work_pending.store(true, Ordering::Relaxed);
    }

    /// Пересчитывает флаг по фактическому содержимому мира: зовётся в конце
    /// рабочего тика, когда все фазы уже отработали.
    pub(super) fn recompute_work(&self) {
        let busy = !self.hub.players.lock().unwrap().is_empty()
            || self.dims.values().any(|d| d.sim.busy());
        self.work_pending.store(busy, Ordering::Relaxed);
    }
}

/// Остановка пустого сервера (`emptyTicks`, `pauseWhenEmptySeconds`).
#[derive(Default)]
pub(crate) struct EmptyPause {
    pub(super) seconds: std::sync::atomic::AtomicI32,
    ticks: std::sync::atomic::AtomicU32,
    /// Плагины, запретившие остановку (`Server.allowPausing`).
    pub(super) holds: std::sync::atomic::AtomicU32,
}

impl EmptyPause {
    /// Порог в тиках; ноль — остановка выключена.
    fn limit(&self) -> u32 {
        u32::try_from(self.seconds.load(Ordering::Relaxed))
            .unwrap_or(0)
            .saturating_mul(20)
    }

    /// Ещё один тик: `Some(сколько пуст)` — сервер стоит.
    fn count(&self, empty: bool) -> Option<u32> {
        if !empty || self.holds.load(Ordering::Relaxed) > 0 {
            self.ticks.store(0, Ordering::Relaxed);
            return None;
        }
        let ticks = self.ticks.load(Ordering::Relaxed).saturating_add(1);
        self.ticks.store(ticks, Ordering::Relaxed);
        (ticks >= self.limit()).then_some(ticks)
    }

    pub(super) fn paused(&self) -> bool {
        self.limit() > 0 && self.ticks.load(Ordering::Relaxed) >= self.limit()
    }
}

/// Сколько просроченных тиков отбросить: `MinecraftServer.runServer` у Paper
/// догоняет не больше пяти (`misc.catchup-ticks`).
pub(super) fn skipped_ticks(late: Duration, interval: Duration) -> u32 {
    const CATCH_UP: u128 = 5;
    // Тик, до срока которого прошло `late`, сам входит в число опоздавших.
    let behind = late.as_nanos() / interval.as_nanos().max(1) + 1;
    u32::try_from(behind.saturating_sub(CATCH_UP)).unwrap_or(u32::MAX - 1)
}

#[own_unit]
impl PlayPlan {
    /// Запускает тик рассылки движений: раз в 50 мс одна пачка на всех.
    ///
    /// Скорость, остановку и шаги задают `/tick rate`, `/tick freeze` и
    /// `/tick step`: интервал пересчитывается, когда меняется скорость, а
    /// замороженный сервер тикает только по шагам.
    ///
    /// Тик живёт на своём потоке: задача рантайма перескакивала между его
    /// потоками, теряя кэш, а таймер Tokio на Windows ходит по 15 мс, и тики
    /// шли через 46 и 62 мс вместо 50. Ответ приходит, когда поток вышел
    /// ([`Self::stop_tick`]).
    pub fn spawn_tick(self: &Arc<Self>) -> tokio::sync::oneshot::Receiver<()> {
        let plan = Arc::downgrade(self);
        let (done, finished) = tokio::sync::oneshot::channel();
        let runtime = tokio::runtime::Handle::current();
        // Номер идущего тика; ноль — тик закончен.
        let running = Arc::new(std::sync::atomic::AtomicU64::new(0));
        watch_tick(Arc::downgrade(self), running.clone());
        let body = move || {
            let mut number = 0;
            let _done = done;
            let _runtime = runtime.enter();
            let mut interval = TICK;
            let mut next = Instant::now();
            let mut rate = 20.0;
            loop {
                // Без игроков тик ничего не ждёт: можно отдать память.
                if let Some(trim) = THREAD_TRIM.get()
                    && let Some(plan) = plan.upgrade()
                    && plan.hub.players.lock().unwrap().is_empty()
                {
                    trim();
                }
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                // Опоздавшие тики догоняем, но не все: после подвисания мир
                // иначе нёсся бы ускоренно, пока не отыграет каждый.
                next += interval * (1 + skipped_ticks(next.elapsed(), interval));
                let Some(plan) = plan.upgrade() else { return };
                if plan.tick_stopped.load(Ordering::Relaxed) {
                    return;
                }
                // Скорость и заморозка живут в замерах: там же их видят команды.
                let (new_rate, frozen, step, sprint, done) = {
                    let mut ticks = plan.ticks.lock().unwrap();
                    let new_rate = ticks.rate();
                    let sprint = ticks.take_sprint();
                    let done = !sprint && ticks.sprint_done();
                    let step = !done && ticks.take_step();
                    (new_rate, ticks.frozen(), step, sprint, done)
                };
                if done {
                    plan.finish_sprint(None);
                    next = Instant::now() + interval;
                    continue;
                }
                if (new_rate - rate).abs() > f64::EPSILON {
                    rate = new_rate;
                    interval = Duration::from_secs_f64(1.0 / rate);
                    next = Instant::now() + interval;
                }
                if frozen && !step {
                    continue;
                }
                // Задача плагина («создал сущность → настроил») не рвётся тиком
                // мира. Долгая ждёт не больше тика и мир не останавливает.
                if let Some(hooks) = plan.hooks() {
                    hooks.settle(TICK);
                }
                plan.ticking.store(true, Ordering::Release);
                number += 1;
                running.store(number, Ordering::Relaxed);
                plan.tick_once();
                running.store(0, Ordering::Relaxed);
                plan.ticking.store(false, Ordering::Release);
                // `/tick sprint`: следующий тик сразу; сессиям — шанс взять
                // замки между тиками.
                if sprint {
                    next = Instant::now();
                    std::thread::yield_now();
                }
            }
        };
        std::thread::Builder::new()
            .name("tick".into())
            .spawn(body)
            .expect("поток тика");
        finished
    }

    /// Просит поток тика выйти: текущий тик он доведёт до конца.
    pub fn stop_tick(&self) {
        self.tick_stopped.store(true, Ordering::Relaxed);
    }

    /// Изменения блоков за тик: по кадру на секцию (`block_update` для одного
    /// блока, иначе `section_blocks_update`), одной рассылкой.
    /// Последняя правка клетки без флага 2: клиенту её не шлют. Правленная за
    /// тик раньше уйдёт со всеми.
    pub(super) fn unsent_block(&self, [x, y, z]: [i32; 3]) {
        let key = (self.active_dim(), [x >> 4, y >> 4, z >> 4]);
        let local = ((x & 15) << 8 | (z & 15) << 4 | (y & 15)) as u16;
        let mut pending = self.pending_blocks.lock().unwrap();
        let Some(cells) = pending.get_mut(&key) else {
            return;
        };
        let mut same = cells.iter().filter(|c| c.0 == local);
        if same.next().is_some() && same.next().is_none() {
            cells.retain(|c| c.0 != local);
            if cells.is_empty() {
                pending.remove(&key);
            }
        }
    }

    pub(super) fn flush_blocks(&self) {
        let pending = std::mem::take(&mut *self.pending_blocks.lock().unwrap());
        if pending.is_empty() {
            return;
        }
        let ids = self.ids;
        let batch: Vec<BlockItem> = pending
            .into_iter()
            .map(|((dim, [sx, sy, sz]), mut blocks)| {
                // Позиция — один раз, с последним состоянием, в порядке
                // набора позиций ванили.
                if blocks.len() > 1 {
                    blocks = section_order::vanilla_order(&blocks);
                }
                let packet = match blocks.as_slice() {
                    [(local, state)] => {
                        let l = *local as i32;
                        let pos = [
                            sx * 16 + (l >> 8),
                            sy * 16 + (l & 15),
                            sz * 16 + (l >> 4 & 15),
                        ];
                        play::block_update(ids.block_update, pos, *state as i32)
                    }
                    _ => play::section_blocks_update(
                        ids.section_blocks_update,
                        [sx, sy, sz],
                        &blocks,
                    ),
                };
                BlockItem {
                    dim,
                    chunk: (sx, sz),
                    frame: self.hub.frame(&packet),
                    raw: Arc::new(packet),
                }
            })
            .collect();
        let _ = self.hub.tx.send(Broadcast {
            skip: None,
            dim: None,
            only: None,
            packet: Arc::new(Vec::new()),
            raw: None,
            raw_spawn: None,
            entity: None,
            moves: None,
            blocks: Some(Arc::new(batch)),
        });
    }

    /// Собирает движения за тик в одну рассылку. Без движений ничего не шлёт.
    pub(super) fn flush_moves(&self) {
        let ids = self.ids;
        let mut batch = Vec::new();
        // Под замком — только сборка пакетов: сжатие zlib ниже, вне его.
        // Раньше `hub.frame` (полный zlib) шёл под `players`, и каждая сессия,
        // зовущая `moved()`, ждала чужое сжатие.
        let mut raw = Vec::new();
        let mut moved = Vec::new();
        {
            let mut players = self.hub.players.lock().unwrap();
            for p in players.values_mut().filter(|p| p.dirty) {
                p.dirty = false;
                moved.push(p.entry.uuid);
                let q = play::quantize(p.pos);
                p.moves = p.moves.wrapping_add(1);
                let delta = play::delta(p.base, q).filter(|_| p.moves % SYNC_EVERY != 0);
                // `ServerEntity.sendChanges`: пассажиру — только поворот, а
                // после высадки (`wasRiding`) — точное место.
                p.base = if p.riding { play::UNSENT } else { q };
                let e = p.at();
                let packet = match delta {
                    _ if p.riding => play::move_entity_rot(
                        ids.move_entity_rot,
                        e.entity_id,
                        e.yaw,
                        e.pitch,
                        p.on_ground,
                    ),
                    Some(d) => play::move_entity_pos_rot(
                        ids.move_entity_pos_rot,
                        e.entity_id,
                        d,
                        e.yaw,
                        e.pitch,
                        p.on_ground,
                    ),
                    None => play::entity_position_sync(
                        ids.entity_position_sync,
                        e.entity_id,
                        e.pos,
                        e.yaw,
                        e.pitch,
                        p.on_ground,
                    ),
                };
                let head = std::mem::take(&mut p.rotated)
                    .then(|| play::rotate_head(ids.rotate_head, e.entity_id, e.yaw));
                raw.push((e, packet, head));
            }
        }
        for uuid in moved {
            self.move_locator(uuid);
        }
        for (e, packet, head) in raw {
            let mut frame = self.hub.frame(&packet);
            if let Some(p) = head {
                frame.extend(self.hub.frame(&p));
            }
            batch.push(MoveItem { e, frame });
        }
        if batch.is_empty() {
            return;
        }
        let _ = self.hub.tx.send(Broadcast {
            skip: None,
            dim: None,
            only: None,
            packet: Arc::new(Vec::new()),
            raw: None,
            raw_spawn: None,
            entity: None,
            moves: Some(Arc::new(batch)),
            blocks: None,
        });
    }
}

/// Возвращает буфер тика в запас мира: следующий тик возьмёт его пустым.
pub(super) fn return_tick_buffer<T>(slot: &Mutex<Vec<T>>, buf: &mut Vec<T>) {
    buf.clear();
    *slot.lock().unwrap() = std::mem::take(buf);
}

/// Столько тик может идти, прежде чем в журнале появится предупреждение
/// (`WatchdogThread` у Paper: `early-warning-delay` — 10 секунд).
const STUCK_AFTER: Duration = Duration::from_secs(10);

/// Сторож тика: вставший мир сам ничего о себе не напишет. Замков не берёт —
/// их, возможно, и держит вставший поток.
fn watch_tick(plan: std::sync::Weak<PlayPlan>, running: Arc<std::sync::atomic::AtomicU64>) {
    let watch = move || {
        let (mut seen, mut since, mut told) = (0, Instant::now(), 0);
        while plan.strong_count() > 0 {
            std::thread::sleep(Duration::from_secs(1));
            let now = running.load(Ordering::Relaxed);
            if now == 0 || now != seen {
                if told > 0 {
                    tracing::warn!("the tick has finished, the world goes on");
                }
                (seen, since, told) = (now, Instant::now(), 0);
                continue;
            }
            let stuck = since.elapsed().as_secs() / STUCK_AFTER.as_secs();
            if stuck > told {
                told = stuck;
                tracing::error!(
                    "the tick has been running for {} s, the world is stopped (last finished phase: {})",
                    since.elapsed().as_secs(),
                    chunkwake_metrics::profile::last_phase().unwrap_or("none")
                );
            }
        }
    };
    let _ = std::thread::Builder::new()
        .name("tick-watchdog".into())
        .spawn(watch);
}

#[cfg(test)]
mod tick_schedule_tests {
    use super::{Duration, skipped_ticks};

    #[test]
    fn empty_server_pauses_after_the_limit_and_wakes_at_once() {
        use std::sync::atomic::Ordering::Relaxed;
        let pause = super::EmptyPause::default();
        assert_eq!(pause.limit(), 0);
        pause.seconds.store(-1, Relaxed);
        assert_eq!(pause.limit(), 0, "как у Paper: −1 не останавливает");
        pause.seconds.store(1, Relaxed);
        assert!((1..20).all(|_| pause.count(true).is_none()));
        assert_eq!(pause.count(true), Some(20));
        assert!(pause.paused());
        assert_eq!(pause.count(true), Some(21));
        assert_eq!(pause.count(false), None);
        assert!(!pause.paused());
        pause.holds.store(1, Relaxed);
        assert!((0..40).all(|_| pause.count(true).is_none()));
    }

    #[test]
    fn at_most_five_ticks_are_caught_up() {
        let interval = Duration::from_millis(50);
        assert_eq!(skipped_ticks(Duration::ZERO, interval), 0);
        // Пять опоздавших тиков отыгрываются все.
        assert_eq!(skipped_ticks(Duration::from_millis(249), interval), 0);
        assert_eq!(skipped_ticks(Duration::from_millis(250), interval), 1);
        assert_eq!(skipped_ticks(Duration::from_secs(10), interval), 196);
    }
}
