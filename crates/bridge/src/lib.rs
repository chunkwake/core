//! chunkwake-bridge — Paper-плагины в JVM внутри процесса через Panama FFM.
//!
//! JVM поднимается invocation API (`JNI_CreateJavaVM`) — это единственный
//! способ создать её в нативном процессе; JNI используется только чтобы один
//! раз вызвать `Bridge.boot(tableAddress)`. Дальше обе стороны общаются через
//! таблицу слотов u64 ([`Slot`]): Java кладёт туда адреса upcall-стабов FFM,
//! Rust — адреса своих `extern "C"` функций, плюс флаги в общей памяти.
//!
//! Все вызовы в Java идут из одного потока плагинов — это «main thread» Paper.

mod api_bundle;
mod jvm;
mod via;

/// Ограничение кучи встроенной JVM для профиля памяти сервера.
pub fn set_jvm_max_heap(option: Option<&'static str>) {
    jvm::set_max_heap(option);
}

pub use api_bundle::present as api_embedded;

use chunkwake_net::live::Event;
use chunkwake_net::play::{PlayPlan, PluginHooks};
use crossbeam_channel as mpsc;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use tokio::sync::oneshot;
use uuid::Uuid;

thread_local! {
    /// Нижняя граница зафиксированных страниц стека этого потока.
    static STACK_FLOOR: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// Сколько зафиксированного стека нужно оставить под upcall в JVM.
const STACK_HEADROOM: usize = 64 * 1024;

/// Готовит запас зафиксированных страниц стека под FFM upcall.
///
/// JIT-код HotSpot при входе в метод щупает `rsp - 32 КиБ`. У потока Rust
/// (например, tokio-worker с большой async-рамкой) эти страницы ещё не
/// зафиксированы Windows, и запись падает с access violation. Щупаем страницы
/// сверху вниз, чтобы не перепрыгнуть guard page, и не повторяем, пока запас
/// под текущей глубиной стека не меньше [`STACK_HEADROOM`].
pub(crate) fn ensure_stack_headroom() {
    let here = 0u8;
    let here = std::hint::black_box(&here as *const u8 as usize);
    STACK_FLOOR.with(|floor| {
        let current = floor.get();
        if current != 0 && here.saturating_sub(current) >= STACK_HEADROOM {
            return;
        }
        let base = probe_stack_pages();
        floor.set(if current == 0 {
            base
        } else {
            base.min(current)
        });
    });
}

/// Опускает указатель стека на 128 КиБ и трогает каждую страницу сверху вниз.
#[inline(never)]
fn probe_stack_pages() -> usize {
    let mut buf = [0u8; 128 * 1024];
    let base = buf.as_mut_ptr() as usize;
    let mut i = buf.len() - 1;
    loop {
        buf[i] = (i >> 12) as u8;
        if i < 4096 {
            break;
        }
        i -= 4096;
    }
    std::hint::black_box(&mut buf);
    base
}

/// Раскладка таблицы; совпадает с `dev.chunkwake.bridge.Bridge`.
#[derive(Clone, Copy)]
#[repr(usize)]
enum Slot {
    UpEnable = 0,
    UpTick = 1,
    UpJoin = 2,
    UpQuit = 3,
    UpBlockBreak = 4,
    UpCommand = 5,
    DownSendMessage = 6,
    DownBroadcast = 7,
    DownLog = 8,
    FlagHasTasks = 9,
    FlagListeners = 10,
    ArgPluginsDir = 11,
    ArgPluginsDirLen = 12,
    DownSetCommands = 13,
    DownOpLevel = 14,
    DownSetOp = 15,
    UpEvent = 16,
    DownPlayerState = 17,
    DownPlayerControl = 18,
    ArgItems = 19,
    ArgItemsLen = 20,
    DownWorld = 21,
    UpDisable = 22,
    DownPlayerVersion = 23,
    ArgWorldDir = 24,
    ArgWorldDirLen = 25,
    UpViaOpen = 26,
    UpVia = 27,
    UpViaPoll = 28,
    UpViaClose = 29,
    DownViaEmit = 30,
    UpPacket = 31,
    FlagPackets = 32,
    DownSendPacket = 33,
    ArgDataDir = 34,
    ArgDataDirLen = 35,
    FlagTickEvents = 36,
    FlagListeners2 = 37,
    UpJfrStart = 38,
    UpJfrStop = 39,
    /// Слова маски слушателей 2…: по 64 события, до [`LISTENER_WORDS`].
    FlagListeners3 = 40,
}
/// Слов в маске слушателей: слоты 10, 37 и дальше подряд с 40.
const LISTENER_WORDS: usize = 8;
/// Числовые вызовы блоков: чтение и запись id состояния без строк.
const DOWN_BLOCK: usize = Slot::FlagListeners3 as usize + LISTENER_WORDS - 2;
const DOWN_SET_BLOCK: usize = DOWN_BLOCK + 1;
/// `Bridge.bootstrap`: плагины до загрузки реестров.
const UP_BOOTSTRAP: usize = DOWN_SET_BLOCK + 1;
const SLOTS: usize = UP_BOOTSTRAP + 1;

/// Буфер ответа на событие (смерть с полным инвентарём укладывается с запасом).
const EVENT_REPLY_CAP: usize = 64 << 10;

const LISTEN_BLOCK_BREAK: u64 = 4;

type Table = [AtomicU64; SLOTS];

/// Clientbound-пакет: uuid, id, сырые байты -> изменённые байты / отмена.
type PacketFn = extern "C" fn(u64, u64, *const u8, usize, *const u8, usize, *mut u8, usize) -> i32;

/// Сервер для downcall-ов из Java (одна JVM на процесс).
static HOST: OnceLock<Weak<PlayPlan>> = OnceLock::new();

/// Таблица upcall-ов живой JVM: нужна для синхронного вызова
/// `ChunkGenerator` из потоков генерации чанков (`plugin_chunk`).
static ACTIVE_TABLE: OnceLock<&'static Table> = OnceLock::new();

enum Call {
    Disable(std::sync::mpsc::Sender<bool>),
    Tick(f64),
    Join(Uuid, String),
    Quit(Uuid, oneshot::Sender<()>),
    BlockBreak(Uuid, [i32; 3], String, oneshot::Sender<i32>),
    Command(Uuid, String, oneshot::Sender<bool>),
    Event(Event, Uuid, String, oneshot::Sender<String>),
}

/// Мост к JVM: хуки для `PlayPlan`.
pub struct Bridge {
    tx: mpsc::Sender<Call>,
    table: &'static Table,
    /// Тик уже в очереди: медленный плагин не копит тики.
    tick_queued: Arc<AtomicBool>,
    busy: Arc<Busy>,
}

/// Где искать API: встроенный архив (распаковывается в `api_dir`),
/// `CHUNKWAKE_PLUGIN_API`, `api_dir`, `java/dist` (dev).
///
/// `api_dir` — обычно `<server>/api`; при read-only установке вызывающий
/// передаёт каталог из `CHUNKWAKE_HOME`.
pub fn find_api_dir(api_dir: &Path) -> Option<PathBuf> {
    if api_bundle::present() {
        match api_bundle::ensure(api_dir) {
            Ok(Some(dir)) => return Some(dir),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!("embedded plugin api: {error}; looking for api next to the server");
            }
        }
    }
    let candidates = [
        std::env::var_os("CHUNKWAKE_PLUGIN_API").map(PathBuf::from),
        Some(api_dir.to_path_buf()),
        Some(PathBuf::from("java/dist")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|d| d.join("chunkwake-api.jar").is_file())
}

impl Bridge {
    /// ViaVersion из `plugins/` как переводчик протокола; `None` — Via нет.
    pub fn translator(&self) -> Option<Arc<dyn chunkwake_net::translate::Translator>> {
        via::ViaTranslator::new(self.table)
            .map(|t| Arc::new(t) as Arc<dyn chunkwake_net::translate::Translator>)
    }

    /// Netty-канал плагинов, которые встраиваются в конвейер (PacketEvents).
    pub fn tap(&self) -> Option<Arc<dyn chunkwake_net::translate::Translator>> {
        via::NettyTap::new(self.table)
            .map(|t| Arc::new(t) as Arc<dyn chunkwake_net::translate::Translator>)
    }

    /// Завершает плагины на их JVM-потоке и дожидается `onDisable`.
    pub fn shutdown(&self) -> Result<std::sync::mpsc::Receiver<bool>, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tx.send(Call::Disable(tx)).map_err(|e| e.to_string())?;
        Ok(rx)
    }
}

