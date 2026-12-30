//! Пул потоков тика: сущности считаются параллельно, а их последствия
//! (пакеты, звуки, удары, выпадения) сливаются последовательно в порядке
//! обхода. Поэтому результат тика тот же, что у последовательного прохода:
//! каждый кусок пишет только в своих сущностей и в свой буфер, а мир в это
//! время только читается.
//!
//! Число потоков — `CHUNKWAKE_TICK_THREADS`, по умолчанию половина ядер (до 16):
//! вторая половина остаётся генерации, свету и сессиям.

use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// Верхний предел потоков пула из профиля памяти (0 — авто).
static LIMIT: AtomicUsize = AtomicUsize::new(0);

/// Ограничить число потоков пула до первого обращения к нему.
/// Нужно low-профилю: каждый поток rayon — стек и арена аллокатора.
pub fn set_thread_limit(n: usize) {
    LIMIT.store(n.max(1), Ordering::Relaxed);
}

static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();

/// Зовёт `f` на каждом потоке пула и не ждёт. Пул, который ещё не
/// понадобился, не строится. Потоку нечем иначе вернуть свою пустую память.
pub fn on_each(f: fn()) {
    if let Some(pool) = POOL.get() {
        pool.spawn_broadcast(move |_| f());
    }
}

fn pool() -> &'static rayon::ThreadPool {
    POOL.get_or_init(|| {
        let limit = LIMIT.load(Ordering::Relaxed);
        let threads = std::env::var("CHUNKWAKE_TICK_THREADS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or_else(|| {
                let auto = std::thread::available_parallelism()
                    .map_or(1, |n| n.get())
                    .div_ceil(2)
                    .clamp(1, 16);
                if limit == 0 { auto } else { auto.min(limit) }
            });
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("tick-{i}"))
            .build()
            .expect("пул потоков тика")
    })
}

/// Потоков в пуле тика.
pub fn threads() -> usize {
    pool().current_num_threads()
}

/// Регионный тик вместо кусков: `CHUNKWAKE_TICK_REGIONS=1` (по умолчанию
/// куски). Спрашивается один раз: тик идёт двадцать раз в секунду.
pub fn regions_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("CHUNKWAKE_TICK_REGIONS").as_deref() == Ok("1"))
}

/// Печать раскладки регионов: `CHUNKWAKE_TICK_DEBUG=1`.
fn tick_debug() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("CHUNKWAKE_TICK_DEBUG").as_deref() == Ok("1"))
}

/// Вход в общую работу. Старший бит — работа кончилась, остальное — сколько
/// помощников сейчас внутри.
#[derive(Default)]
struct Gate {
    state: AtomicUsize,
    panicked: std::sync::atomic::AtomicBool,
    lock: Mutex<()>,
    idle: std::sync::Condvar,
}

const CLOSED: usize = 1 << (usize::BITS - 1);

impl Gate {
    /// `false` — помощник проснулся, когда всё уже посчитано.
    fn enter(&self) -> bool {
        self.state
            .try_update(Ordering::Acquire, Ordering::Relaxed, |s| {
                (s & CLOSED == 0).then_some(s + 1)
            })
            .is_ok()
    }

    fn leave(&self) {
        if self.state.fetch_sub(1, Ordering::Release) == CLOSED + 1 {
            // Под замком: иначе сигнал проскочит между проверкой и сном.
            drop(self.lock.lock().unwrap());
            self.idle.notify_all();
        }
    }

    /// Больше никого не впускает и ждёт вошедших.
    fn close(&self) {
        self.state.fetch_or(CLOSED, Ordering::Relaxed);
        let empty = || self.state.load(Ordering::Acquire) == CLOSED;
        // Последний кусок досчитывают микросекунды: сон и пробуждение дороже.
        for _ in 0..2000 {
            if empty() {
                return;
            }
            std::hint::spin_loop();
        }
        let mut guard = self.lock.lock().unwrap();
        while !empty() {
            guard = self.idle.wait(guard).unwrap();
        }
    }
}

