//! Состояние одного измерения.

use super::*;

/// Раненое сердце скрипуна: сколько тиков ещё стонет и центр защитника.
pub(super) type HeartWound = (i32, [f64; 3]);

/// Симуляция одного измерения: сущности, отложенные тики и блок-сущности,
/// которые тикают. В ванили это поля `ServerLevel` (`entityManager`,
/// `blockTicks`, `fluidTicks`, `blockEntityTickers`), у каждого мира свои.
#[derive(Default)]
pub(crate) struct DimSim {
    /// Предметы на земле по ID сущности.
    pub(super) dropped: Mutex<FastMap<i32, Dropped>>,
    /// Чанки с порталами: только там сущности спрашивают блок под собой.
    pub(super) portal_chunks: Mutex<entity_travel::PortalChunks>,
    /// Частота последней вибрации скалк-сенсора: для компаратора.
    pub(super) bells: Mutex<Vec<bells::Bell>>,
    pub(super) sculk_frequency: Mutex<FastMap<[i32; 3], i32>>,
    /// Сенсоры скалка по секциям (`GameEventListenerRegistry`).
    pub(super) sculk_sections: Mutex<FastMap<[i32; 3], Vec<[i32; 3]>>>,
    /// Вибрации, ожидающие доставки (`game_time + distance`).
    pub(super) vibrations: Mutex<Vec<game_events::PendingVibration>>,
    /// Босс-бары визеров (`WitherBoss.bossEvent`).
    pub(super) wither_bars: Mutex<FastMap<u128, wither::WitherBar>>,
    /// Скалк-крикуны, которые уже кричали: уровень предупреждения последнего
    /// крика (`SculkShriekerBlockEntity.warningLevel`).
    pub(super) shriekers: Mutex<FastMap<[i32; 3], i32>>,
    /// Сломанные посреди крика: место, состояние и уровень.
    pub(super) shriek_replies: Mutex<Vec<([i32; 3], u32, i32)>>,
    /// Индекс предметов по чанкам: `(cx, cz)` → ID предметов в нём.
    ///
    /// Подбор игроком и всасывание воронкой раньше сканировали **все**
    /// предметы мира: O(игроков × предметов) и O(воронок × предметов) за тик.
    /// С индексом ищутся только чанки в радиусе действия.
    pub(super) dropped_by_chunk: Mutex<FastMap<(i32, i32), Vec<i32>>>,
    /// Индекс `dropped_by_chunk` устарел: предмет забрали или он перешёл
    /// в другой чанк. Пересобираем только тогда, а не каждый тик.
    pub(super) drops_dirty: std::sync::atomic::AtomicBool,
    /// Идёт первая половина тика, до сущностей (`ServerLevel.handlingTick`).
    pub(super) handling_tick: AtomicBool,
    /// Сферы опыта.
    pub(super) orbs: Mutex<FastMap<i32, crate::orbs::Orb>>,
    /// Работающие и открытые печи.
    pub(super) furnaces: Mutex<FastMap<[i32; 3], FurnaceEntry>>,
    /// Запас буферов тика предметов (синхронизации, исчезнувшие, слияние):
    /// тик берёт их и возвращает, а не аллоцирует заново.
    pub(super) items_syncs: Mutex<Vec<ItemSync>>,
    pub(super) items_gone: Mutex<Vec<i32>>,
    pub(super) items_merging: Mutex<Vec<i32>>,
    /// Отложенные тики редстоуна (`scheduleTick`): позиция и тик сервера.
    pub(super) redstone_ticks: Mutex<crate::ticks::TickQueue>,
    /// Летящие и воткнутые стрелы по id сущности.
    pub(super) arrows: Mutex<FastMap<i32, crate::arrows::Arrow>>,
    /// Облака оседающих зелий (`AreaEffectCloud`).
    pub(super) clouds: Mutex<FastMap<i32, area_cloud::Cloud>>,
    /// Летящие глаза Края (`EyeOfEnder`) по ID сущности.
    pub(super) eyes: Mutex<FastMap<i32, EnderEye>>,
    /// Зажжённый динамит по порядку появления: лимит за тик отдаёт очередь
    /// старшим.
    pub(super) tnt: Mutex<std::collections::BTreeMap<i32, crate::tnt::Primed>>,
    /// Указатель по клеткам на время взрывов одного тика.
    pub(super) tnt_cells: Mutex<Option<explosions::Cells>>,
    /// Молнии измерения: ID, тик конца вспышки и позиция.
    pub(super) lightning: Mutex<Vec<super::lightning::Bolt>>,
    /// Отложенные тики жидкостей (`FlowingFluid`): место и тик.
    pub(super) fluid_ticks: Mutex<crate::ticks::TickQueue>,
    /// Переключения факелов за последние тики — для перегорания.
    pub(super) torch_toggles: Mutex<FastMap<[i32; 3], Vec<u64>>>,
    /// До какого тика перегоревший факел нельзя зажечь снова (`BURNOUT_COOLDOWN`).
    pub(super) torch_cool: Mutex<FastMap<[i32; 3], u64>>,
    /// Игроки на нажимных плитах: позиция плиты и сколько их.
    pub(super) plates: Mutex<FastMap<[i32; 3], usize>>,
    /// Датчики дневного света: пересчёт раз в 20 тиков.
    pub(super) daylight: Mutex<FastSet<[i32; 3]>>,
    /// Порядок появления воронок и печей: в нём ваниль тикает
    /// блок-сущности. Загруженные с диска стоят первыми и здесь не числятся.
    pub(super) ticker_order: Mutex<(u64, FastMap<[i32; 3], u64>)>,
    /// Печи, которым в этом тике уже дали сходить раньше воронки.
    pub(super) early_furnaces: Mutex<FastSet<[i32; 3]>>,
    /// Первый номер сущности, созданной в фазе сущностей: такие ещё не тикают.
    pub(super) newborn: std::sync::atomic::AtomicI32,
    /// Воронки мира и их пауза в тиках.
    pub(super) hopper_ticks: Mutex<crate::ticks::TickQueue>,
    /// Когда остановились паузы воронок чанков, ушедших из симуляции.
    pub(super) hopper_clock: Mutex<hopper_ticks::HopperClock>,
    /// Воронки без дела и номера правок их чанков на прошлой попытке: пока
    /// вокруг ничего не изменилось, пробовать снова незачем.
    pub(super) idle_hoppers: Mutex<Vec<([i32; 3], [u64; 2])>>,
    /// Блоки, поставленные плагинами с физикой: соседей обновит тик.
    pub(super) deferred_updates: Mutex<Vec<[i32; 3]>>,
    /// Блоки в движении от поршней.
    pub(super) piston_moves: Mutex<Vec<Moving>>,
    /// Поршни, которым пора двигаться (`ServerLevel.blockEvents`).
    pub(super) block_events: Mutex<std::collections::VecDeque<PistonEvent>>,
    /// Выходы компараторов (`OutputSignal`), загружаются из блок-сущности.
    pub(super) comparators: Mutex<FastMap<[i32; 3], i32>>,
    /// Печи из загруженных с диска чанков — подхватит тик.
    pub(super) pending_furnaces: Mutex<Vec<[i32; 3]>>,
    /// Костры с едой: слоты и прогресс.
    pub(super) campfires: Mutex<FastMap<[i32; 3], crate::campfire::Campfire>>,
    /// Костры из загруженных чанков — подхватит тик.
    pub(super) pending_campfires: Mutex<Vec<[i32; 3]>>,
    /// Ульи с пчёлами: сколько каждая сидит внутри.
    pub(super) hives: Mutex<FastMap<[i32; 3], Vec<mobs::hives::Guest>>>,
    /// Ульи, чьих жильцов перечитает тик.
    pub(super) pending_hives: Mutex<Vec<[i32; 3]>>,
    /// Испытательные спавнеры, хранилища и зловещие предметы над игроками.
    pub(super) trials: Mutex<trial_blocks::TrialBlocks>,
    /// Сердца крикинга у игроков (`CreakingHeartBlockEntity`): позиция →
    /// тик следующей попытки (`ticker = 20 + nextInt(5)`).
    pub(super) creaking_hearts: Mutex<FastMap<[i32; 3], i64>>,
    /// Сердца, по защитнику которых ударили: `emitter` и центр крикуна.
    pub(super) creaking_emitters: Mutex<FastMap<[i32; 3], HeartWound>>,
    /// `CreakingHeartBlockEntity.outputSignal`: сигнал компаратору от сердец,
    /// чей защитник жив.
    pub(super) creaking_signals: Mutex<FastMap<[i32; 3], i32>>,
    /// Тик последнего поиска сердец крикинга вокруг игроков.
    pub(super) creaking_scan: Mutex<i64>,
    /// Живые мобы по ID сущности.
    pub(super) mobs: Mutex<FastMap<i32, mobs::MobEntry>>,
    /// Деревня для целей железных големов.
    pub(super) golem_watch: Mutex<mobs::golem_watch::Watch>,
    /// Лодки и плоты по ID сущности.
    pub(super) boats: Mutex<FastMap<i32, boats::Boat>>,
    /// Узлы поводков на заборах (`LeashFenceKnotEntity`).
    pub(super) knots: Mutex<FastMap<i32, leashes::Knot>>,
    /// Поплавки рыбалки (`FishingHook`).
    pub(super) fish: Mutex<FastMap<i32, fishing::Bobber>>,
    /// Жители (`Villager`) по ID сущности.
    pub(super) villagers: Mutex<FastMap<i32, villagers::Villager>>,
    /// Загруженные из `entities/*.mca` жители до первого тика.
    pub(super) villagers_loaded: Mutex<Vec<villagers::Villager>>,
    /// Вагонетки по ID сущности.
    pub(super) minecarts: Mutex<FastMap<i32, minecarts::MinecartEntry>>,
    /// Пассажиры вагонеток из NBT: (id вагонетки, UUID), пока сущность не загружена.
    pub(super) pending_riders: Mutex<Vec<(i32, Uuid)>>,
    /// (транспорт, седок) из NBT, которых ещё предстоит посадить: обоих ждёт
    /// [`PlayPlan::seat_saved`].
    pub(super) pending_rides: Mutex<Vec<(Uuid, Uuid)>>,
    /// Седоки транспорта без своих мест (`/ride` на дисплей или стойку).
    pub(super) loose_rides: Mutex<Vec<mounting::LooseRide>>,
    /// Рамки для предметов по ID сущности.
    pub(super) item_frames: Mutex<FastMap<i32, item_frames::ItemFrame>>,
    /// Картины (`Painting`).
    pub(super) paintings: Mutex<FastMap<i32, paintings::Painting>>,
    /// Стойки для брони (`ArmorStand`).
    pub(super) armor_stands: Mutex<FastMap<i32, armor_stands::ArmorStand>>,
    /// Падающие блоки (`FallingBlockEntity`).
    pub(super) falling_blocks: Mutex<FastMap<i32, falling::FallingBlock>>,
    /// Статические display/interaction-сущности.
    pub(super) displays: Mutex<FastMap<i32, display::DisplayEntity>>,
    /// Маркеры, подушки и спавнеры предмета.
    pub(super) props: Mutex<FastMap<i32, props::Prop>>,
    /// Маяки (`BeaconBlockEntity`).
    pub(super) beacons: Mutex<FastMap<[i32; 3], beacons::Beacon>>,
    /// Маяки в загруженных чанках, ещё не разобранные тиком.
    pub(super) pending_beacons: Mutex<Vec<[i32; 3]>>,
    /// Проводники (`ConduitBlockEntity`).
    pub(super) conduits: Mutex<FastMap<[i32; 3], conduits::Conduit>>,
    /// Проводники в загруженных чанках, ещё не разобранные тиком.
    pub(super) pending_conduits: Mutex<Vec<[i32; 3]>>,
    /// Играющие проигрыватели (`JukeboxSongPlayer`).
    pub(super) jukeboxes: Mutex<FastMap<[i32; 3], jukebox::Playing>>,
    /// Проигрыватели под сундуком (`playlist_mode`).
    pub(super) playlists: Mutex<std::collections::HashSet<[i32; 3]>>,
    /// Проигрыватели с диска, ещё не разобранные тиком.
    pub(super) pending_jukeboxes: Mutex<Vec<[i32; 3]>>,
    /// Крафтеры в `crafting=true`: сколько тиков осталось.
    pub(super) crafters: Mutex<FastMap<[i32; 3], i32>>,
    /// Чанки, уже заселённые мобами при генерации (или прочитанные из `entities/`).
    pub(super) populated: Mutex<FastSet<(i32, i32)>>,
    /// Прочитанные с диска мобы: тик заберёт их в `mobs` (регион может читаться из самого тика).
    pub(super) mobs_loaded: Mutex<Vec<mobs::LoadedMob>>,
    /// Сущности из генерации (шаблоны структур и `postProcess` кусков):
    /// сырой NBT, тик создаст их как `EntitySpawnReason.STRUCTURE`.
    pub(super) structure_entities: Mutex<Vec<Compound>>,
    /// Чанки `entities/`, где по последней записи были мобы.
    pub(super) entity_written: Mutex<FastSet<(i32, i32)>>,
    /// Новые заселённые чанки, ещё не записанные.
    pub(super) entity_new: Mutex<FastSet<(i32, i32)>>,
    /// Мобы снятых столбцов: NBT ждёт тот же проход, что `unsaved_entities`,
    /// в `mobs` их уже нет. Чанк при повторном чтении забирает записи обратно.
    pub(super) parked_mobs: Mutex<FastMap<(i32, i32), Vec<Compound>>>,
    /// Прочитанные чанки, чьи сущности ещё ждут в `parked_mobs`: читать чанк
    /// могут под замками сущностей, поэтому в мир их впускает тик.
    pub(super) arrived: Mutex<Vec<(i32, i32)>>,
    /// Кто смотрит сундук или бочку: крышка открыта, пока список не пуст.
    pub(super) open_blocks: Mutex<FastMap<[i32; 3], Vec<Uuid>>>,
    /// Ревизия содержимого контейнера: открытые окна догоняют её тиком.
    pub(super) container_revisions: Mutex<FastMap<[i32; 3], u64>>,
    /// Эндер-сундуки, открытые через API `EnderChest.open()`.
    pub(super) ender_open: Mutex<FastSet<[i32; 3]>>,
    /// Состав, для которого посчитан `simulated`: радиус и чанки игроков.
    /// Пока он тот же, набор не пересобирается.
    pub(super) simulated_key: Mutex<Option<SimulatedKey>>,
    /// Чанки, которые тикают всегда (`/forceload`).
    pub(super) forced: Mutex<FastSet<(i32, i32)>>,
    /// Очередь подгрузки с диска: команда только ставит тикет, тик забирает
    /// пачку (`ServerChunkCache` не читает регион внутри команды).
    pub(super) force_queue: Mutex<std::collections::VecDeque<(i32, i32)>>,
    /// Площадки `/test` без функции: угол, оставшиеся тики, тики подготовки.
    /// Команда отвечает сразу, итог смотрит [`PlayPlan::tick_game_tests`].
    pub(super) game_tests: Mutex<Vec<([i32; 3], i32, i32)>>,
    /// Ключ последнего итога (`commands.test.summary` или `.failed`).
    pub(super) game_test_report: Mutex<Option<String>>,
}

