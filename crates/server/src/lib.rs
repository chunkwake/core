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
}
