//! Счёт живой кучи для поиска памяти (признак `alloc-count`).
//!
//! Обёртка над mimalloc: на каждое выделение и освобождение — атомарное
//! сложение по классу размера (степень двойки). Сравнение живых байт с
//! закоммиченной памятью процесса отвечает, где память: в данных или в
//! удержании аллокатором. В обычной сборке не участвует.

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicI64, Ordering};

pub struct Counting;

const CLASSES: usize = 48;

static BYTES: [AtomicI64; CLASSES] = [const { AtomicI64::new(0) }; CLASSES];
static COUNT: [AtomicI64; CLASSES] = [const { AtomicI64::new(0) }; CLASSES];

fn class(size: usize) -> usize {
    (usize::BITS - size.max(1).leading_zeros()) as usize % CLASSES
}

/// Выборка мест выделения: `CHUNKWAKE_ALLOC_TRACE=1` запоминает стек каждого
/// выделения, пересёкшего очередные [`STEP`] байт, пока блок жив. Вес места —
/// его доля живой кучи, без перекоса в мелкие или крупные блоки.
static TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SEEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const STEP: usize = 128 * 1024;
/// Стек места: сырой до первого отчёта — разбор имён дороже самого стека в
/// сотни раз и на полёте останавливал генерацию.
enum Site {
    Raw(std::backtrace::Backtrace),
    Named(String),
}
type Traces = std::collections::HashMap<usize, (Site, usize)>;
static LIVE: std::sync::Mutex<Option<Traces>> = std::sync::Mutex::new(None);
/// Грубый фильтр адресов: освобождение невыбранного блока не берёт замок.
static MAYBE: [std::sync::atomic::AtomicBool; 1 << 16] =
    [const { std::sync::atomic::AtomicBool::new(false) }; 1 << 16];