/// JVM поднята, плагины ещё не включены: поток плагинов ждёт мир.
pub struct Booted {
    tx: mpsc::Sender<Call>,
    table: &'static Table,
    tick_queued: Arc<AtomicBool>,
    busy: Arc<Busy>,
    enable: std::sync::mpsc::Sender<()>,
    enabled: std::sync::mpsc::Receiver<Result<i32, String>>,
    /// Записи реестров и теги, заведённые плагинами в `bootstrap` (JSON).
    pub registry_entries: Option<String>,
}

impl Booted {
    /// Поднять JVM. С `bootstrap` сразу выполнить `bootstrap` плагинов и
    /// `RegistryEvents` — это нужно до загрузки реестров ядром; `data_dir`
    /// тогда задаёт каталог, записи которого они правят.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        java: &Path,
        api_dir: &Path,
        plugins_dir: &Path,
        world_dir: &Path,
        data_dir: &Path,
        game_jar: Option<&Path>,
        bootstrap: bool,
    ) -> Result<Self, String> {
        let jvm_lib = jvm::find_library(java)?;
        // `net.minecraft.*` из вложенного jar игры: без них падают плагины,
        // которые зовут NMS напрямую (JourneyMap).
        if let Some(jar) = game_jar {
            match api_bundle::game_classes(api_dir, jar) {
                Ok(Some(path)) => tracing::debug!(
                    "plugins: game classes from {} -> {}",
                    jar.display(),
                    path.display()
                ),
                Ok(None) => {}
                Err(error) => tracing::warn!("plugins: game classes: {error}"),
            }
        }
        let class_path = jvm::class_path(api_dir, game_jar)?;
        let table: &'static Table = Box::leak(Box::new(std::array::from_fn(|_| AtomicU64::new(0))));
        let _ = ACTIVE_TABLE.set(table);
        set(
            table,
            Slot::DownSendMessage,
            send_message as *const () as u64,
        );
        set(table, Slot::DownBroadcast, broadcast as *const () as u64);
        set(table, Slot::DownLog, log as *const () as u64);
        set(
            table,
            Slot::DownSetCommands,
            set_commands as *const () as u64,
        );
        set(table, Slot::DownOpLevel, op_level as *const () as u64);
        set(table, Slot::DownSetOp, set_op as *const () as u64);
        set(
            table,
            Slot::DownPlayerState,
            player_state as *const () as u64,
        );
        set(
            table,
            Slot::DownPlayerControl,
            player_control as *const () as u64,
        );
        set(
            table,
            Slot::DownPlayerVersion,
            player_version as *const () as u64,
        );
        set(table, Slot::DownWorld, world as *const () as u64);
        set(table, Slot::DownSendPacket, send_packet as *const () as u64);
        set(table, Slot::DownViaEmit, via::emit as *const () as u64);
        table[DOWN_BLOCK].store(block_state as *const () as u64, Ordering::Release);
        table[DOWN_SET_BLOCK].store(set_block_state as *const () as u64, Ordering::Release);
        let dir: &'static str =
            Box::leak(plugins_dir.to_string_lossy().into_owned().into_boxed_str());
        set(table, Slot::ArgPluginsDir, dir.as_ptr() as u64);
        set(table, Slot::ArgPluginsDirLen, dir.len() as u64);
        // Каталог мира нужен плагинам (BlueMap читает `region/` и `level.dat`
        // прямо с диска), путь — абсолютный: JVM не меняет рабочий каталог.
        let world: &'static str =
            Box::leak(world_dir.to_string_lossy().into_owned().into_boxed_str());
        set(table, Slot::ArgWorldDir, world.as_ptr() as u64);
        set(table, Slot::ArgWorldDirLen, world.len() as u64);
        // Каталог сгенерированных данных (reports/blocks.json, data/tags):
        // Java строит из него NMS-реестр блоков для плагинов.
        let data: &'static str =
            Box::leak(data_dir.to_string_lossy().into_owned().into_boxed_str());
        set(table, Slot::ArgDataDir, data.as_ptr() as u64);
        set(table, Slot::ArgDataDirLen, data.len() as u64);
        let (tx, rx) = mpsc::unbounded::<Call>();
        let (booted_tx, booted_rx) = std::sync::mpsc::channel::<Result<Option<String>, String>>();
        let (enable_tx, enable_rx) = std::sync::mpsc::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<i32, String>>();
        let tick_queued = Arc::new(AtomicBool::new(false));
        let queued = tick_queued.clone();
        let busy = Arc::new(Busy::default());
        let working = busy.clone();
        let entries_file = format!("{world}/.chunkwake-registry-entries.json");
        std::thread::Builder::new()
            .name("plugins".into())
            .stack_size(16 << 20)
            .spawn(move || {
                let booted = jvm::boot(&jvm_lib, &class_path, table as *const Table as i64)
                    .and_then(|()| {
                        if get(table, Slot::UpDisable) == 0 {
                            return Err("plugin API is outdated: rebuild java/dist so plugin shutdown is supported".into());
                        }
                        if !bootstrap {
                            return Ok(None);
                        }
                        let stub = table[UP_BOOTSTRAP].load(Ordering::Acquire) as usize;
                        if stub == 0 {
                            return Err("plugin API is outdated: rebuild java/dist".into());
                        }
                        // SAFETY: `Bridge.boot` кладёт сюда стаб `int bootstrap()`.
                        let call: extern "C" fn() -> i32 = unsafe { std::mem::transmute(stub) };
                        // Ошибку Java уже записала в лог; записей тогда нет.
                        if call() != 1 {
                            return Ok(None);
                        }
                        let text = std::fs::read_to_string(&entries_file)
                            .map_err(|e| format!("{entries_file}: {e}"))?;
                        let _ = std::fs::remove_file(&entries_file);
                        Ok(Some(text))
                    });
                let ok = booted.is_ok();
                let _ = booted_tx.send(booted);
                if !ok || enable_rx.recv().is_err() {
                    return;
                }
                PLUGIN_THREAD.set(true);
                let n = unsafe { up::<extern "C" fn() -> i32>(table, Slot::UpEnable)() };
                let _ = ready_tx.send(if n < 0 {
                    Err("plugin startup failed".into())
                } else {
                    Ok(n)
                });
                if n >= 0 {
                    run(table, rx, &queued, &working);
                }
            })
            .map_err(|e| e.to_string())?;
        let registry_entries = booted_rx
            .recv()
            .map_err(|_| "plugin thread died".to_owned())??;
        Ok(Self {
            tx,
            table,
            tick_queued,
            busy,
            enable: enable_tx,
            enabled: ready_rx,
            registry_entries,
        })
    }

    /// Мир готов: загрузить и включить плагины.
    pub fn enable(self, plan: &Arc<PlayPlan>) -> Result<(Arc<Bridge>, i32), String> {
        let _ = HOST.set(Arc::downgrade(plan));
        let items: &'static str = Box::leak(plan.item_list().into_boxed_str());
        set(self.table, Slot::ArgItems, items.as_ptr() as u64);
        set(self.table, Slot::ArgItemsLen, items.len() as u64);
        let bridge = Arc::new(Bridge {
            tx: self.tx,
            table: self.table,
            tick_queued: self.tick_queued,
            busy: self.busy,
        });
        // До `onEnable`: как в Paper, события и настройка сущностей
        // (`World.spawn(…, Consumer)`) работают уже во время включения.
        plan.set_hooks(bridge.clone());
        self.enable
            .send(())
            .map_err(|_| "plugin thread died".to_owned())?;
        let n = self
            .enabled
            .recv()
            .map_err(|_| "plugin thread died".to_owned())??;
        Ok((bridge, n))
    }
}