/// Зовёт `work` здесь и на `helpers` потоках пула. Возвращается, когда
/// вышли все, кто успел начать. Спящий поток пула просыпается десятки
/// микросекунд; `rayon::scope` ждал бы и его, даже если работы уже нет.
fn share(helpers: usize, work: &(dyn Fn() + Sync)) {
    struct Job(*const (dyn Fn() + Sync));
    // SAFETY: за указателем `Sync`-замыкание, звать его можно с любого потока.
    unsafe impl Send for Job {}
    impl Job {
        /// # Safety
        /// Замыкание ещё живо.
        unsafe fn call(&self) {
            unsafe { (*self.0)() }
        }
    }
    struct Close<'a>(&'a Gate);
    impl Drop for Close<'_> {
        fn drop(&mut self) {
            self.0.close();
        }
    }
    let gate = std::sync::Arc::new(Gate::default());
    // SAFETY: меняется только срок жизни в типе указателя. По указателю ходят
    // лишь между `enter` и `leave`, а `Close` не выпускает отсюда — и при
    // панике — пока вошедшие не вышли.
    let work_ptr: *const (dyn Fn() + Sync + 'static) = unsafe { std::mem::transmute(work) };
    {
        let _close = Close(&gate);
        for _ in 0..helpers {
            let (gate, job) = (gate.clone(), Job(work_ptr));
            pool().spawn(move || {
                if !gate.enter() {
                    return;
                }
                // SAFETY: `enter` впустил, значит `share` ещё не вернулась.
                let call = std::panic::AssertUnwindSafe(|| unsafe { job.call() });
                if std::panic::catch_unwind(call).is_err() {
                    gate.panicked.store(true, Ordering::Relaxed);
                }
                gate.leave();
            });
        }
        work();
    }
    assert!(
        !gate.panicked.load(Ordering::Relaxed),
        "поток пула тика упал"
    );
}

/// Делит `items` на подряд идущие куски не короче `min_chunk`, считает `f`
/// по кускам параллельно и возвращает результаты в порядке кусков. Мало
/// элементов или один поток — один вызов `f` на текущем потоке, без пула.
pub fn chunks<T: Send, R: Send>(
    items: &mut [T],
    min_chunk: usize,
    f: impl Fn(&mut [T]) -> R + Sync,
) -> Vec<R> {
    // Проверяем длину до `threads()`: иначе пул потоков строился бы даже
    // на одном мобе, хотя параллелить там нечего.
    if items.len() < min_chunk.max(1) * 2 || LIMIT.load(Ordering::Relaxed) == 1 {
        return vec![f(items)];
    }
    let n = threads();
    if n <= 1 {
        return vec![f(items)];
    }
    // Кусков в 4 раза больше потоков: мобы неравны по цене (поиск пути), и
    // мелкие куски выравнивают нагрузку.
    let size = items.len().div_ceil(n * 4).max(min_chunk.max(1));
    let pieces = items.len().div_ceil(size);
    // Вызывающий поток разбирает куски вместе с пулом: на небольшой работе
    // пул просыпается дольше, чем считает, и тик ждал бы его впустую.
    let queue = Mutex::new(items.chunks_mut(size).enumerate());
    let done = Mutex::new(Vec::with_capacity(pieces));
    let drain = || {
        loop {
            let Some((i, piece)) = queue.lock().unwrap().next() else {
                return;
            };
            let out = f(piece);
            done.lock().unwrap().push((i, out));
        }
    };
    share(n.min(pieces - 1), &drain);
    let mut done = done.into_inner().unwrap();
    done.sort_unstable_by_key(|&(i, _)| i);
    done.into_iter().map(|(_, out)| out).collect()
}

/// Сколько разных регионов при размере `1 << shift` чанков.
fn count_regions<T>(items: &[T], chunk: &impl Fn(&T) -> (i32, i32), shift: u32) -> usize {
    // FxHash: это горячий путь тика, SipHash на тысячах сущностей заметен.
    let mut seen = rustc_hash::FxHashSet::with_capacity_and_hasher(items.len(), Default::default());
    for it in items {
        let (cx, cz) = chunk(it);
        seen.insert((cx >> shift, cz >> shift));
    }
    seen.len()
}