/// Состояние одного измерения: всё, что раньше было общим на мир.
///
/// В ванили это поля `ServerLevel` — чанки, шаблон, границы по Y, источник
/// чанков. Индексы (`edited`, `saved`, `dirty`, `pois`, кадры) тоже живут
/// здесь: позиция блока без измерения теперь не адресует ничего.
pub(crate) struct DimState {
    /// Чанк генератора этого измерения.
    pub(super) template: ChunkColumn,
    /// Нормальный мир: сгенерировать недостающий чанк. Плоский — `None`.
    pub(super) terrain: Option<TerrainFn>,
    /// Генератор динамического мира поверх базового (`WorldCreator.seed`).
    ///
    /// `RwLock`, потому что генератор ставится и снимается во время работы, а
    /// не только при сборке плана. Замок берётся лишь при генерации чанка;
    /// горячий путь чтения блока смотрит на `gen_override`.
    pub(super) custom_gen: std::sync::RwLock<Option<DynamicGen>>,
    /// У динамического мира есть свой генератор (`custom_gen`): атомарный
    /// быстрый ответ для `block_in`, без чтения `custom_gen`.
    pub(super) gen_override: std::sync::atomic::AtomicBool,
    pub(super) trim_idle: Option<TerrainTrimFn>,
    /// `/locate biome` в этом измерении.
    pub(super) locate_biome: Option<LocateFn>,
    /// `/locate structure` в этом измерении.
    pub(super) locate_structure: Option<LocateFn>,
    /// Структуры, в которые попадает точка (для `location.structures`).
    pub(super) structures_at: Option<StructuresAtFn>,
    /// То же по рамке всего старта (`spawn_overrides` `bounding_box: full`).
    pub(super) structures_full_at: Option<StructuresAtFn>,
    /// Старт структуры в точке: `ExplorationMapFunction.claimStructureAt`.
    pub(super) structure_start_at: Option<StructureStartAtFn>,
    pub(super) structure_list: Option<StructureListFn>,
    /// Плоский `the_void`: камень и булыжник платформы.
    pub(super) void_platform: Option<(u32, u32)>,
    pub(super) min_y: i32,
    /// Сид измерения для `World.getSeed`; у динамического мира — свой.
    pub(super) seed: std::sync::atomic::AtomicI64,
    /// Изменённые столбцы и номер их правки.
    pub(super) edited: std::sync::RwLock<Columns>,
    /// Номер правки, записанный на диск.
    pub(super) saved: Mutex<FastMap<(i32, i32), u64>>,
    /// Столбцы, чья правка выросла после последней записи.
    pub(super) dirty: Mutex<FastSet<(i32, i32)>>,
    /// Точки интереса загруженных чанков.
    pub(super) pois: Mutex<FastMap<(i32, i32), Vec<Poi>>>,
    /// Занятые точки интереса: точка → id жителей (`PoiManager`-tickets).
    /// У колокола до 32 владельцев (`PoiType.maxTickets`), у кроватей и
    /// рабочих мест — один.
    pub(super) poi_claims: Mutex<FastMap<[i32; 3], Vec<i32>>>,
    /// Открытые регионы: какие их чанки лежат на диске и ещё не прочитаны.
    /// Выгрузка возвращает чанк сюда, следующее обращение читает его заново.
    pub(super) disk: Mutex<FastMap<(i32, i32), RegionBits>>,
    /// Чанки, которые сейчас читает другой поток.
    pub(super) reading: Mutex<FastSet<(i32, i32)>>,
    pub(super) read_done: std::sync::Condvar,
    /// Растёт при каждой выгрузке: сбрасывает кэш чанка в потоках.
    pub(super) region_epoch: std::sync::atomic::AtomicU64,
    /// Кадры `level_chunk_with_light`, уже сжатые.
    pub(super) chunk_frames: Mutex<FastMap<(i32, i32), Frame>>,
    /// Чанки, о загрузке которых плагины уже знают (`ChunkLoadEvent`).
    pub(super) announced: Mutex<FastSet<(i32, i32)>>,
    /// Правки плагинов, чей свет ещё не разлит ([`PlayPlan::flush_light`]):
    /// как у Paper, свет догоняет блоки пачкой, а не по заливке на блок.
    pub(super) pending_light: Mutex<Vec<[i32; 3]>>,
    /// В [`Self::pending_light`] есть работа: проверка без замка.
    pub(super) light_waiting: std::sync::atomic::AtomicBool,
    /// Сущности (не игроки) после тика мира: по ним сессии решают, кого
    /// заспавнить и кого убрать (`ChunkMap.TrackedEntity`).
    pub(super) tracked: Mutex<Arc<tracking::Snapshot>>,
    /// Столбцы, чей свет сейчас считает `light_ring` по снимку. Из `edited`
    /// они не пропадают: блоки читаются и правятся без ожидания, а вот свет
    /// правок ждёт в `pending_light`, пока волна не запишет свой, и выгрузка
    /// такой чанк не трогает.
    pub(super) lent: Mutex<FastSet<(i32, i32)>>,
    /// Идёт ли сейчас волна света — быстрый отказ без замка.
    pub(super) lending: std::sync::atomic::AtomicBool,
    /// Чанки, которые сейчас генерирует какой-то поток (`generate_chunk`),
    /// и сигнал об их вставке в мир.
    pub(super) generating: Mutex<FastSet<(i32, i32)>>,
    pub(super) generated: std::sync::Condvar,
    /// Чанки, которые тикают (симуляция рядом с игроками этого измерения).
    pub(super) simulated: Mutex<Arc<FastSet<(i32, i32)>>>,
    /// Чанки, где тикают блоки, но не сущности: кольцо вокруг `simulated`
    /// (`FullChunkStatus.BLOCK_TICKING`, уровень 32). У ванили тикет
    /// `ENTITY_TICKING` (уровень 31) поднимает соседей до 32, поэтому поршни,
    /// observer'ы и redstone на границе симуляции продолжают работать.
    pub(super) block_ticking: Mutex<Arc<FastSet<(i32, i32)>>>,
    /// Динамический мир создан (`WorldCreator`). Предвыделенные слоты
    /// выключены, пока плагин не создаст мир с этим именем.
    pub(super) enabled: std::sync::atomic::AtomicBool,
    /// Сущности и тики этого измерения.
    pub(super) sim: DimSim,
    /// `PhantomSpawner.nextTick`: тики до следующей попытки спавна фантомов.
    pub(super) phantom_next_tick: std::sync::atomic::AtomicI32,
    /// `World.setViewDistance` и `setSimulationDistance`; 0 — из настроек.
    pub(super) distances: [std::sync::atomic::AtomicI32; 2],
    /// Сложность мира плюс один (`PaperLevelOverrides`): у каждого мира своя;
    /// 0 — не меняли, действует `server.properties`.
    pub(super) difficulty: std::sync::atomic::AtomicU8,
    /// Правила, выставленные плагином (`World`).
    pub(super) api_rules: api_blocks::ApiRules,
}