fn set(table: &Table, slot: Slot, v: u64) {
    table[slot as usize].store(v, Ordering::Release);
}

fn get(table: &Table, slot: Slot) -> u64 {
    table[slot as usize].load(Ordering::Acquire)
}

/// Адрес upcall-стаба из таблицы как функция.
///
/// # Safety
/// `F` должен совпадать с `FunctionDescriptor` в `Bridge.boot`.
unsafe fn up<F: Copy>(table: &Table, slot: Slot) -> F {
    let addr = get(table, slot) as usize;
    assert!(addr != 0, "upcall {} not installed", slot as usize);
    unsafe { std::mem::transmute_copy::<usize, F>(&addr) }
}

/// Upcall `Bridge.event`: вид, uuid, аргумент, буфер ответа → длина ответа или -1.
type EventFn = extern "C" fn(i32, i64, i64, *const u8, i32, *mut u8, i32) -> i32;

/// Вызов `Bridge.event` в текущем потоке: ответ или пусто.
fn call_event(event: EventFn, kind: Event, u: Uuid, arg: &str, buf: &mut [u8]) -> String {
    let (hi, lo) = u.as_u64_pair();
    call_event_raw(event, kind as i32, hi, lo, arg, buf)
}

fn call_event_raw(
    event: EventFn,
    kind: i32,
    hi: u64,
    lo: u64,
    arg: &str,
    buf: &mut [u8],
) -> String {
    ensure_stack_headroom();
    let n = event(
        kind,
        hi as i64,
        lo as i64,
        arg.as_ptr(),
        arg.len() as i32,
        buf.as_mut_ptr(),
        buf.len() as i32,
    );
    usize::try_from(n)
        .ok()
        .and_then(|n| buf.get(..n))
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

/// Номер события `ChunkGenerator` в Java (`Bridge.EVENT_CHUNK_GENERATOR`).
const EVENT_CHUNK_GENERATOR: i32 = 71;

/// Биты первого байта ответа Java-`ChunkGenerator`.
pub const CHUNK_FLAG_BIOMES: u8 = 1;
pub const CHUNK_FLAG_DECORATIONS: u8 = 1 << 1;
pub const CHUNK_FLAG_MOBS: u8 = 1 << 2;
pub const CHUNK_FLAG_STRUCTURES: u8 = 1 << 3;
/// После биомов идут блок-сущности популяторов: строки `<номер блока> <NBT>`.
pub const CHUNK_FLAG_TILES: u8 = 1 << 4;
pub const CHUNK_FLAG_KNOWN: u8 = CHUNK_FLAG_BIOMES
    | CHUNK_FLAG_DECORATIONS
    | CHUNK_FLAG_MOBS
    | CHUNK_FLAG_STRUCTURES
    | CHUNK_FLAG_TILES;
/// Наибольший размер блок-сущностей в ответе (`ChunkGeneratorHost.TILES_LIMIT`).
const PLUGIN_TILES_LIMIT: usize = 256 * 1024;

/// Вызвать Java-`ChunkGenerator` мира в текущем потоке генерации чанка.
/// Ответ — сырые байты (`[флаги][состояния u16 BE][биомы u16 BE][блок-сущности]`).
/// `None` — JVM/плагин недоступны или генератор не ответил.
pub fn plugin_chunk(key: &str, cx: i32, cz: i32, height: usize) -> Option<Vec<u8>> {
    let table = *ACTIVE_TABLE.get()?;
    let event = unsafe { up::<EventFn>(table, Slot::UpEvent) };
    let arg = format!("{key} {cx} {cz}");
    let raw = 1 + height * 256 * 2 + (height / 16) * 64 * 2 + PLUGIN_TILES_LIMIT;
    let cap = raw.div_ceil(3) * 4 + 16;
    let mut out = vec![0u8; cap];
    let reply = call_event_raw(event, EVENT_CHUNK_GENERATOR, 0, 0, &arg, &mut out);
    if reply.is_empty() {
        return None;
    }
    decode_base64(reply.trim())
}

/// Флаги `shouldGenerateDecorations/Mobs/Structures` Java-генератора для
/// чанка без его генерации. Биты — как в [`CHUNK_FLAG_DECORATIONS`] и др.
pub fn plugin_chunk_flags(key: &str, cx: i32, cz: i32) -> Option<u8> {
    let table = *ACTIVE_TABLE.get()?;
    let event = unsafe { up::<EventFn>(table, Slot::UpEvent) };
    let arg = format!("flags {key} {cx} {cz}");
    let mut out = [0u8; 32];
    let reply = call_event_raw(event, EVENT_CHUNK_GENERATOR, 0, 0, &arg, &mut out);
    let text = reply.trim();
    let b = text.as_bytes();
    if b.len() != 3 {
        return None;
    }
    let mut bits = 0;
    for (i, flag) in [
        CHUNK_FLAG_DECORATIONS,
        CHUNK_FLAG_MOBS,
        CHUNK_FLAG_STRUCTURES,
    ]
    .into_iter()
    .enumerate()
    {
        match b[i] {
            b'1' => bits |= flag,
            b'0' => {}
            _ => return None,
        }
    }
    Some(bits)
}

/// Standard Base64 (с `=`): Java отдаёт им сжатый ответ генератора.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let value = |b: u8| -> Option<u32> {
        Some(match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a') + 26,
            b'0'..=b'9' => u32::from(b - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in text.bytes() {
        if b == b'=' {
            break;
        }
        if b == b'\r' || b == b'\n' {
            continue;
        }
        buf = (buf << 6) | value(b)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits) - 1;
        }
    }
    Some(out)
}

