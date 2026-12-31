//! `PlayPlan`: общее состояние сервера и его сборка.

use super::*;

pub(super) const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(15);

pub(super) const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(30);

/// Сколько ждать ответа плагинов на отменяемое событие; дольше — не отменено.
pub(super) const PLUGIN_TIMEOUT: Duration = Duration::from_secs(1);
/// Ответа `PlayerMoveEvent` ждём дольше: пока плагины молчат, игрок в Paper
/// никуда не идёт. Не дождались — шаг отменён.
pub(super) const MOVE_TIMEOUT: Duration = Duration::from_secs(5);
/// Сколько ждать обработчики `PlayerQuitEvent` до сохранения игрока (меньше,
/// чем повторный вход ждёт прежнюю сессию в `evict_session`).
pub(super) const QUIT_TIMEOUT: Duration = Duration::from_secs(3);

/// `World.save()` / `/save-all flush`: блокирующий сейв, который ставит сервер.
pub type SaveHook = dyn Fn(&PlayPlan) -> Result<usize, String> + Send + Sync;

/// `globalLevelEvent`: получатель, id, позиция звука, флаг global.
pub(super) type GlobalSound = (Uuid, i32, [i32; 3], bool);

/// `/schedule function`: имя, тик срабатывания и источник выполнения.
pub(crate) struct ScheduledFunction {
    pub at: i64,
    pub name: String,
    pub source: commands::dispatch::Source,
}