#[chunkwake_units::own_unit]
impl DimState {
    pub(super) fn from_spec(spec: DimSpec, enabled: bool) -> Self {
        Self {
            template: spec.template,
            terrain: spec.terrain,
            custom_gen: std::sync::RwLock::new(None),
            gen_override: std::sync::atomic::AtomicBool::new(false),
            trim_idle: spec.trim_idle,
            locate_biome: spec.locate_biome,
            locate_structure: spec.locate_structure,
            structures_at: spec.structures_at,
            structures_full_at: spec.structures_full_at,
            structure_start_at: spec.structure_start_at,
            structure_list: spec.structure_list,
            void_platform: spec.void_platform,
            min_y: spec.min_y,
            seed: std::sync::atomic::AtomicI64::new(spec.seed),
            edited: std::sync::RwLock::new(Columns::default()),
            saved: Mutex::new(FastMap::default()),
            dirty: Mutex::new(FastSet::default()),
            pois: Mutex::new(FastMap::default()),
            poi_claims: Mutex::new(FastMap::default()),
            disk: Mutex::new(FastMap::default()),
            reading: Mutex::new(FastSet::default()),
            read_done: std::sync::Condvar::new(),
            region_epoch: std::sync::atomic::AtomicU64::new(0),
            chunk_frames: Mutex::new(FastMap::default()),
            announced: Mutex::default(),
            pending_light: Mutex::default(),
            light_waiting: std::sync::atomic::AtomicBool::new(false),
            tracked: Mutex::default(),
            lent: Mutex::new(FastSet::default()),
            lending: std::sync::atomic::AtomicBool::new(false),
            generating: Mutex::new(FastSet::default()),
            generated: std::sync::Condvar::new(),
            phantom_next_tick: std::sync::atomic::AtomicI32::new(0),
            distances: Default::default(),
            difficulty: Default::default(),
            api_rules: Default::default(),
            simulated: Mutex::new(Arc::new(FastSet::default())),
            block_ticking: Mutex::new(Arc::new(FastSet::default())),
            enabled: std::sync::atomic::AtomicBool::new(enabled),
            sim: DimSim::default(),
        }
    }