thread_local! {
    static INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Включить выборку из окружения.
pub fn init_trace() {
    if std::env::var_os("CHUNKWAKE_ALLOC_TRACE").is_some() {
        *LIVE.lock().unwrap() = Some(Traces::new());
        TRACE.store(true, Ordering::Relaxed);
    }
}

fn traced(ptr: *mut u8, size: usize, alloc: bool) {
    if !TRACE.load(Ordering::Relaxed) {
        return;
    }
    let maybe = &MAYBE[(ptr as usize >> 4).wrapping_mul(0x9E37_79B1) >> 16 & 0xffff];
    if alloc {
        let before = SEEN.fetch_add(size, Ordering::Relaxed);
        if before / STEP == (before + size) / STEP {
            return;
        }
    } else if !maybe.load(Ordering::Relaxed) {
        return;
    }
    if INSIDE.with(|i| i.replace(true)) {
        return;
    }
    if alloc {
        let site = Site::Raw(std::backtrace::Backtrace::force_capture());
        if let Ok(mut live) = LIVE.lock()
            && let Some(map) = live.as_mut()
        {
            maybe.store(true, Ordering::Relaxed);
            map.insert(ptr as usize, (site, size.max(STEP)));
        }
    } else if let Ok(mut live) = LIVE.lock()
        && let Some(map) = live.as_mut()
    {
        map.remove(&(ptr as usize));
    }
    INSIDE.with(|i| i.set(false));
}

/// Самые тяжёлые живые места выделения, в мегабайтах.
pub fn trace_report() -> String {
    // Отчёт сам выделяет память под замком выборки.
    INSIDE.with(|i| i.set(true));
    let report = heaviest();
    INSIDE.with(|i| i.set(false));
    report
}

/// Кадры нашего кода без обёрток `alloc`/`core`: короче и группируется лучше.
fn frames(bt: &std::backtrace::Backtrace) -> String {
    let text = bt.to_string();
    let ours: Vec<&str> = text
        .lines()
        .map(|l| l.trim().split_once(": ").map_or(l, |(_, name)| name))
        .filter(|name| name.starts_with("chunkwake") && !name.contains("alloc_count"))
        .filter(|name| !name.contains("__rust"))
        .take(5)
        .collect();
    ours.join(" <- ")
}

fn heaviest() -> String {
    let Ok(mut live) = LIVE.lock() else {
        return String::new();
    };
    let Some(map) = live.as_mut() else {
        return String::new();
    };
    let mut by: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (site, _) in map.values_mut() {
        if let Site::Raw(bt) = site {
            *site = Site::Named(frames(bt));
        }
    }
    for (site, weight) in map.values() {
        if let Site::Named(name) = site {
            *by.entry(name.as_str()).or_default() += weight;
        }
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.iter()
        .take(60)
        .map(|(site, n)| format!("\n  {:.1} MB {site}", *n as f64 / 1e6))
        .collect()
}

fn note(size: usize, sign: i64) {
    let c = class(size);
    BYTES[c].fetch_add(sign * size as i64, Ordering::Relaxed);
    COUNT[c].fetch_add(sign, Ordering::Relaxed);
}

// SAFETY: делегирует всё mimalloc, сам память не трогает.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { mimalloc::MiMalloc.alloc(layout) };
        if !p.is_null() {
            note(layout.size(), 1);
            traced(p, layout.size(), true);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { mimalloc::MiMalloc.alloc_zeroed(layout) };
        if !p.is_null() {
            note(layout.size(), 1);
            traced(p, layout.size(), true);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(layout.size(), -1);
        traced(ptr, layout.size(), false);
        unsafe { mimalloc::MiMalloc.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { mimalloc::MiMalloc.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            note(layout.size(), -1);
            traced(ptr, layout.size(), false);
            note(new_size, 1);
            traced(p, new_size, true);
        }
        p
    }
}

/// Отчёт по живой куче в журнал, если включён `CHUNKWAKE_MEMSTATS`.
pub fn log_phase(name: &str) {
    if std::env::var_os("CHUNKWAKE_MEMSTATS").is_some() {
        tracing::info!("memstats phase {name}: {}", report());
    }
}

/// Живые байты и объекты по классам размера: `≤2^k Б: N МБ в M объектах`.
pub fn report() -> String {
    let mut total = 0i64;
    let mut parts = Vec::new();
    for c in 0..CLASSES {
        let (b, n) = (
            BYTES[c].load(Ordering::Relaxed),
            COUNT[c].load(Ordering::Relaxed),
        );
        total += b;
        if b >= 1 << 20 {
            parts.push(format!("<{}: {} KB/{}", 1u64 << c, b >> 10, n));
        }
    }
    format!("live {} MB; {}", total >> 20, parts.join(", "))
}

/// Где пустуют страницы mimalloc: по размеру блока — сколько страниц, занято и
/// размещено КиБ. Только для замеров: обход идёт рядом с живыми выделениями.
pub fn pages_report() -> String {
    use libmimalloc_sys::{mi_heap_area_t, mi_heap_t, mi_heap_visit_blocks};
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    type Sizes = BTreeMap<usize, (usize, usize, usize)>;
    unsafe extern "C" {
        fn mi_heap_main() -> *mut mi_heap_t;
    }
    unsafe extern "C" fn visit(
        _: *const mi_heap_t,
        area: *const mi_heap_area_t,
        block: *mut c_void,
        _: usize,
        out: *mut c_void,
    ) -> bool {
        if block.is_null() {
            // SAFETY: `area` живёт на время вызова, `out` — карта из `pages_report`.
            let (area, out) = unsafe { (&*area, &mut *out.cast::<Sizes>()) };
            let row = out.entry(area.block_size.next_power_of_two()).or_default();
            row.0 += 1;
            row.1 += area.used * area.block_size;
            row.2 += area.committed;
        }
        true
    }
    let mut sizes = Sizes::new();
    // SAFETY: обходчик пишет только в `sizes`, она переживает вызов.
    unsafe { mi_heap_visit_blocks(mi_heap_main(), false, Some(visit), (&raw mut sizes).cast()) };
    let mut out = String::new();
    for (size, (pages, used, committed)) in sizes {
        out += &format!(
            " ≤{size}: {pages} стр {}/{} КиБ;",
            used >> 10,
            committed >> 10
        );
    }
    out
}
