//! Библиотека сервера: сборка мира и план игры, доступная бенчмаркам.
//!
//! Бинарник `chunkwake` использует те же модули; здесь они открыты, чтобы
//! `cargo bench` мог построить настоящий `PlayPlan` и мерить тик, а не
//! подделку. Всё, что не нужно снаружи, остаётся приватным.

// Имя крейта нужно и внутри библиотеки: модуль `world_setup` общий с бинарником
// и обращается к `chunkwake_server::alloc_count` из обоих крейтов.
extern crate self as chunkwake_server;

pub mod config;
pub mod datapack;
pub mod players;
pub mod storage;
pub mod world_setup;

pub use config::Properties;
pub use world_setup::build_play_plan;

/// Аллокатор процесса.
///
/// Горячий путь тика — тысячи коротких `Vec` и `HashMap` за тик (пакеты,
/// списки движений, буферы форм мобов). Системный аллокатор Windows держит
/// очередь на каждый поток, но освобождение чужого блока идёт через общий
/// замок; mimalloc раздаёт арены по потокам и освобождает чужие блоки без
/// общей блокировки, а кэш мелких размеров совпадает с профилем движка
/// (десятки — сотни байт).
///
/// Объявлен в библиотеке, а не в `main.rs`, чтобы бенчмарки мерили тот же
/// аллокатор, что и сервер.
#[cfg(not(feature = "alloc-count"))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// С признаком `alloc-count` — mimalloc со счётом живой кучи.
#[cfg(feature = "alloc-count")]
pub mod alloc_count;
#[cfg(feature = "alloc-count")]
#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

/// Версия Minecraft, под которую собран сервер (`version.json` ванильного jar).
pub use chunkwake_protocol::MC_VERSION;

/// Номера опций mimalloc v2/v3 (`mi_option_e`): освобождённые сегменты
/// возвращаются ОС сразу, а не копятся в арене потока до следующей сборки.
///
/// Страницы размещаются по мере заполнения: у каждого потока на каждый класс
/// размера своя страница до 512 КиБ, и целиком размещённые они занимали
/// втрое больше самих данных.
pub fn tune_allocator() {
    const MI_OPTION_PURGE_DECOMMITS: i32 = 5;
    const MI_OPTION_PURGE_DELAY: i32 = 15;
    const MI_OPTION_PAGE_COMMIT_ON_DEMAND: i32 = 40;
    // SAFETY: функции настроек mimalloc безопасны до/после инициализации
    // и принимают только числа; потокобезопасность обеспечивает библиотека.
    unsafe {
        libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DECOMMITS, 1);
        libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, 0);
        libmimalloc_sys::mi_option_set(MI_OPTION_PAGE_COMMIT_ON_DEMAND, 1);
    }
    let _ = chunkwake_net::play::THREAD_TRIM.set(trim_thread);
    limit_malloc_arenas();
}

/// Rust живёт в mimalloc, но JVM и её библиотеки берут память у glibc, а та
/// заводит до восьми арен на ядро: на 32 потоках в них оседал гигабайт.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn limit_malloc_arenas() {
    const M_ARENA_MAX: i32 = -8;
    unsafe extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
    }
    // Свой выбор администратора важнее.
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: принимает числа; других потоков ещё нет.
        unsafe { mallopt(M_ARENA_MAX, 4) };
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn limit_malloc_arenas() {}

/// Номер последней просьбы отдать память.
static TRIM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    /// Просьба, которую этот поток уже выполнил.
    static TRIMMED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Собирает страницы кучи текущего потока, если его об этом просили.
///
/// Страницу, опустевшую от чужих `free`, mimalloc возвращает только из
/// потока-владельца. Простаивающий поток сам этого не сделает, и после ухода
/// игроков сервер держал память всех чанков, которые этот поток раздавал.
pub fn trim_thread() {
    trim_due();
}

/// То же с ответом, была ли работа.
fn trim_due() -> bool {
    let asked = TRIM.load(std::sync::atomic::Ordering::Acquire);
    if TRIMMED.replace(asked) == asked {
        return false;
    }
    // SAFETY: собирается только куча своего потока, указателей нет.
    unsafe { libmimalloc_sys::mi_collect(true) };
    true
}

/// Просит все потоки отдать память; `idle` — игроков нет, и спящих рабочих
/// рантайма можно разбудить ради этого сразу. С игроками каждый соберётся
/// сам, когда уснёт.
pub async fn trim_threads(idle: bool) {
    TRIM.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    chunkwake_net::par::on_each(trim_thread);
    if !idle {
        return;
    }
    let workers = tokio::runtime::Handle::current().metrics().num_workers();
    let tasks: Vec<_> = (0..workers * 2)
        .map(|_| {
            tokio::spawn(async {
                // Поток, который уже собрался, придерживает задачу, чтобы
                // следующую взял ещё спящий.
                if !trim_due() {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            })
        })
        .collect();
    for task in tasks {
        let _ = task.await;
    }
}