    /// Очистить предвыделенный слот перед выдачей плагину (`WorldCreator`).
    pub(super) fn reset_custom(&self) {
        self.clear_generator();
        self.clear_custom_state();
        self.difficulty
            .store(0, std::sync::atomic::Ordering::Relaxed);
        self.enabled
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Выгрузить динамический мир: имя слота освобождается, состояние чистится.
    pub(super) fn disable_custom(&self) {
        self.clear_generator();
        self.clear_custom_state();
        self.enabled
            .store(false, std::sync::atomic::Ordering::Release);
    }

    /// Поставить генератор динамического мира (`create_world`).
    pub(super) fn install_generator(&self, generator: DynamicGen) {
        self.seed
            .store(generator.seed, std::sync::atomic::Ordering::Relaxed);
        *self.custom_gen.write().unwrap() = Some(generator);
        // Публикуем генератор только после записи: читатель не увидит флаг
        // без готового `custom_gen`.
        self.gen_override
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Снять генератор динамического мира: `unload_world` и повторное создание.
    pub(super) fn clear_generator(&self) {
        // Сначала снимаем флаг: новые читатели пойдут по базовому генератору,
        // затем забираем `Arc` — последние держатели доживают в своих задачах.
        self.gen_override
            .store(false, std::sync::atomic::Ordering::Release);
        let old = self.custom_gen.write().unwrap().take();
        drop(old);
    }

    pub(super) fn set_seed(&self, seed: i64) {
        self.seed.store(seed, std::sync::atomic::Ordering::Relaxed);
    }

    /// Генератор столбца с учётом `WorldCreator.seed`.
    pub(super) fn terrain_fn(&self) -> Option<TerrainFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.terrain.clone();
        }
        self.terrain.clone()
    }