pub struct PlayPlan {
    pub(super) ids: Ids,
    /// id пакета play/clientbound -> имя из packets.json (для ProtocolLib).
    pub(super) packet_names: FastMap<i32, String>,
    pub(super) login: Login,
    /// Состояние каждого включённого измерения.
    pub(super) dims: FastMap<Dimension, DimState>,
    /// Сетевые id типов измерений (`dimension_type`) по ключу измерения.
    pub(super) dimension_types: FastMap<Dimension, i32>,
    /// Измерение, в котором идёт тик и по умолчанию работают сессии.
    ///
    /// Оверворлд — «своё» измерение для всех старых вызовов `block`/`set_block`:
    /// так 300 обращений не пришлось переписывать, а Ад и Край адресуются
    /// явно через `*_in`.
    /// `AtomicU8` вместо мьютекса: значение читается на каждом `sim()` —
    /// `Release`/`Acquire` дают ту же видимость, что и замок, но без него.
    pub(super) active: AtomicU8,
    /// Тело чанка (одинаковое для всех координат плоского мира).
    pub(super) chunk_body: Vec<u8>,
    /// Чанк генератора (плоский мир); изменённые чанки — в `edited`.
    /// Нормальный мир: столбцы, которых нет на диске. Плоский мир — `None`.
    pub(super) trees: Arc<chunkwake_worldgen::feature::RuntimeTrees>,
    /// Фабрика генераторов динамических миров (`WorldCreator.seed`).
    /// `None` — мир плоский: у него генератор не нужен.
    pub(super) dynamic_factory: Option<DynamicFactoryFn>,
    /// Тег точки интереса (`minecraft:village`) → типы.
    pub(super) poi_tags: HashMap<String, HashSet<String>>,
    /// Id и `#теги` `worldgen/structure` для tab-complete. Клиенту этот реестр не шлётся.
    pub(super) structure_names: Vec<String>,
    /// Точки интереса загруженных чанков: чанк → позиции и тип.
    /// Изменённые столбцы и номер их правки (для сверки с кэшем кадров).
    /// Столбцы, чья правка выросла после последней записи (скан автосейва — по ним).
    /// Изменения блоков текущего тика: секция → (локальный индекс, состояние).
    pub(super) pending_blocks: Mutex<PendingBlocks>,
    /// Правка мира целиком (установка с формой и сигналом, тик редстоуна):
    /// рассылка не видит промежуточных состояний, иначе клиент мигает.
    pub(super) world_edit: Mutex<()>,
    /// Пролив света при генерации чанка: `spread_chunk` читает соседей и
    /// пишет в них, поэтому два одновременных пролива дают тёмный шов.
    pub(super) light_lock: Mutex<()>,
    pub(super) light: Arc<LightTable>,
    /// Ленивая загрузка с диска: источник чанков.
    pub(super) source: std::sync::OnceLock<Arc<dyn ChunkSource>>,
    /// Замки загрузки по шардам: разные регионы читаются параллельно.
    /// Один общий замок сериализовал всю загрузку — на 32 это четыре региона
    /// по 1024 чанка NBT строго по очереди.
    pub(super) region_load: Vec<Mutex<()>>,
    /// Сервер останавливается: поток тика выходит ([`Self::stop_tick`]).
    pub(super) tick_stopped: std::sync::atomic::AtomicBool,
    /// Пул генерации: тяжёлый счёт чанков идёт вне задачи сессии.
    pub(super) gen_pool: std::sync::OnceLock<Arc<crate::chunkgen::GenPool>>,
    /// Слабая ссылка на себя: задачам пула нужен `'static` доступ к плану.
    pub(super) self_weak: std::sync::OnceLock<std::sync::Weak<Self>>,
    /// ID предмета → состояние блока, который он ставит.
    pub(super) item_blocks: Vec<Option<u32>>,
    pub(super) spawn: [f64; 3],
    /// Радиус `spawn-protection`. 0 — выключено. Не-оператор не ломает и не ставит внутри.
    pub(super) spawn_protection: std::sync::atomic::AtomicI32,
    /// ID типа сущности `minecraft:player` в реестре `entity_type`.
    pub(super) player_type: i32,
    pub(super) next_entity_id: AtomicI32,
    pub(super) hub: Hub,
    /// Кадры появления сущностей: один пакет на многих зрителей.
    pub(super) spawn_frames: Mutex<SpawnFrameCache>,
    /// Кадры удаления сущности: тоже один пакет на всех, кто её видел.
    pub(super) remove_frames: Mutex<FastMap<i32, Frame>>,
    /// `BlockState.isRandomlyTicking` по номеру состояния: строится один раз.
    /// Состояния, держащие осадки (`MOTION_BLOCKING`), по номеру.
    pub(super) precipitation_mask: std::sync::OnceLock<Vec<bool>>,
    pub(super) random_ticking: std::sync::OnceLock<Vec<bool>>,
    /// `#sulfur_cube_swallowable` по номеру предмета: мобы спрашивают о каждом
    /// лежащем предмете каждый тик.
    pub(super) swallowable: std::sync::OnceLock<Vec<bool>>,
    /// `#piglin_loved` так же.
    pub(super) piglin_loved: std::sync::OnceLock<Vec<bool>>,
    /// Списки спавна с разобранными видами: см. [`Self::spawn_tables`].
    pub(super) spawn_tables: std::sync::OnceLock<super::mobs::natural_spawn::SpawnTables>,
    /// Состояния порталов Ада, Края и шлюза.
    pub(super) portal_states: std::sync::OnceLock<Vec<bool>>,
    /// Хоть одна сущность меняла мир: иначе обёртки плагинов не ищут её.
    pub(super) travelled: AtomicBool,
    /// Виды состояний (`kinds`): огонь, кровать, листва, медь — по номеру.
    pub(super) state_kinds: std::sync::OnceLock<Vec<u16>>,
    /// Среда, вода и еда овцы по номеру состояния (`kinds::MobCell`): тик мобов
    /// спрашивает их тысячи раз за тик.
    pub(super) mob_cells: std::sync::OnceLock<Vec<kinds::MobCell>>,
    /// Трение, отскок и вязкость по номеру состояния (`kinds::surfaces`).
    pub(super) surfaces: std::sync::OnceLock<Vec<crate::mobs::Surface>>,
    /// Наборы звуков и признаки шага по номеру состояния (`steps`).
    pub(super) step_cells: std::sync::OnceLock<super::steps::StepTable>,
    /// ID типов аргументов и подсказок для пакета `commands`.
    pub(super) parsers: text::CommandParsers,
    pub(super) survival: SurvivalData,
    pub(super) hooks: std::sync::OnceLock<Arc<dyn PluginHooks>>,
    pub(super) hooks_dead: AtomicBool,
    /// Команды плагинов для дерева `commands` у клиента.
    pub(super) plugin_commands: Mutex<Vec<crate::play::commands::PluginCommand>>,
    /// До какого тика игроку нельзя входить в портал снова
    /// (`Entity.PortalCooldown`, 300 тиков).
    pub(super) portal_cooldown: Mutex<FastMap<Uuid, u64>>,
    /// Группа `use_cooldown` → тик `game_time`, с которого предмет снова можно использовать.
    pub(super) item_use_cooldown: Mutex<FastMap<Uuid, FastMap<String, i64>>>,
    /// `PortalProcessor.portalTime` игроков, стоящих в портале.
    pub(super) portal_time: Mutex<FastMap<Uuid, u32>>,
    /// Позиция входа в Нижний мир (`ServerPlayer.enteredNetherPosition`).
    pub(super) nether_entry: Mutex<FastMap<Uuid, [f64; 3]>>,
    /// Кто ввёл животное в режим размножения (`Animal.getLoveCause`).
    pub(super) love_cause: Mutex<FastMap<i32, Uuid>>,
    /// `ServerPlayer.seenCredits`: титры Края уже показаны.
    pub(crate) seen_credits: Mutex<HashSet<Uuid>>,
    /// Стрелы в теле и `collides`.
    pub(super) bodies: bodies::Bodies,
    /// Попугаи на плечах игроков.
    pub(super) shoulders: Mutex<FastMap<Uuid, shoulders::Shoulders>>,
    /// Содержимое открытых станков для `getOpenInventory().getTopInventory()`.
    pub(super) open_tops: Mutex<FastMap<Uuid, Vec<Slot>>>,
    /// `Player.lastDeathLocation`.
    pub(crate) last_deaths: Mutex<FxHashMap<Uuid, (String, [i32; 3])>>,
    /// `Server.setMaxPlayers`/`motd(…)`: поверх `server.properties`.
    pub(crate) listing: Mutex<(Option<usize>, Option<serde_json::Value>)>,
    /// `setSpawnLimit`/`setTicksPerSpawns` и `bukkit.yml`: (мир или весь
    /// сервер, категория) → (лимит, период).
    #[allow(clippy::type_complexity)]
    pub(super) spawn_rules: Mutex<FastMap<(Option<Dimension>, usize), (Option<u32>, Option<i64>)>>,
    /// `PlayerAdvancements.lastSelectedTab`: выбранная вкладка достижений.
    pub(super) selected_tab: Mutex<FastMap<Uuid, String>>,
    /// `BukkitValues` игроков: PDC плагинов (`Player.getPersistentDataContainer`).
    pub(super) bukkit_values: Mutex<FastMap<Uuid, chunkwake_world::nbt::Compound>>,
    /// `RootVehicle` между выходом и записью / между чтением и входом.
    pub(super) root_vehicles: Mutex<FastMap<Uuid, chunkwake_world::nbt::Compound>>,
    /// Статистика по игрокам: (тип, значение) → счётчик.
    pub(super) stats: Mutex<FastMap<Uuid, PlayerStats>>,
    /// Счётчики, изменившиеся после последнего запроса статистики клиентом.
    pub(super) stats_dirty: Mutex<FastMap<Uuid, std::collections::HashSet<(i32, i32)>>>,
    /// Прогресс достижений по игрокам.
    pub(super) advancement_progress: Mutex<FastMap<Uuid, AdvProgress>>,
    /// Что из дерева достижений игрок уже видит и что ещё не отправлено.
    pub(super) advancement_views: Mutex<FastMap<Uuid, advancement_tree::View>>,
    /// Тик последнего звука нового уровня (`Player.lastLevelUpTime`).
    pub(super) level_sounds: Mutex<FastMap<Uuid, u64>>,
    /// Чанки, для которых структуры уже посчитаны фоном.
    pub(super) structure_warm: Arc<Mutex<super::mining::StructureWarm>>,
    /// Номера достижений, чьи награды выдаются в конце тика.
    pub(super) advancement_rewards: Mutex<Vec<(Uuid, u32)>>,
    /// Инвентарь при прошлой проверке `inventory_changed`.
    pub(super) inventory_seen: Mutex<FastMap<Uuid, advancement_tree::Seen>>,
    /// Книга рецептов по игрокам.
    pub(super) recipe_books: Mutex<FastMap<Uuid, recipe_book::BookState>>,
    /// `SignBlockEntity.playerWhoMayEdit`: кому открыт редактор таблички.
    pub(super) sign_editors: Mutex<FastMap<(Dimension, [i32; 3]), Uuid>>,
    /// Игроки на экране титров: `PERFORM_RESPAWN` вернёт их из Края.
    pub(super) won_game: Mutex<HashSet<Uuid>>,
    /// Инвентари плагинов (`Bukkit.createInventory`) по номеру.
    pub(super) plugin_invs: Mutex<FastMap<i32, PluginInv>>,
    pub(super) next_plugin_inv: std::sync::atomic::AtomicI32,
    /// Сундук Края игрока как инвентарь плагина (`HumanEntity.getEnderChest`).
    pub(super) ender_invs: Mutex<FastMap<Uuid, i32>>,
    /// Инвентари игроков, открытые другим через плагин (`/invsee`).
    pub(super) player_invs: Mutex<FastMap<Uuid, i32>>,
    /// Торговцы плагинов (`Server.createMerchant`): номера меньше нуля.
    pub(super) merchants: Mutex<FastMap<i32, villagers::PluginMerchant>>,
    pub(super) next_merchant: std::sync::atomic::AtomicI32,
    /// Чем игрок пользуется: слот и тик начала (`LivingEntity.getUseItem`).
    pub(super) using: Mutex<FastMap<Uuid, (usize, i64)>>,
    /// Тики сервера (для редстоуна).
    pub(super) server_ticks: std::sync::atomic::AtomicU64,
    /// Поток тика сейчас внутри тика мира.
    pub(super) ticking: std::sync::atomic::AtomicBool,
    pub(super) players_source: std::sync::OnceLock<Arc<dyn PlayerSource>>,
    /// Карты (`data/minecraft/maps`), загруженные и созданные.
    pub(super) maps: Mutex<maps::MapStore>,
    /// Каталог `data/minecraft/maps` мира; без него карты живут только в памяти.
    pub(super) maps_dir: std::sync::OnceLock<std::path::PathBuf>,
    /// Жидкость состояния для карт: 0 — нет, 1 — вода, 2 — лава.
    pub(super) map_fluids: std::sync::OnceLock<Vec<u8>>,
    /// Несохранённые снимки игроков.
    pub(super) player_saves: Mutex<FastMap<Uuid, PlayerSave>>,
    pub(super) ops: std::sync::OnceLock<OpList>,
    /// Имя предмета по ID (`minecraft:bread`).
    pub(super) item_names: Vec<String>,
    /// Зеркало онлайн-игроков для плагинов и каналы управления их сессиями.
    pub(super) live: Mutex<FastMap<Uuid, Live>>,
    /// Команды, которые сессия ещё не приняла: [`Self::publish_live`] кладёт их
    /// поверх её снимка. Иначе снимок, снятый между `setItem` и его приёмом,
    /// на миг возвращал плагину старый предмет. Замок берётся после `live`.
    pub(super) live_pending: Mutex<FastMap<Uuid, std::collections::VecDeque<Control>>>,
    /// Старый снимок игрока: ревизии больше нет — отпечаток считается по полям.
    pub(super) state_cache: Mutex<FastMap<Uuid, (u64, Arc<str>)>>,
    pub(super) controls: Mutex<FastMap<Uuid, tokio::sync::mpsc::UnboundedSender<Control>>>,
    pub(super) configuration: super::configuration_events::ConfigurationState,
    /// `ServerPlayer.lastActionTime`: миллисекунды от `started` на игрока.
    /// Сессия держит свой `Arc` и пишет в него без замка.
    pub(super) idle: Mutex<FastMap<Uuid, Arc<AtomicU64>>>,
    /// Начало отсчёта для `idle`.
    pub(super) idle_from: Instant,
    /// Неуязвимость игрока к ударам мобов (`invulnerableTime`, `lastHurt`):
    /// тик последнего удара и его сила. Общая на все измерения: в ванили
    /// это поле `ServerPlayer`, а не мира.
    pub(super) mob_hits: Mutex<FastMap<Uuid, (i64, f32)>>,
    /// Удар раввагера по игроку: цель → (UUID атакующего, тик игры).
    /// Щит обрабатывается в сессии защищающегося асинхронно; по этому следу
    /// вызывается `Ravager.blockedByItem` (`StunTick` и отбрасывание).
    pub(super) mob_strikes: Mutex<FastMap<Uuid, (u128, i64)>>,
    /// Клиент ещё не загрузился (`!hasClientLoaded`): игровой тик, до
    /// которого игрок неуязвим, `i64::MAX` — экран смерти до респауна.
    /// Общая на все измерения: `clientLoadedTimeoutTimer` живёт в соединении.
    pub(super) client_loading: Mutex<ClientLoading>,
    /// Варианты картин из `painting_variant`.
    pub(super) painting_variants: Vec<paintings::PaintingVariant>,
    pub(super) shutting_down: AtomicBool,
    /// Чанки в радиусе симуляции вокруг игроков: только они тикают.
    ///
    /// За `Arc`, потому что набор читают десять подсистем за тик. Раньше
    /// каждая делала `.lock().unwrap().clone()` — при 10 игроках и радиусе 6
    /// это ~1.7 тыс. хэш-вставок × 10 каждые 50 мс. Теперь это одна атомарная
    /// прибавка на подсистему, а сам набор пересобирается только когда
    /// кто-то переехал в другой чанк.
    /// Время суток (0..24000). Тик двигает его и шлёт клиенту, клиент сам не считает.
    pub(super) day_time: AtomicI64,
    /// Состояние часов; счёт верхних — в `day_time`.
    pub(super) clocks: Mutex<super::clocks::WorldClocks>,
    /// Сколько серверных тиков прошло с запуска (`/time query gametime`).
    pub(super) game_time: AtomicI64,
    /// Отложенные `/schedule function`.
    pub(super) scheduled_functions: Mutex<Vec<ScheduledFunction>>,
    /// Замеры тика: окна TPS/MSPT, перцентили и управление `/tick`.
    pub(crate) ticks: Mutex<chunkwake_metrics::TickStats>,
    /// Переменные сервера: геймрулы, погода, белый список, баны.
    pub(crate) vars: crate::play::commands::state::ServerVars,
    /// `DataVersion` последнего сохранения — для часов выгружаемого мира.
    pub(super) clocks_version: std::sync::atomic::AtomicI32,
    pub(super) weather_levels: Mutex<std::collections::BTreeMap<Dimension, (f32, f32)>>,
    /// Счётчики сети для снимка нагрузки.
    pub(crate) net_stats: crate::play::commands::net::NetStats,
    /// Пинг игроков по RTT `keep_alive`: uuid → мс.
    pub(crate) pings: Mutex<FastMap<Uuid, f32>>,
    /// Загрузка процесса из сэмплера сервера: `/top` её не опрашивает сам,
    /// потому что `sysinfo` считает проценты между двумя опросами.
    pub(crate) proc_stats: Mutex<chunkwake_metrics::ProcStats>,
    /// Есть ли работа в этом тике: игроки, сущности, отложенные тики.
    ///
    /// Флаг ставится теми, кто добавляет работу (вход игрока, спавн, дроп,
    /// расписание), и пересчитывается в конце каждого рабочего тика. Раньше
    /// `idle()` на каждом тике пробовал десяток мьютексов — 250 нс простоя на
    /// пустом сервере, то есть в сто раз больше самого тика.
    pub(super) work_pending: AtomicBool,
    /// Профиль включён (`/debug start` или внешний приёмник): без него тик
    /// не берёт замки профиля и не зовёт часы системы.
    pub(super) profiling: AtomicBool,
    /// Пересчёт `/debug`: тики в файл.
    pub(super) debug_profile: Mutex<Option<DebugProfile>>,
    /// Куда отдавать замеры по фазам тика: ставит сервер, чтобы профиль
    /// попадал в тот же `Live`, что и остальные метрики. Без приёмника
    /// замеры просто не собираются — лаборатории и тесты его не ставят.
    pub(super) profile_sink: Mutex<Option<ProfileSink>>,
    /// Куда писать профиль: каталог мира.
    pub(crate) debug_dir: std::path::PathBuf,
    /// Просьба остановить сервер (`/stop`, сигнал консоли).
    pub(super) shutdown: AtomicBool,
    /// Зерно мира для `/seed`.
    pub(crate) seed: i64,
    /// Название сервера для снимка нагрузки (`motd`).
    pub(crate) motd: String,
    /// Сколько занял последний автосейв, мс.
    pub(crate) autosave_ms: std::sync::atomic::AtomicU32,
    /// С какого момента считаем аптайм.
    pub(crate) started: Instant,
    /// Порог сжатия: попадает в снимок и `/perf`.
    pub(crate) compression_threshold: i32,
    /// Точки возрождения игроков (`/spawnpoint`); `None` — спавн мира.
    pub(crate) spawn_points: Mutex<HashMap<Uuid, Option<SpawnPoint>>>,
    pub(super) sleepers: Mutex<HashMap<Uuid, [i32; 3]>>,
    /// Мини-`EnderDragonFight`: убийство и возрождение дракона Края.
    pub(super) dragon_fight: Mutex<DragonFight>,
    /// `/data … storage`: корни командных хранилищ (`namespace:path`).
    pub(crate) command_storage: Mutex<HashMap<String, Compound>>,
    /// Уже отмеченные на картах структуры (`skip_existing`).
    pub(crate) map_claims: Mutex<HashSet<(Dimension, [i32; 3])>>,
    /// Активные рейды (`Raid`): волны разбойников и `raid_win`.
    pub(super) raids: Mutex<Vec<raids::Raid>>,
    /// `Raids.nextId` и `Raids.tick` миров с рейдами.
    pub(super) raid_clocks: Mutex<FastMap<Dimension, raids::RaidClock>>,
    /// `ServerPlayer.raidOmenPosition`.
    pub(super) raid_omen_pos: Mutex<FastMap<Uuid, [i32; 3]>>,
    /// `ServerPlayer.wardenSpawnTracker`.
    pub(super) warden_trackers: Mutex<FastMap<Uuid, shrieker::WardenTracker>>,
    /// `VillageSiege`: ночная осада деревни.
    pub(super) siege: Mutex<raids::SiegeState>,
    /// `PatrolSpawner`: таймер патрулей пиллагеров.
    pub(super) patrol: Mutex<raids::PatrolState>,
    /// Режим игры по умолчанию (`/defaultgamemode`).
    pub(crate) default_game_mode: std::sync::atomic::AtomicU8,
    /// Просьба сохранить мир (`/save-all`).
    pub(crate) save_requested: AtomicBool,
    /// Синхронный сейв для `World.save()`: ставится сервером при старте.
    pub(super) save_hook: Mutex<Option<Arc<SaveHook>>>,
    /// Белый список включён (`/whitelist on`).
    pub(crate) whitelist_enabled: AtomicBool,
    /// `allow-flight`: выживание и приключение тоже могут летать.
    pub(crate) allow_flight: AtomicBool,
    /// Сколько динамита тикает за тик в одном мире (`max-tnt-per-tick`).
    pub(super) tnt_per_tick: std::sync::atomic::AtomicUsize,
    /// `pause-when-empty-seconds` и сколько тиков подряд сервер пуст.
    pub(super) empty_pause: super::tick::EmptyPause,
    /// Каталог сервера для `/reload` (`ops.json`).
    pub(crate) reload_dir: Option<std::path::PathBuf>,
    /// Каталог мира: `data/command_storage_<namespace>.dat`.
    pub(crate) world_dir: Option<std::path::PathBuf>,
    /// Таблица счёта `scoreboard`.
    pub(crate) scoreboard: Mutex<crate::play::commands::scoreboard::Scoreboard>,
    /// Игроки, которым плагин показал своё табло (`Player.setScoreboard`).
    pub(crate) own_boards: Mutex<HashMap<Uuid, super::scoreboard_view::BoardView>>,
    /// Команды `/team`.
    pub(crate) teams: Mutex<crate::play::commands::team::Board>,
    /// Хвост NBT сущности, который не является живым полем (`CustomName` и т. п.).
    pub(crate) entity_extra: Mutex<HashMap<Uuid, Compound>>,
    /// Метки `/tag`. Ключ — UUID цели, у моба он выводится из id сущности.
    pub(crate) entity_tags: Mutex<HashMap<Uuid, Vec<String>>>,
    /// Собственные UUID и общие поля немобовых сущностей.
    pub(super) registry: Mutex<shared::Registry>,
    /// Последовательности `/random`: имя → состояние `Xoroshiro128++`.
    /// Имена ванильных файлов реестров для подсказок: папка → `namespace:path`.
    pub(crate) data_names: Mutex<HashMap<&'static str, Vec<String>>>,
    pub(crate) random_seq: Mutex<HashMap<String, chunkwake_worldgen::random::Xoroshiro>>,
    /// Полоски `/bossbar`.
    pub(crate) boss_bars: Mutex<HashMap<String, crate::play::commands::extra::BossBar>>,
    /// Секундомеры `/stopwatch` (реальное время, не тики).
    pub(crate) stopwatches: Mutex<HashMap<String, crate::play::commands::extra::Watch>>,
    /// Экранные эффекты `/posteffect` по игроку.
    pub(crate) post_effects: Mutex<HashMap<Uuid, Vec<String>>>,
    /// Способности, личное время и погода игроков (`player_prefs.rs`).
    pub(super) prefs: Mutex<FastMap<Uuid, player_prefs::Prefs>>,
    /// Номера пакетов из `player_prefs::RAW_PACKETS`.
    pub(super) raw_packets: [i32; player_prefs::RAW_PACKETS.len()],
    /// Растёт с каждой правкой атрибута игрока: сессии сверяют его дёшево.
    pub(crate) attribute_version: std::sync::atomic::AtomicU64,
    /// База и модификаторы `/attribute` по UUID сущности.
    pub(crate) entity_attributes:
        Mutex<HashMap<Uuid, HashMap<String, crate::attributes::AttrState>>>,
    /// Цвет и стиль `/waypoint` по UUID игрока.
    pub(crate) waypoints: Mutex<HashMap<Uuid, crate::play::commands::waypoint::WaypointIcon>>,
    /// Пакеты шкалы локатора, ушедшие другим игрокам и вошедшему.
    pub(super) locator_packets: Mutex<Vec<Vec<u8>>>,
    /// Серые строки `chat.type.admin`, только что отданные операторам и логу.
    pub(super) admin_notices: Mutex<Vec<(Uuid, String)>>,
    /// Объявления достижений в чат (`chat.type.advancement.*`).
    pub(super) advancement_chat: Mutex<Vec<String>>,
    /// Пакеты `globalLevelEvent`: кому, id, позиция звука, флаг global.
    pub(super) global_sounds: Mutex<Vec<GlobalSound>>,
    /// Тела частиц `/particle` (`level_particles`), без заголовка пакета.
    pub(super) particle_bodies: Mutex<Vec<Vec<u8>>>,
    /// Протокольные id `particle_type` для `/particle`.
    pub(super) particle_types: Mutex<HashMap<String, i32>>,
    /// `en_us.json` из ванильного jar: фразы команд в консоли.
    pub(super) command_lang: Mutex<HashMap<String, String>>,
    /// Связи `execute on`: vehicle, passengers и остальные, если они уже есть.
    pub(crate) links: Mutex<HashMap<Uuid, crate::play::commands::execute::Links>>,
    /// Имя мира (`level-name`) для сообщений.
    pub(crate) level_name: String,
    /// Версия игры для `/version` и снимка.
    pub(crate) version_name: String,
    pub(crate) version_protocol: i32,
    /// Регенерация, отравление, иссушение, голод — id из реестра, один раз при старте.
    pub(super) effect_kinds: survival::EffectKinds,
    /// `wet_sponge`, `bucket`, `water_bucket` для тика печи.
    pub(super) sponge: Option<(i32, i32, i32)>,
    /// Наибольший обзор вошедших игроков: радиус, который выгрузка не трогает.
    pub(super) view_radius: std::sync::atomic::AtomicI32,
}