/// Занят ли поток плагинов: нечётный счётчик — задача идёт.
#[derive(Default)]
struct Busy {
    count: std::sync::Mutex<u64>,
    done: std::sync::Condvar,
}

/// Идущая задача; конец — при выходе из области, в том числе по панике.
struct Job<'a>(&'a Busy);

impl Drop for Job<'_> {
    fn drop(&mut self) {
        *self.0.count.lock().unwrap() += 1;
        self.0.done.notify_all();
    }
}

impl Busy {
    fn job(&self) -> Job<'_> {
        *self.count.lock().unwrap() += 1;
        Job(self)
    }

    /// Дождаться конца идущей сейчас задачи (не следующих), не дольше `max`.
    fn settle(&self, max: std::time::Duration) {
        let count = self.count.lock().unwrap();
        let seen = *count;
        if seen % 2 == 1 {
            let _ = self.done.wait_timeout_while(count, max, |now| *now == seen);
        }
    }

    /// Номер идущей задачи, 0 — поток свободен.
    fn current(&self) -> u64 {
        let count = *self.count.lock().unwrap();
        if count % 2 == 1 { count } else { 0 }
    }
}

thread_local! {
    /// Этот поток исполняет плагины ([`run`]).
    static PLUGIN_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Цикл потока плагинов: события по порядку, как в main thread Paper.
fn run(table: &'static Table, rx: mpsc::Receiver<Call>, tick_queued: &AtomicBool, busy: &Busy) {
    type JoinFn = extern "C" fn(i64, i64, *const u8, i32);
    type QuitFn = extern "C" fn(i64, i64);
    type BreakFn = extern "C" fn(i64, i64, i32, i32, i32, *const u8, i32) -> i32;
    type CommandFn = extern "C" fn(i64, i64, *const u8, i32) -> i32;
    let (tick, join, quit, block_break, command, event) = unsafe {
        (
            up::<extern "C" fn(f64)>(table, Slot::UpTick),
            up::<JoinFn>(table, Slot::UpJoin),
            up::<QuitFn>(table, Slot::UpQuit),
            up::<BreakFn>(table, Slot::UpBlockBreak),
            up::<CommandFn>(table, Slot::UpCommand),
            up::<EventFn>(table, Slot::UpEvent),
        )
    };
    let mut reply_buf = vec![0u8; EVENT_REPLY_CAP];
    let id = |u: Uuid| {
        let (hi, lo) = u.as_u64_pair();
        (hi as i64, lo as i64)
    };
    for call in rx {
        ensure_stack_headroom();
        let _job = busy.job();
        match call {
            Call::Disable(reply) => {
                let ok = unsafe { up::<extern "C" fn() -> i32>(table, Slot::UpDisable)() } != 0;
                let _ = reply.send(ok);
                break;
            }
            Call::Tick(duration_ms) => {
                tick_queued.store(false, Ordering::Release);
                tick(duration_ms);
            }
            Call::Join(u, name) => {
                let (hi, lo) = id(u);
                join(hi, lo, name.as_ptr(), name.len() as i32);
            }
            Call::Quit(u, done) => {
                let (hi, lo) = id(u);
                quit(hi, lo);
                let _ = done.send(());
            }
            Call::BlockBreak(u, [x, y, z], exp, reply) => {
                let (hi, lo) = id(u);
                let _ = reply.send(block_break(hi, lo, x, y, z, exp.as_ptr(), exp.len() as i32));
            }
            Call::Command(u, line, reply) => {
                let (hi, lo) = id(u);
                let known = command(hi, lo, line.as_ptr(), line.len() as i32);
                let _ = reply.send(known != 0);
            }
            Call::Event(kind, u, arg, reply) => {
                let _ = reply.send(call_event(event, kind, u, &arg, &mut reply_buf));
            }
        }
    }
}

/// Аргумент события с измерением, в котором работает вызывающий поток:
/// `\u{1}<ключ>\u{1}<аргумент>`. Оверворлд идёт без метки, лишней копии нет.
/// Без неё события блоков и мобов Незера и Края приходили с миром `world`.
fn in_dimension(arg: String) -> String {
    match host().map(|plan| plan.active_dimension()) {
        None | Some(chunkwake_net::play::Dimension::Overworld) => arg,
        Some(dim) => format!("\u{1}{}\u{1}{arg}", dim.key()),
    }
}

impl PluginHooks for Bridge {
    fn join(&self, uuid: Uuid, name: &str) {
        let _ = self.tx.send(Call::Join(uuid, name.to_owned()));
    }

    fn quit(&self, uuid: Uuid) -> Option<oneshot::Receiver<()>> {
        let (done, rx) = oneshot::channel();
        self.tx.send(Call::Quit(uuid, done)).ok()?;
        Some(rx)
    }

    fn block_break(&self, uuid: Uuid, pos: [i32; 3], exp: i32) -> Option<oneshot::Receiver<i32>> {
        if get(self.table, Slot::FlagListeners) & LISTEN_BLOCK_BREAK == 0 {
            return None;
        }
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Call::BlockBreak(uuid, pos, exp.to_string(), reply))
            .ok()?;
        Some(rx)
    }

    fn command(&self, uuid: Uuid, line: &str) -> oneshot::Receiver<bool> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Call::Command(uuid, line.to_owned(), reply));
        rx
    }

    fn listens(&self, kind: Event) -> bool {
        let (word, bit) = kind.listener_bit();
        let slot = match word {
            0 => Slot::FlagListeners as usize,
            1 => Slot::FlagListeners2 as usize,
            n => Slot::FlagListeners3 as usize + n - 2,
        };
        self.table[slot].load(Ordering::Acquire) & bit != 0
    }

    fn event(&self, kind: Event, uuid: Uuid, arg: String) -> Option<oneshot::Receiver<String>> {
        if !self.listens(kind) {
            return None;
        }
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Call::Event(kind, uuid, in_dimension(arg), reply))
            .ok()?;
        Some(rx)
    }

    fn on_plugin_thread(&self) -> bool {
        PLUGIN_THREAD.get()
    }

    fn event_here(&self, kind: Event, uuid: Uuid, arg: String) -> String {
        let event = unsafe { up::<EventFn>(self.table, Slot::UpEvent) };
        // Буфер свой: внешний ещё занят ответом события, внутри которого мы.
        let mut buf = vec![0u8; EVENT_REPLY_CAP];
        call_event(event, kind, uuid, &in_dimension(arg), &mut buf)
    }

    /// Свой поток на событие, как пул асинхронных событий Paper: upcall FFM
    /// сам подключает поток к JVM. Поток плагинов в это время не занят.
    fn event_async(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: String,
    ) -> Option<oneshot::Receiver<String>> {
        if !self.listens(kind) {
            return None;
        }
        let event = unsafe { up::<EventFn>(self.table, Slot::UpEvent) };
        let arg = in_dimension(arg);
        let (reply, rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("Paper Async Event".into())
            .spawn(move || {
                let mut buf = vec![0u8; EVENT_REPLY_CAP];
                let _ = reply.send(call_event(event, kind, uuid, &arg, &mut buf));
            })
            .ok()?;
        Some(rx)
    }

    fn packet_events(&self) -> bool {
        get(self.table, Slot::FlagPackets) != 0
    }

    /// Clientbound-мост: Java получает событие ProtocolLib синхронно в этом
    /// потоке (как netty-поток в Paper) и возвращает байты или отмену.
    fn packet(&self, uuid: Uuid, name: &str, data: &[u8]) -> Option<Vec<u8>> {
        ensure_stack_headroom();
        let call = unsafe { up::<PacketFn>(self.table, Slot::UpPacket) };
        let (hi, lo) = uuid.as_u64_pair();
        let cap = data.len() + 4096;
        let mut out = vec![0u8; cap];
        let n = call(
            hi,
            lo,
            name.as_ptr(),
            name.len(),
            data.as_ptr(),
            data.len(),
            out.as_mut_ptr(),
            cap,
        );
        match n {
            -1 => None,
            0 => Some(data.to_vec()),
            n if n > 0 && (n as usize) <= cap => {
                out.truncate(n as usize);
                Some(out)
            }
            _ => Some(data.to_vec()),
        }
    }

    fn tick(&self, duration_ms: f64) {
        // Без задач планировщика граница не пересекается вовсе.
        if (get(self.table, Slot::FlagHasTasks) != 0 || get(self.table, Slot::FlagTickEvents) != 0)
            && !self.tick_queued.swap(true, Ordering::AcqRel)
        {
            let _ = self.tx.send(Call::Tick(duration_ms));
        }
    }

    fn settle(&self, max: std::time::Duration) {
        self.busy.settle(max);
    }

    fn job(&self) -> u64 {
        self.busy.current()
    }

    fn jfr_start(&self) -> Result<(), String> {
        if get(self.table, Slot::UpJfrStart) == 0 {
            return Err("Java runtime is not available".into());
        }
        ensure_stack_headroom();
        let start = unsafe { up::<extern "C" fn() -> i32>(self.table, Slot::UpJfrStart) };
        if start() != 0 {
            Ok(())
        } else {
            Err("Java Flight Recorder is unavailable".into())
        }
    }

    fn jfr_stop(&self) -> Result<String, String> {
        if get(self.table, Slot::UpJfrStop) == 0 {
            return Err("Java runtime is not available".into());
        }
        ensure_stack_headroom();
        let stop = unsafe { up::<extern "C" fn(*mut u8, i32) -> i32>(self.table, Slot::UpJfrStop) };
        let mut buf = vec![0u8; 4096];
        let n = stop(buf.as_mut_ptr(), buf.len() as i32);
        if n < 0 {
            return Err(match n {
                -1 => "Not currently profiling".to_owned(),
                _ => "Failed to dump JFR recording".to_owned(),
            });
        }
        let n = n as usize;
        if n > buf.len() {
            return Err("Failed to dump JFR recording".to_owned());
        }
        buf.truncate(n);
        String::from_utf8(buf).map_err(|_| "Failed to dump JFR recording".to_owned())
    }
}