    /// `/locate biome` с учётом `WorldCreator.seed`.
    pub(super) fn locate_biome_fn(&self) -> Option<LocateFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.locate_biome.clone();
        }
        self.locate_biome.clone()
    }

    /// `/locate structure` с учётом `WorldCreator.seed`.
    pub(super) fn locate_structure_fn(&self) -> Option<LocateFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.locate_structure.clone();
        }
        self.locate_structure.clone()
    }

    /// `StructureManager.getStructureAt` с учётом `WorldCreator.seed`.
    pub(super) fn structures_at_fn(&self) -> Option<StructuresAtFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.structures_at.clone();
        }
        self.structures_at.clone()
    }

    /// `StructureManager.getAllStructuresAt` по рамке старта — для
    /// `spawn_overrides` с `bounding_box: full`.
    pub(super) fn structures_full_at_fn(&self) -> Option<StructuresAtFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.structures_full_at.clone();
        }
        self.structures_full_at.clone()
    }

    /// `StructureManager.getStructureAt` + `addReference`: старт структуры,
    /// в рамку куска которой попадает точка.
    pub(super) fn structure_start_at_fn(&self) -> Option<StructureStartAtFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.structure_start_at.clone();
        }
        self.structure_start_at.clone()
    }

    /// Список структур чанка с учётом `WorldCreator.seed`.
    pub(super) fn structure_list_fn(&self) -> Option<StructureListFn> {
        if self.gen_override.load(std::sync::atomic::Ordering::Acquire)
            && let Some(generator) = self.custom_gen.read().unwrap().as_ref()
        {
            return generator.structure_list.clone();
        }
        self.structure_list.clone()
    }

    /// Есть ли у измерения генерация (для `block_in`): без замка в hot path.
    pub(super) fn has_terrain(&self) -> bool {
        self.gen_override.load(std::sync::atomic::Ordering::Acquire) || self.terrain.is_some()
    }

    /// Почистить кэши генератора, если он простаивает (см. `trim_idle_generators`).
    pub(super) fn trim_idle_generator(&self) {
        let custom = if self.gen_override.load(std::sync::atomic::Ordering::Acquire) {
            self.custom_gen
                .read()
                .unwrap()
                .as_ref()
                .and_then(|generator| generator.trim_idle.clone())
        } else {
            None
        };
        if let Some(trim) = custom.or_else(|| self.trim_idle.clone()) {
            trim();
        }
    }

    /// Загруженные чанки без своего столбца: в плоском мире он появляется
    /// только с первой правкой.
    pub(super) fn unstored_chunks(&self) -> FastSet<(i32, i32)> {
        // Набор симуляции целиком лежит в `block_ticking`.
        let ticking = self.block_ticking.lock().unwrap().clone();
        let mut out: FastSet<(i32, i32)> = FastSet::default();
        out.extend(self.chunk_frames.lock().unwrap().keys().copied());
        out.extend(ticking.iter().copied());
        out.extend(self.simulated.lock().unwrap().iter().copied());
        out.remove(&simulation::NOWHERE);
        let world = self.edited.read().unwrap();
        out.retain(|c| !world.contains_key(c));
        out
    }

    pub(super) fn loaded_chunk_count(&self) -> usize {
        let more = self.unstored_chunks().len();
        more + self.edited.read().unwrap().len()
    }

    /// Сущности этих чанков пора впустить ([`PlayPlan::admit_arrived`]).
    pub(super) fn arrive(&self, chunks: &[(i32, i32)]) {
        let parked = self.sim.parked_mobs.lock().unwrap();
        let mut here = chunks.iter().filter(|p| parked.contains_key(p)).peekable();
        if here.peek().is_some() {
            self.sim.arrived.lock().unwrap().extend(here);
        }
    }

    /// Чанк ещё лежит на диске непрочитанным. `None` — регион не открывали.
    pub(super) fn unread(&self, pos: (i32, i32)) -> Option<bool> {
        let disk = self.disk.lock().unwrap();
        disk.get(&(pos.0 >> 5, pos.1 >> 5))
            .map(|bits| has_chunk(bits, pos))
    }

    pub(super) fn clear_custom_state(&self) {
        self.edited.write().unwrap().clear();
        self.saved.lock().unwrap().clear();
        self.dirty.lock().unwrap().clear();
        self.pois.lock().unwrap().clear();
        self.poi_claims.lock().unwrap().clear();
        self.disk.lock().unwrap().clear();
        self.chunk_frames.lock().unwrap().clear();
        self.lent.lock().unwrap().clear();
        self.generating.lock().unwrap().clear();
        *self.simulated.lock().unwrap() = Arc::new(FastSet::default());
        *self.block_ticking.lock().unwrap() = Arc::new(FastSet::default());
    }
}