/// Состав, по которому посчитан набор симуляции: радиус, чанки игроков, форс.
/// Последнее — число столбцов и эпоха выгрузки, при которых кого-то из набора
/// ещё не было в памяти.
pub(super) type SimulatedKey = (i32, Vec<(i32, i32)>, Vec<(i32, i32)>, Option<(usize, u64)>);

/// Сжатый кадр, общий для многих соединений.
pub(super) type Frame = Arc<Vec<u8>>;

/// Быстрая карта: ключи — целые числа и их кортежи.
pub(super) type FastMap<K, V> = FxHashMap<K, V>;

/// Статистика игрока: (тип, значение) → счётчик.
pub(crate) type PlayerStats = FastMap<(String, String), i32>;

/// Прогресс достижений: advancement → критерий → время получения (мс).
pub(crate) type AdvProgress = FastMap<String, FastMap<String, i64>>;

/// Быстрое множество: те же ключи.
pub(super) type FastSet<K> = FxHashSet<K>;

pub(super) const AIR: u32 = 0;

/// Период рассылки движений (тик ванилы).
pub(super) const TICK: Duration = Duration::from_millis(50);
/// Не чаще раза в столько тиков отставшему клиенту заново шлётся его вид.
pub(super) const RESYNC_TICKS: u64 = 100;