/// Размер региона: обычно 8x8 чанков (shift 3), но если регионов меньше,
/// чем потоков пула, регион дробится до 4x4, 2x2, 1x1. Иначе пул простаивает
/// (A/B с двумя 8x8-регионами давал 2 задачи на 8 потоков и был медленнее
/// кусков). Внутри региона сущности независимы: удары и дроп между ними идут
/// через очередь, поэтому дробление не меняет результат тика.
fn pick_shift<T>(items: &[T], chunk: &impl Fn(&T) -> (i32, i32), threads: usize) -> (u32, usize) {
    let mut chosen = (3u32, 0usize);
    for shift in [3u32, 2, 1, 0] {
        let regions = count_regions(items, chunk, shift);
        chosen = (shift, regions);
        if threads <= 1 || regions >= threads {
            break;
        }
    }
    chosen
}

/// Делит `items` по регионам и считает `f` на каждом. Размер региона
/// адаптивный (см. [`pick_shift`]): при нехватке регионов он дробится, чтобы
/// задач было не меньше потоков, а при избытке соседние регионы
/// группируются в задачи (примерно вчетверо больше потоков).
///
/// Порядок регионов и элементов внутри них детерминирован (сортировка по
/// ключу), поэтому слияние результатов совпадает с последовательным обходом:
/// побочные эффекты (удары, дроп, звуки) применяются в стабильном порядке.
pub fn regions<T: Send, R: Send>(
    items: &mut [T],
    chunk: impl Fn(&T) -> (i32, i32) + Sync,
    f: impl Fn(&mut [T]) -> R + Sync,
) -> Vec<R> {
    if items.is_empty() {
        return Vec::new();
    }
    let limit = LIMIT.load(Ordering::Relaxed);
    if items.len() < 2 || limit == 1 {
        // Параллелить нечего или профиль прямо запретил: пул не поднимаем.
        items.sort_by_key(|it| chunk(it));
        return vec![f(items)];
    }
    let n = threads();
    if n <= 1 {
        items.sort_by_key(|it| chunk(it));
        return vec![f(items)];
    }
    let (shift, _) = pick_shift(items, &chunk, n);
    let cell = |it: &T| {
        let (cx, cz) = chunk(it);
        (cx >> shift, cz >> shift)
    };
    items.sort_by_key(|it| cell(it));
    // Границы регионов в индексах элементов.
    let mut bounds = Vec::new();
    bounds.push(0usize);
    for i in 1..items.len() {
        if cell(&items[i]) != cell(&items[i - 1]) {
            bounds.push(i);
        }
    }
    bounds.push(items.len());
    let regions = bounds.len() - 1;
    if regions <= 1 {
        return vec![f(items)];
    }
    // Соседние регионы сливаются в задачу по бюджету сущностей: маленькие
    // регионы (пара мобов) не должны превращаться в 50 задач — настройка
    // задачи (with_dim, 16 буферов эффектов, rand) дороже самих мобов.
    // Регион при этом никогда не режется: задача = целые регионы.
    let target = n.max(1).min(regions);
    let budget = items.len().div_ceil(target).max(1);
    let mut slices = Vec::new();
    let mut rest = items;
    let mut region = 0usize;
    while region < regions {
        let start = bounds[region];
        let mut end_region = region;
        let mut count = 0usize;
        while end_region < regions && (count == 0 || count < budget) {
            count += bounds[end_region + 1] - bounds[end_region];
            end_region += 1;
        }
        let len = bounds[end_region] - start;
        let (head, tail) = rest.split_at_mut(len);
        slices.push(head);
        rest = tail;
        region = end_region;
    }
    if tick_debug() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static CALLS: AtomicU64 = AtomicU64::new(0);
        if CALLS.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
            eprintln!(
                "tick regions: threads={n} shift={shift} regions={regions} tasks={}",
                slices.len()
            );
        }
    }
    pool().install(|| slices.into_par_iter().map(&f).collect())
}