// --- downcalls из Java ---

/// # Safety
/// `ptr..ptr+len` — UTF-8 из Java (живёт на время вызова).
unsafe fn text<'a>(ptr: *const u8, len: i32) -> &'a str {
    if ptr.is_null() || len <= 0 {
        return "";
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    std::str::from_utf8(bytes).unwrap_or("")
}

fn host() -> Option<Arc<PlayPlan>> {
    HOST.get().and_then(Weak::upgrade)
}

extern "C" fn send_message(hi: i64, lo: i64, ptr: *const u8, len: i32) {
    if let Some(plan) = host() {
        plan.send_json(Uuid::from_u64_pair(hi as u64, lo as u64), unsafe {
            text(ptr, len)
        });
    }
}

extern "C" fn broadcast(ptr: *const u8, len: i32) {
    if let Some(plan) = host() {
        plan.broadcast_json(unsafe { text(ptr, len) });
    }
}

extern "C" fn set_commands(ptr: *const u8, len: i32) {
    let names = unsafe { text(ptr, len) };
    if let Some(plan) = host() {
        plan.set_commands(
            names
                .lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect(),
        );
    }
}

extern "C" fn op_level(hi: i64, lo: i64) -> i32 {
    host().map_or(0, |p| p.op_level(Uuid::from_u64_pair(hi as u64, lo as u64)))
}

extern "C" fn set_op(hi: i64, lo: i64, op: i32) {
    if let Some(plan) = host() {
        plan.set_op(Uuid::from_u64_pair(hi as u64, lo as u64), op != 0);
    }
}

/// Снимок игрока в `out`; возвращает длину (больше `cap` — буфер мал), -1 — не онлайн.
///
/// Текст кэшируется на стороне мира по отпечатку состояния, поэтому здесь
/// остаётся одна копия — прямо из общего буфера в память JVM.
extern "C" fn player_state(hi: i64, lo: i64, out: *mut u8, cap: i32) -> i32 {
    let uuid = Uuid::from_u64_pair(hi as u64, lo as u64);
    let Some((_, text)) = host().and_then(|p| p.player_state_shared(uuid)) else {
        return -1;
    };
    let bytes = text.as_bytes();
    if bytes.len() <= cap.max(0) as usize && !out.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
        return bytes.len() as i32;
    }
    bytes.len() as i32
}