#[chunkwake_units::own_unit]
impl DimSim {
    /// Есть ли в мире работа для тика.
    pub(super) fn busy(&self) -> bool {
        !self.forced.lock().unwrap().is_empty()
            || !self.mobs.lock().unwrap().is_empty()
            || !self.minecarts.lock().unwrap().is_empty()
            || self
                .armor_stands
                .lock()
                .unwrap()
                .values()
                .any(|st| !st.at_rest())
            || !self.mobs_loaded.lock().unwrap().is_empty()
            || !self.structure_entities.lock().unwrap().is_empty()
            || !self.falling_blocks.lock().unwrap().is_empty()
            || !self.displays.lock().unwrap().is_empty()
            || !self.knots.lock().unwrap().is_empty()
            || self.props.lock().unwrap().values().any(|p| !p.is_marker())
            || !self.dropped.lock().unwrap().is_empty()
            || !self.arrows.lock().unwrap().is_empty()
            || !self.clouds.lock().unwrap().is_empty()
            || !self.eyes.lock().unwrap().is_empty()
            || !self.tnt.lock().unwrap().is_empty()
            || !self.lightning.lock().unwrap().is_empty()
            || !self.orbs.lock().unwrap().is_empty()
            || !self.furnaces.lock().unwrap().is_empty()
            || !self.pending_furnaces.lock().unwrap().is_empty()
            || !self.campfires.lock().unwrap().is_empty()
            || !self.pending_campfires.lock().unwrap().is_empty()
            || !self.hives.lock().unwrap().is_empty()
            || !self.pending_hives.lock().unwrap().is_empty()
            || !self.jukeboxes.lock().unwrap().is_empty()
            || !self.pending_jukeboxes.lock().unwrap().is_empty()
            || !self.playlists.lock().unwrap().is_empty()
            || !self.crafters.lock().unwrap().is_empty()
            || !self.trials.lock().unwrap().is_empty()
            || !self.hopper_ticks.lock().unwrap().is_empty()
            || !self.idle_hoppers.lock().unwrap().is_empty()
            || !self.redstone_ticks.lock().unwrap().is_empty()
            || !self.fluid_ticks.lock().unwrap().is_empty()
            || !self.deferred_updates.lock().unwrap().is_empty()
            || !self.piston_moves.lock().unwrap().is_empty()
            || !self.block_events.lock().unwrap().is_empty()
            || !self.plates.lock().unwrap().is_empty()
            || !self.torch_toggles.lock().unwrap().is_empty()
            || !self.game_tests.lock().unwrap().is_empty()
    }
}