/// Параллельная карта строго по регионам: границы задач совпадают с
/// границами регионов (регионы не сливаются). Нужна блочным фазам
/// Folia-режима: воркер региона не трогает чужие регионы напрямую, а
/// складывает правки в очередь.
pub fn regions_strict<T: Send, K: Ord + Copy + Send, R: Send>(
    items: &mut [T],
    key: impl Fn(&T) -> K + Sync,
    f: impl Fn(&mut [T]) -> R + Sync,
) -> Vec<R> {
    if items.is_empty() {
        return Vec::new();
    }
    items.sort_by_key(|it| key(it));
    let mut bounds = vec![0usize];
    for i in 1..items.len() {
        if key(&items[i]) != key(&items[i - 1]) {
            bounds.push(i);
        }
    }
    bounds.push(items.len());
    if bounds.len() <= 2 || LIMIT.load(Ordering::Relaxed) == 1 {
        return vec![f(items)];
    }
    let n = threads();
    if n <= 1 {
        return vec![f(items)];
    }
    let mut slices = Vec::new();
    let mut rest = items;
    for w in bounds.windows(2) {
        let (head, tail) = rest.split_at_mut(w[1] - w[0]);
        slices.push(head);
        rest = tail;
    }
    pool().install(|| slices.into_par_iter().map(&f).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn chunks_keep_order() {
        let mut v: Vec<u32> = (0..10_000).collect();
        let parts = super::chunks(&mut v, 16, |c| {
            for x in c.iter_mut() {
                *x *= 2;
            }
            c.to_vec()
        });
        let flat: Vec<u32> = parts.into_iter().flatten().collect();
        assert_eq!(flat, (0..10_000).map(|x| x * 2).collect::<Vec<_>>());
    }

    #[test]
    fn late_helpers_never_touch_finished_work() {
        // Помощников больше, чем работы: большинство приходит к закрытой двери.
        for round in 0..500u64 {
            let mut v: Vec<u64> = (0..5).map(|i| i + round).collect();
            let sum: u64 = super::chunks(&mut v, 1, |c| c.iter().sum::<u64>())
                .into_iter()
                .sum();
            assert_eq!(sum, 10 + 5 * round);
        }
    }

    #[test]
    fn panic_waits_for_the_others() {
        let mut v: Vec<u64> = (0..64).collect();
        let hit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            super::chunks(&mut v, 1, |c| assert!(!c.contains(&40)))
        }));
        assert!(hit.is_err());
        // Пул после этого работает.
        assert_eq!(
            super::chunks(&mut v, 1, |c| c.len()).iter().sum::<usize>(),
            64
        );
    }

    #[test]
    fn adaptive_shift_splits_when_few_regions() {
        // 16 чанков подряд = 2 региона 8x8. На 8 потоков регион дробится
        // до 4x4 (8 регионов), но не мельче.
        let v: Vec<(i32, i32)> = (0..16).map(|cx| (cx, 0)).collect();
        assert_eq!(super::pick_shift(&v, &|c: &(i32, i32)| *c, 8), (1, 8));
        // На 24 потока — до 2x2 (16 регионов): ровно столько, сколько нужно.
        assert_eq!(super::pick_shift(&v, &|c: &(i32, i32)| *c, 24), (0, 16));
        // Два потока — хватает одного 8x8-региона? Нет: их два, это >= 2,
        // поэтому остаётся 8x8.
        assert_eq!(super::pick_shift(&v, &|c: &(i32, i32)| *c, 2), (3, 2));
    }

    #[test]
    fn regions_merge_small_regions_into_few_tasks() {
        // 7 регионов по 100 сущностей: маленькие регионы сливаются так,
        // чтобы задач было не больше потоков пула и регион не резался.
        let mut v: Vec<(i32, i32)> = (0..700).map(|i| ((i / 100) * 8, 0)).collect();
        let parts = super::regions(&mut v, |c: &(i32, i32)| *c, |slice| slice.len());
        let n = super::threads();
        assert_eq!(parts.len(), n.clamp(1, 7));
        assert!(parts.iter().all(|len| len % 100 == 0), "регион разрезан");
    }

    #[test]
    fn regions_keep_order_and_merge_adjacent() {
        // Чанки 0..64 по x, по одному элементу: 8 регионов 8x8.
        let mut v: Vec<((i32, i32), u64)> = (0..64).map(|cx| ((cx, 0), cx as u64)).collect();
        let n = super::threads();
        let (shift, _) = super::pick_shift(&v, &|x: &((i32, i32), u64)| x.0, n);
        let parts = super::regions(
            &mut v,
            |(c, _)| *c,
            |slice| slice.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        );
        let flat: Vec<u64> = parts.into_iter().flatten().collect();
        // Регионы идут по возрастанию ключа, внутри — исходный порядок.
        let mut expected: Vec<u64> = (0..64u64).collect();
        expected.sort_by_key(|cx| (*cx as i32 >> shift, 0));
        assert_eq!(flat, expected);
    }
}