/// Снимок игрока для сохранения — раз в 5 с.
pub(super) const SNAPSHOT_TICKS: u32 = 100;

/// Как часто вместо дельты слать абсолютную позицию (у ванилы — раз в 60 тиков).
pub(super) const SYNC_EVERY: u32 = 60;

impl std::fmt::Debug for PlayPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayPlan")
            .field("chunk_body", &self.chunk_body.len())
            .finish_non_exhaustive()
    }
}

#[own_unit]
impl PlayPlan {
    pub fn build(
        packets: &PacketTable,
        login: Login,
        world: WorldSpec,
        compression_threshold: i32,
    ) -> Result<Self, DataError> {
        init_custom_slots();
        let WorldSpec {
            template,
            trees,
            dynamic_factory,
            poi_tags,
            structure_names,
            item_blocks,
            spawn,
            player_type,
            light,
            parsers,
            survival,
            dimensions,
        } = world;
        let cb = |name| packets.id(State::Play, Direction::Clientbound, name);
        let sb = |name| packets.id(State::Play, Direction::Serverbound, name);
        let mut item_names = vec![
            String::new();
            survival
                .item_ids
                .values()
                .max()
                .map_or(0, |&m| m as usize + 1)
        ];
        for (name, &id) in &survival.item_ids {
            item_names[id as usize] = name.clone();
        }
        chunkwake_protocol::components::set_item_types(item_names.clone());
        let effect_kinds = survival::EffectKinds {
            regeneration: survival.effects.get("minecraft:regeneration").copied(),
            poison: survival.effects.get("minecraft:poison").copied(),
            wither: survival.effects.get("minecraft:wither").copied(),
            hunger: survival.effects.get("minecraft:hunger").copied(),
            speed: survival.effects.get("minecraft:speed").copied(),
            slowness: survival.effects.get("minecraft:slowness").copied(),
            weakness: survival.effects.get("minecraft:weakness").copied(),
            strength: survival.effects.get("minecraft:strength").copied(),
            levitation: survival.effects.get("minecraft:levitation").copied(),
            slow_falling: survival.effects.get("minecraft:slow_falling").copied(),
            absorption: survival.effects.get("minecraft:absorption").copied(),
            freezing: survival.effects.get("minecraft:freezing").copied(),
        };
        let sponge = survival
            .item_ids
            .get("minecraft:wet_sponge")
            .copied()
            .zip(survival.item_ids.get("minecraft:bucket").copied())
            .zip(survival.item_ids.get("minecraft:water_bucket").copied())
            .map(|((s, b), w)| (s, b, w));
        // Режим игры по умолчанию до `/defaultgamemode`.
        let login_game_mode = login.spawn.game_mode;
        let mut load_gated = [0; LOAD_GATED_PACKETS.len()];
        for (slot, name) in load_gated.iter_mut().zip(LOAD_GATED_PACKETS) {
            *slot = sb(name)?;
        }
        let painting_variants = paintings::load_variants(&survival.data_dir);
        let mut packet_names: FastMap<i32, String> = FastMap::default();
        for (state, dir, name, id) in packets.entries() {
            if state == State::Play && dir == Direction::Clientbound {
                packet_names.insert(id, name.to_owned());
            }
        }
        Ok(Self {
            packet_names,
            ids: Ids {
                login: cb("login")?,
                game_event: cb("game_event")?,
                game_rule_values: cb("game_rule_values")?,
                set_chunk_cache_center: cb("set_chunk_cache_center")?,
                set_chunk_cache_radius: cb("set_chunk_cache_radius")?,
                set_default_spawn_position: cb("set_default_spawn_position")?,
                initialize_border: cb("initialize_border")?,
                set_border_center: cb("set_border_center")?,
                set_border_lerp_size: cb("set_border_lerp_size")?,
                set_border_size: cb("set_border_size")?,
                set_border_warning_delay: cb("set_border_warning_delay")?,
                set_border_warning_distance: cb("set_border_warning_distance")?,
                set_camera: cb("set_camera")?,
                swing_animation: cb("swing_animation")?,
                set_passengers: cb("set_passengers")?,
                set_entity_link: cb("set_entity_link")?,
                merchant_offers: cb("merchant_offers")?,
                boss_event: cb("boss_event")?,
                post_effects: cb("post_effects")?,
                chunks_biomes: cb("chunks_biomes")?,
                waypoint: cb("waypoint")?,
                clear_dialog: cb("clear_dialog")?,
                level_particles: cb("level_particles")?,
                level_chunk_with_light: cb("level_chunk_with_light")?,
                chunk_batch_start: cb("chunk_batch_start")?,
                chunk_batch_finished: cb("chunk_batch_finished")?,
                player_position: cb("player_position")?,
                keep_alive: cb("keep_alive")?,
                sb_resource_pack: sb("resource_pack")?,
                resource_pack_push: cb("resource_pack_push")?,
                resource_pack_pop: cb("resource_pack_pop")?,
                forget_level_chunk: cb("forget_level_chunk")?,
                player_info_update: cb("player_info_update")?,
                player_abilities: cb("player_abilities")?,
                player_info_remove: cb("player_info_remove")?,
                tab_list: cb("tab_list")?,
                system_chat: cb("system_chat")?,
                player_chat: cb("player_chat")?,
                disguised_chat: cb("disguised_chat")?,
                player_combat_kill: cb("player_combat_kill")?,
                sb_chat: sb("chat")?,
                sb_command_suggestion: sb("command_suggestion")?,
                command_suggestions: cb("command_suggestions")?,
                sb_keep_alive: sb("keep_alive")?,
                sb_pong: sb("pong")?,
                sb_chat_ack: sb("chat_ack")?,
                sb_chat_session_update: sb("chat_session_update")?,
                sb_client_tick_end: sb("client_tick_end")?,
                sb_configuration_acknowledged: sb("configuration_acknowledged")?,
                start_configuration: cb("start_configuration").unwrap_or(-1),
                server_links: cb("server_links").unwrap_or(-1),
                sb_cookie_response: sb("cookie_response")?,
                sb_debug_subscription_request: sb("debug_subscription_request")?,
                sb_move_pos: sb("move_player_pos")?,
                sb_move_pos_rot: sb("move_player_pos_rot")?,
                sb_move_rot: sb("move_player_rot")?,
                sb_move_status: sb("move_player_status_only")?,
                add_entity: cb("add_entity")?,
                entity_position_sync: cb("entity_position_sync")?,
                move_vehicle: cb("move_vehicle")?,
                rotate_head: cb("rotate_head")?,
                remove_entities: cb("remove_entities")?,
                set_entity_data: cb("set_entity_data")?,
                set_equipment: cb("set_equipment")?,
                take_item_entity: cb("take_item_entity")?,
                set_entity_motion: cb("set_entity_motion")?,
                add_entity_motion: cb("add_entity_motion")?,
                explode: cb("explode")?,
                set_held_slot: cb("set_held_slot")?,
                move_entity_pos_rot: cb("move_entity_pos_rot")?,
                move_entity_rot: cb("move_entity_rot")?,
                move_entity_pos: cb("move_entity_pos")?,
                block_update: cb("block_update")?,
                block_entity_data: cb("block_entity_data")?,
                tag_query: cb("tag_query")?,
                pong_response: cb("pong_response")?,
                select_advancements_tab: cb("select_advancements_tab")?,
                block_destruction: cb("block_destruction")?,
                section_blocks_update: cb("section_blocks_update")?,
                block_changed_ack: cb("block_changed_ack")?,
                sb_player_action: sb("player_action")?,
                sb_use_item_on: sb("use_item_on")?,
                sb_set_command_minecart: sb("set_command_minecart")?,
                sb_set_command_block: sb("set_command_block")?,
                sb_set_jigsaw_block: sb("set_jigsaw_block")?,
                sb_jigsaw_generate: sb("jigsaw_generate")?,
                sb_set_structure_block: sb("set_structure_block")?,
                sb_set_test_block: sb("set_test_block")?,
                sb_test_instance_block_action: sb("test_instance_block_action")?,
                test_instance_block_status: cb("test_instance_block_status")?,
                sb_spectator_action: sb("spectator_action")?,
                sb_custom_click_action: sb("custom_click_action")?,
                sb_bundle_item_selected: sb("bundle_item_selected")?,
                sb_set_creative_mode_slot: sb("set_creative_mode_slot")?,
                sb_pick_item_from_block: sb("pick_item_from_block")?,
                sb_pick_item_from_entity: sb("pick_item_from_entity")?,
                sb_teleport_to_entity: sb("teleport_to_entity")?,
                sb_block_entity_tag_query: sb("block_entity_tag_query")?,
                sb_entity_tag_query: sb("entity_tag_query")?,
                sb_change_difficulty: sb("change_difficulty")?,
                sb_lock_difficulty: sb("lock_difficulty")?,
                sb_ping_request: sb("ping_request")?,
                sb_set_game_rule: sb("set_game_rule")?,
                sb_seen_advancements: sb("seen_advancements")?,
                sb_change_game_mode: sb("change_game_mode")?,
                sb_set_carried_item: sb("set_carried_item")?,
                sb_set_beacon: sb("set_beacon")?,
                container_set_content: cb("container_set_content")?,
                container_set_slot: cb("container_set_slot")?,
                set_player_inventory: cb("set_player_inventory")?,
                container_set_data: cb("container_set_data")?,
                set_experience: cb("set_experience")?,
                sb_container_button_click: sb("container_button_click")?,
                update_recipes: cb("update_recipes")?,
                recipe_book_add: cb("recipe_book_add")?,
                recipe_book_remove: cb("recipe_book_remove")?,
                recipe_book_settings: cb("recipe_book_settings")?,
                place_ghost_recipe: cb("place_ghost_recipe")?,
                set_health: cb("set_health")?,
                respawn: cb("respawn")?,
                damage_event: cb("damage_event")?,
                entity_event: cb("entity_event")?,
                sb_container_click: sb("container_click")?,
                sb_select_trade: sb("select_trade")?,
                sb_rename_item: sb("rename_item")?,
                sb_sign_update: sb("sign_update")?,
                sb_edit_book: sb("edit_book")?,
                sb_container_slot_state_changed: sb("container_slot_state_changed")?,
                sb_attack: sb("attack")?,
                sb_punch: sb("punch")?,
                sb_client_information: sb("client_information")?,
                sb_custom_payload: sb("custom_payload")?,
                custom_payload: cb("custom_payload")?,
                sb_chunk_batch_received: sb("chunk_batch_received")?,
                sb_interact: sb("interact")?,
                hurt_animation: cb("hurt_animation")?,
                animate: cb("animate")?,
                sb_container_close: sb("container_close")?,
                sb_player_input: sb("player_input")?,
                sb_move_vehicle: sb("move_vehicle")?,
                sb_paddle_boat: sb("paddle_boat")?,
                sb_player_abilities: sb("player_abilities")?,
                sb_accept_teleportation: sb("accept_teleportation")?,
                open_screen: cb("open_screen")?,
                mount_screen_open: cb("mount_screen_open")?,
                show_dialog: cb("show_dialog")?,
                player_rotation: cb("player_rotation")?,
                player_look_at: cb("player_look_at")?,
                open_sign_editor: cb("open_sign_editor")?,
                open_book: cb("open_book")?,
                disconnect: cb("disconnect")?,
                container_close: cb("container_close")?,
                sb_client_command: sb("client_command")?,
                sb_player_loaded: sb("player_loaded")?,
                sb_player_command: sb("player_command")?,
                sb_use_item: sb("use_item")?,
                sb_place_recipe: sb("place_recipe")?,
                sb_recipe_book_change_settings: sb("recipe_book_change_settings")?,
                sb_recipe_book_seen_recipe: sb("recipe_book_seen_recipe")?,
                load_gated,
                commands: cb("commands")?,
                block_event: cb("block_event")?,
                sound: cb("sound")?,
                sound_entity: cb("sound_entity")?,
                level_event: cb("level_event")?,
                add_transient_block: cb("add_transient_block")?,
                ticking_state: cb("ticking_state")?,
                ticking_step: cb("ticking_step")?,
                set_time: cb("set_time")?,
                award_stats: cb("award_stats")?,
                update_advancements: cb("update_advancements")?,
                change_difficulty: cb("change_difficulty")?,
                update_mob_effect: cb("update_mob_effect")?,
                update_attributes: cb("update_attributes")?,
                remove_mob_effect: cb("remove_mob_effect")?,
                sb_chat_command: sb("chat_command")?,
                sb_chat_command_signed: sb("chat_command_signed")?,
                set_title_text: cb("set_title_text")?,
                set_subtitle_text: cb("set_subtitle_text")?,
                set_action_bar_text: cb("set_action_bar_text")?,
                set_titles_animation: cb("set_titles_animation")?,
                clear_titles: cb("clear_titles")?,
                cooldown: cb("cooldown")?,
                stop_sound: cb("stop_sound")?,
                set_objective: cb("set_objective")?,
                set_score: cb("set_score")?,
                reset_score: cb("reset_score")?,
                set_display_objective: cb("set_display_objective")?,
                set_player_team: cb("set_player_team")?,
                transfer: cb("transfer")?,
                map_item_data: cb("map_item_data")?,
            },
            login,
            chunk_body: template.encode_body(),
            // Оверворлд берётся из верхних полей `WorldSpec` (совместимость со
            // сборкой), остальные измерения приходят в `dimensions`.
            dims: {
                let mut map = FastMap::default();
                for (dim, spec) in dimensions.iter() {
                    map.insert(
                        *dim,
                        DimState::from_spec(
                            DimSpec {
                                dimension_type: spec.dimension_type,
                                template: spec.template.clone(),
                                terrain: spec.terrain.clone(),
                                trim_idle: spec.trim_idle.clone(),
                                locate_biome: spec.locate_biome.clone(),
                                locate_structure: spec.locate_structure.clone(),
                                structures_at: spec.structures_at.clone(),
                                structures_full_at: spec.structures_full_at.clone(),
                                structure_start_at: spec.structure_start_at.clone(),
                                structure_list: spec.structure_list.clone(),
                                void_platform: spec.void_platform,
                                min_y: spec.min_y,
                                seed: spec.seed,
                            },
                            match *dim {
                                Dimension::Custom(slot) => custom_is_pack(slot),
                                _ => true,
                            },
                        ),
                    );
                }
                map
            },
            dimension_types: {
                let mut types: FastMap<Dimension, i32> = FastMap::default();
                for (dim, spec) in dimensions.iter() {
                    types.insert(*dim, spec.dimension_type);
                }
                types
            },
            active: AtomicU8::new(Dimension::Overworld.slot()),
            dragon_fight: Mutex::new(DragonFight::default()),
            command_storage: Mutex::new(HashMap::new()),
            map_claims: Mutex::new(HashSet::new()),
            raids: Mutex::new(Vec::new()),
            raid_clocks: Mutex::default(),
            raid_omen_pos: Mutex::default(),
            warden_trackers: Mutex::default(),
            siege: Mutex::new(raids::SiegeState::default()),
            patrol: Mutex::new(raids::PatrolState::default()),
            trees,
            dynamic_factory,
            poi_tags,
            structure_names,
            pending_blocks: Mutex::new(FastMap::default()),
            world_edit: Mutex::new(()),
            light_lock: Mutex::new(()),
            light,
            source: std::sync::OnceLock::new(),
            region_load: (0..REGION_SHARDS).map(|_| Mutex::new(())).collect(),
            tick_stopped: std::sync::atomic::AtomicBool::new(false),
            gen_pool: std::sync::OnceLock::new(),
            self_weak: std::sync::OnceLock::new(),
            item_blocks,
            spawn,
            spawn_protection: std::sync::atomic::AtomicI32::new(0),
            player_type,
            next_entity_id: AtomicI32::new(1),
            spawn_frames: Mutex::new(FastMap::default()),
            remove_frames: Mutex::new(FastMap::default()),
            precipitation_mask: std::sync::OnceLock::new(),
            random_ticking: std::sync::OnceLock::new(),
            swallowable: std::sync::OnceLock::new(),
            piglin_loved: std::sync::OnceLock::new(),
            spawn_tables: std::sync::OnceLock::new(),
            portal_states: std::sync::OnceLock::new(),
            travelled: AtomicBool::new(false),
            state_kinds: std::sync::OnceLock::new(),
            mob_cells: std::sync::OnceLock::new(),
            surfaces: std::sync::OnceLock::new(),
            step_cells: std::sync::OnceLock::new(),
            parsers,
            survival,
            hooks: std::sync::OnceLock::new(),
            hooks_dead: AtomicBool::new(false),
            plugin_commands: Mutex::new(Vec::new()),
            plugin_invs: Mutex::new(FastMap::default()),
            next_plugin_inv: std::sync::atomic::AtomicI32::new(1),
            ender_invs: Mutex::new(FastMap::default()),
            player_invs: Mutex::new(FastMap::default()),
            merchants: Mutex::new(FastMap::default()),
            next_merchant: std::sync::atomic::AtomicI32::new(-1000),
            using: Mutex::new(FastMap::default()),
            server_ticks: std::sync::atomic::AtomicU64::new(0),
            ticking: std::sync::atomic::AtomicBool::new(false),
            portal_cooldown: Mutex::new(FastMap::default()),
            item_use_cooldown: Mutex::new(FastMap::default()),
            portal_time: Mutex::new(FastMap::default()),
            nether_entry: Mutex::new(FastMap::default()),
            love_cause: Mutex::new(FastMap::default()),
            seen_credits: Mutex::new(HashSet::new()),
            last_deaths: Mutex::default(),
            listing: Mutex::default(),
            spawn_rules: Mutex::default(),
            bodies: Default::default(),
            shoulders: Mutex::default(),
            open_tops: Mutex::default(),
            selected_tab: Mutex::new(FastMap::default()),
            bukkit_values: Mutex::new(FastMap::default()),
            root_vehicles: Mutex::new(FastMap::default()),
            stats: Mutex::new(FastMap::default()),
            stats_dirty: Mutex::new(FastMap::default()),
            advancement_progress: Mutex::new(FastMap::default()),
            advancement_views: Mutex::new(FastMap::default()),
            level_sounds: Mutex::new(FastMap::default()),
            structure_warm: Arc::default(),
            advancement_rewards: Mutex::new(Vec::new()),
            inventory_seen: Mutex::new(FastMap::default()),
            recipe_books: Mutex::new(FastMap::default()),
            sign_editors: Mutex::new(FastMap::default()),
            won_game: Mutex::new(HashSet::new()),
            players_source: std::sync::OnceLock::new(),
            maps: Mutex::new(maps::MapStore::default()),
            maps_dir: std::sync::OnceLock::new(),
            map_fluids: std::sync::OnceLock::new(),
            player_saves: Mutex::new(FastMap::default()),
            ops: std::sync::OnceLock::new(),
            item_names,
            live: Mutex::new(FastMap::default()),
            live_pending: Mutex::new(FastMap::default()),
            state_cache: Mutex::new(FastMap::default()),
            controls: Mutex::new(FastMap::default()),
            configuration: Default::default(),
            idle: Mutex::new(FastMap::default()),
            idle_from: Instant::now(),
            mob_hits: Mutex::new(FastMap::default()),
            mob_strikes: Mutex::new(FastMap::default()),
            client_loading: Mutex::new(ClientLoading::default()),
            painting_variants,
            shutting_down: AtomicBool::new(false),
            day_time: AtomicI64::new(0),
            clocks: Mutex::default(),
            game_time: AtomicI64::new(0),
            scheduled_functions: Mutex::new(Vec::new()),
            ticks: Mutex::new(chunkwake_metrics::TickStats::new()),
            vars: crate::play::commands::state::ServerVars::ephemeral(),
            weather_levels: Mutex::default(),
            clocks_version: Default::default(),
            net_stats: crate::play::commands::net::NetStats::default(),
            pings: Mutex::new(FastMap::default()),
            proc_stats: Mutex::new(chunkwake_metrics::ProcStats::default()),
            debug_profile: Mutex::new(None),
            work_pending: AtomicBool::new(false),
            profiling: AtomicBool::new(false),
            profile_sink: Mutex::new(None),
            debug_dir: std::path::PathBuf::from("debug"),
            shutdown: AtomicBool::new(false),
            seed: 0,
            motd: String::from("A Chunkwake Server"),
            autosave_ms: std::sync::atomic::AtomicU32::new(0),
            started: Instant::now(),
            compression_threshold,
            spawn_points: Mutex::new(HashMap::new()),
            sleepers: Mutex::new(HashMap::new()),
            default_game_mode: std::sync::atomic::AtomicU8::new(login_game_mode),
            save_requested: AtomicBool::new(false),
            save_hook: Mutex::new(None),
            whitelist_enabled: AtomicBool::new(false),
            allow_flight: AtomicBool::new(false),
            tnt_per_tick: explosions::TNT_PER_TICK.into(),
            empty_pause: super::tick::EmptyPause::default(),
            reload_dir: None,
            world_dir: None,
            scoreboard: Mutex::new(crate::play::commands::scoreboard::Scoreboard::default()),
            own_boards: Mutex::default(),
            teams: Mutex::new(crate::play::commands::team::Board::default()),
            entity_extra: Mutex::new(HashMap::new()),
            entity_tags: Mutex::new(HashMap::new()),
            registry: Mutex::default(),
            data_names: Mutex::default(),
            random_seq: Mutex::new(HashMap::new()),
            boss_bars: Mutex::new(HashMap::new()),
            stopwatches: Mutex::new(HashMap::new()),
            post_effects: Mutex::new(HashMap::new()),
            attribute_version: std::sync::atomic::AtomicU64::new(0),
            prefs: Mutex::default(),
            raw_packets: {
                let mut out = [0; player_prefs::RAW_PACKETS.len()];
                for (slot, name) in out.iter_mut().zip(player_prefs::RAW_PACKETS) {
                    *slot = cb(name)?;
                }
                out
            },
            entity_attributes: Mutex::new(HashMap::new()),
            waypoints: Mutex::new(HashMap::new()),
            locator_packets: Mutex::new(Vec::new()),
            admin_notices: Mutex::new(Vec::new()),
            advancement_chat: Mutex::new(Vec::new()),
            global_sounds: Mutex::new(Vec::new()),
            particle_bodies: Mutex::new(Vec::new()),
            particle_types: Mutex::new(HashMap::new()),
            command_lang: Mutex::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
            level_name: String::new(),
            version_name: String::new(),
            version_protocol: 0,
            effect_kinds,
            sponge,
            view_radius: std::sync::atomic::AtomicI32::new(2),
            hub: Hub {
                codec: FrameCodec {
                    threshold: (compression_threshold >= 0)
                        .then_some(compression_threshold as usize),
                },
                players: Mutex::new(HashMap::new()),
                tx: broadcast::channel(1024).0,
                life: Default::default(),
                visibility: Default::default(),
            },
        })
    }
}