/// Отпечаток состояния игрока; -1 — не онлайн.
///
/// Дешёвый вызов: Java сверяет его и разбирает строку снимка только когда
/// состояние действительно изменилось. Для плагина это невидимо — значения
/// в те же моменты те же, что отдавал пересбор снимка на каждый геттер.
extern "C" fn player_version(hi: i64, lo: i64) -> i64 {
    let uuid = Uuid::from_u64_pair(hi as u64, lo as u64);
    host()
        .and_then(|p| p.state_version(uuid))
        .map_or(-1, version_code)
}

/// Отпечаток без знакового бита: отрицательное число для Java — «не онлайн»,
/// и снимок с таким отпечатком пересобирался бы на каждый геттер.
fn version_code(fingerprint: u64) -> i64 {
    (fingerprint & i64::MAX as u64) as i64
}

/// Отправка сырого пакета игроку (NMS-мост: DecentHolograms/TAB).
extern "C" fn send_packet(hi: i64, lo: i64, ptr: *const u8, len: i32) -> i32 {
    let bytes: &[u8] = if ptr.is_null() || len <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len as usize) }
    };
    host().is_some_and(|p| p.send_raw_packet(Uuid::from_u64_pair(hi as u64, lo as u64), bytes))
        as i32
}

extern "C" fn player_control(hi: i64, lo: i64, ptr: *const u8, len: i32) -> i32 {
    let line = unsafe { text(ptr, len) };
    let uuid = Uuid::from_u64_pair(hi as u64, lo as u64);
    host().is_some_and(|p| p.player_control(uuid, line)) as i32
}

/// Запрос к миру (`get`/`set`, см. `PlayPlan::world_request`); ответ в `out`, длина.
///
/// Ответ больше `cap` не режется: возвращается `-длина`, а сам текст ждёт
/// в потоке до запроса [`WORLD_REST`] с буфером нужного размера. Повторять
/// исходный запрос нельзя — он мог изменить мир.
extern "C" fn world(ptr: *const u8, len: i32, out: *mut u8, cap: i32) -> i32 {
    let line = unsafe { text(ptr, len) };
    let reply = if line == WORLD_REST {
        PENDING_REPLY.take()
    } else {
        host().map(|p| p.world_request(line)).unwrap_or_default()
    };
    if out.is_null() || reply.len() > cap.max(0) as usize {
        let full = i32::try_from(reply.len()).unwrap_or(i32::MAX);
        PENDING_REPLY.set(reply);
        return -full;
    }
    unsafe { std::ptr::copy_nonoverlapping(reply.as_ptr(), out, reply.len()) };
    reply.len() as i32
}

/// Id состояния блока; -1 — мира или чанка нет, либо Y вне границ.
extern "C" fn block_state(dim: i32, x: i32, y: i32, z: i32) -> i32 {
    host()
        .and_then(|p| p.plugin_block(dim, [x, y, z]))
        .map_or(-1, |s| s as i32)
}

/// Поставить состояние по id; с физикой соседи обновятся в тике. 1 — поставлен.
extern "C" fn set_block_state(dim: i32, x: i32, y: i32, z: i32, state: i32, physics: i32) -> i32 {
    let Ok(state) = u32::try_from(state) else {
        return 0;
    };
    host().is_some_and(|p| p.plugin_set_block(dim, [x, y, z], state, physics != 0)) as i32
}

/// Запрос остатка: ответ, который не влез в буфер прошлого вызова.
const WORLD_REST: &str = "\u{0}rest";

thread_local! {
    static PENDING_REPLY: std::cell::Cell<String> = const { std::cell::Cell::new(String::new()) };
}

extern "C" fn log(level: i32, ptr: *const u8, len: i32) {
    let msg = unsafe { text(ptr, len) };
    match level {
        0 => tracing::error!("{msg}"),
        1 => tracing::warn!("{msg}"),
        2 => tracing::info!("{msg}"),
        _ => tracing::debug!("{msg}"),
    }
}

#[cfg(test)]
mod busy_tests {
    use super::Busy;

    /// Задача видна, пока идёт, и ожидание кончается вместе с ней.
    #[test]
    fn busy_names_the_running_job() {
        let busy = Busy::default();
        assert_eq!(busy.current(), 0);
        let job = busy.job();
        let first = busy.current();
        assert_ne!(first, 0);
        let started = std::time::Instant::now();
        busy.settle(std::time::Duration::from_millis(20));
        assert!(started.elapsed() >= std::time::Duration::from_millis(20));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                drop(job);
            });
            busy.settle(std::time::Duration::from_secs(10));
        });
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(busy.current(), 0);
        let _next = busy.job();
        assert_ne!(busy.current(), first);
    }
}

#[cfg(test)]
mod version_tests {
    use super::version_code;

    /// Отрицательный отпечаток Java читает как «не онлайн» и не кеширует.
    #[test]
    fn player_version_is_never_negative() {
        for v in [0, 1, 1 << 63, u64::MAX, 0x9E37_79B9_7F4A_7C15] {
            assert!(version_code(v) >= 0, "{v:#x}");
        }
        assert_ne!(version_code(u64::MAX), version_code(u64::MAX - 1));
    }
}
