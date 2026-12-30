# Динамические миры (`WorldCreator` / Multiverse)

`Bukkit.createWorld(WorldCreator)` и `Multiverse-Core` теперь могут создать
новый мир на Chunkwake. Раньше `CraftServer.createWorld` уходил в
`ChunkwakeServer.createWorld`, которого не было, и возвращал `null`
(`WORLD_CREATOR_FAILED` у Multiverse).

## Как работает

- В `PlayPlan` предвыделены `CUSTOM_SLOTS` (48: 32 обычных, 8 Незера,
  8 Края) измерений `Dimension::Custom(3..)`. Они не тикают и не попадают в `Bukkit.getWorlds`,
  пока плагин не создаст мир.
- `createworld <name> [seed]` в Rust занимает свободный слот, очищает
  `DimState`, регистрирует ключ `minecraft:<name>` и возвращает его.
  Одноаргументный `createworld <name>` (старый формат) тоже принимается.
- Java `ChunkwakeServer.createWorld` передаёт `WorldCreator.seed()`. Если сид
  `null`, Rust выводит стабильный сид из имени мира (FNV-1a): после
  перезапуска и повторного создания мир получает тот же рельеф.
- Для шумового базового мира `createWorld` лениво собирает отдельный
  `chunkwake_worldgen::pipeline::Overworld` с тем же `noise_settings` и
  биомным источником, что у оверворлда, но со своим сидом. Генератор ставится
  в `DimState` и отвечает за чанки, `/locate biome` и `/locate structure`.
  Предвыделенные слоты не держат копий генератора: он
  строится только при создании мира.
- Java `ChunkwakeServer.createWorld` создаёт каталог
  `world/dimensions/minecraft/<name>`, сбрасывает кэш `worlds` и отдаёт
  `WorldImpl`; `WorldCreator.createWorld()` возвращает обычный `World`.
- `Bukkit.unloadWorld`/`Multiverse` unload вызывают `unloadworld`, который
  гасит слот, освобождает имя и отпускает генератор (`DynamicGen`).
- После создания динамического мира Java шлёт Paper-события `WorldInitEvent`
  и `WorldLoadEvent` (в потоке плагина, вызвавшего `createWorld`). Перед
  выгрузкой шлётся отменяемый `WorldUnloadEvent`: при отмене
  `Bukkit.unloadWorld` возвращает `false`, мир остаётся загруженным, Rust
  `unloadworld` не вызывается. Это нужно Multiverse: по событию он обновляет
  свой `WorldStore`, и последующий `deleteWorld` не падает с `REMOVE_FAILED`.
  Ошибки слушателей логируются, выгрузка/создание продолжаются.
- Динамический мир использует шаблон/тип мира базового уровня (для
  flat-сервера — flat, для обычного — шумовой оверворлд с тем же
  `generator-settings`), но свой сид. Это независимый `DimState`: блоки,
  чанки и правки не пересекаются с оверворлдом. Сохранённые чанки с диска
  по-прежнему важнее генерации.
- `World.getSeed()` и `/seed` в динамическом мире возвращают его сид.

## Проверка

`BehaviorProbe` (локальный, не входит в репозиторий) на Paper и Chunkwake:

```text
Paper:
BEHAVIOR worldedit placed=16 verified=16
BEHAVIOR multiverse created=true loaded=true normal=true deleted=true

Chunkwake:
BEHAVIOR worldedit placed=16 verified=16
BEHAVIOR bukkit-world created=true
BEHAVIOR worldinfo name=behaviorprobe key=minecraft:behaviorprobe
BEHAVIOR dynamic-edit verified=16 isolated=true
BEHAVIOR multiverse created=true loaded=true normal=true deleted=true delete-reason=ok
BEHAVIOR after-delete world=null
```

`dynamic-edit isolated=true` — WorldEdit-правка в новом мире не изменила
оверворлд.

Финальный прогон с `WorldCreator.seed()` и событиями жизненного цикла
(чистый стенд, релизный бинарь 25.11.2026):

```text
BEHAVIOR seed a=12345 b=54321 surface-a=0@WATER,0@CLAY,0@DIORITE, surface-b=0@DEEPSLATE,0@DEEPSLATE,0@DEEPSLATE, independent=true
BEHAVIOR unload=true
BEHAVIOR multiverse created=true reason=ok loaded=true normal=true deleted=true delete-reason=ok
BEHAVIOR after-delete world=null
```

`independent=true` — два мира с разными сидами дали разный рельеф;
`World.getSeed()` вернул 12345 и 54321. `WorldUnloadEvent` теперь доходит до
Multiverse, поэтому ручная выгрузка перед `deleteWorld` больше не оставляет
`REMOVE_FAILED`.

Persistence (отдельный прогон, один и тот же стенд):

```text
BEHAVIOR persist mode=write edited=16
BEHAVIOR persist mode=check block=STONE
```

Чанки пишутся в `world/dimensions/minecraft/<name>/region` и читаются обратно
при загрузке чанка (`getChunkAt`/`loadchunk`). `getBlockAt` в динамическом
мире сам подгружает сохранённый чанк (`WorldImpl.ensureChunk`): прогон
`mode=check` без `getChunkAt` вернул `block=STONE`.

Флаги `ChunkGenerator` и наложение базовой декорации/структур (локальный плагин
`OverlayProbe`, не входит в репозиторий; seed 12345, хижина ведьмы):

```text
OVERLAY_PROBE overlay_ok= True mobs_on_any= True mobs_off_none= True tile_ok= True buffer_ok= True biome_ok= True be_ok= True
OVERLAY_PROBE True
```

`overlay_ok` — `swamp_hut` даёт ведьму и кота при
`shouldGenerateDecorations/Structures = true` и не даёт их при
`shouldGenerateStructures = false`; `mobs_on_any` / `mobs_off_none` —
начальные мобы появляются при `shouldGenerateMobs = true` и отсутствуют при
`false` (7×7 forceload-чанков); `tile_ok` — `LimitedRegion.getTileEntities()`
популятора видит сундуки/табличку из генератора и поставленный популятором
сундук (и не видит камень); `buffer_ok` — `getBuffer() == 16`, чтение
блоков/высоты/блок-сущности и запись в соседние чанки 3×3, причём запись
популятора центра видна в итоговом соседнем чанке; `biome_ok` —
`LimitedRegion.setBiome`/`getBiome` меняют клетки 4×4×4 центра и соседнего
чанка, значения доезжают до Rust и проверяются `execute if biome` (`desert`,
`jungle`, неизменённый `plains`); `be_ok` — поставленные популятором печь,
варочная стойка, воронка, лектерн, полка, улей, спавнер и крафтер отвечают
`data get block` с игровыми данными по умолчанию (`cooking_time_spent`,
`Paper.CookSpeedMultiplier`, `Items:[]`, `total_brew_time`, `total_fuel`,
`TransferCooldown:-1`, пустой лектерн, `align_items_to_bottom:0b`, `bees:[]`/
`Bukkit.MaxEntities:3`, `Delay:20s`/`SpawnPotentials:[]`,
`crafting_ticks_remaining:0`). Юнит-тесты —
`plugin_overlay_respects_decoration_and_structure_flags`,
`plugin_overlay_keeps_structure_container_data`,
`BlockBootstrapTest.blockEntitiesCoverPopulatorAndVanillaBlocks`,
`PopulatorRegionTest.bufferCoversThreeByThreeChunksAndTileEntities` и
`PopulatorRegionTest.biomeCellsRoundTripAndInitFromProvider`.
`GeneratorProbe` (`gen_be_probe.py`) проверяет те же поля у современного и
legacy-генератора/популятора до и после перезапуска (NBT переживает
сохранение региона).

## Ограничения

- Сид задаётся `WorldCreator.seed()`; без него выводится стабильный FNV-1a
  из имени. У каждого динамического мира свои чанки, генератор и `DimState`.
- `WorldCreator.environment()` выбирает измерение (`NORMAL`, `NETHER`,
  `THE_END`): у мира свои `dimension_type`, шаблон, `min_y`, sea level и
  coordinate scale. `WorldCreator.type()` поддерживает `FLAT`,
  `LARGE_BIOMES`, `AMPLIFIED` и `SINGLE_BIOME_SURFACE`;
  `generatorSettings` задаёт JSON слоёв flat-мира или `noise_settings`.
- Кастомный `ChunkGenerator` (`WorldCreator.generator()`) применяется:
  Rust синхронно зовёт Java-генератор из потока генерации чанка
  (`Bridge.EVENT_CHUNK_GENERATOR`, ответ Base64 `[флаги][состояния u16 BE]
  [биомы u16 BE]`). `generateNoise/Surface/Bedrock/Caves` зовутся всегда и с
  теми же сидами, что в `CustomChunkGenerator`; `shouldGenerateNoise/Surface/
  Caves` в Paper включают под ними ванильную стадию — её ядро пока не
  подкладывает. Есть legacy `generateChunkData` с `BiomeGrid`,
  `getDefaultBiomeProvider` и `WorldCreator.biomeProvider()`. Флаги
  `shouldGenerateDecorations/Mobs/Structures` спрашиваются у генератора один
  раз на чанк с тем же сидом/`Random`, что в Paper, кэшируются и едут в
  младших битах ответа; `flags <ключ> <cx> <cz>` отдаёт их без генерации
  чанка. При `shouldGenerateDecorations = true` базовые украшения и куски
  структур накладываются (украшения — по биомам плагина, структуры — по
  базовым биомам и сиду мира) на рельеф плагина:
  `Overworld::plugin_chunk` держит отдельную область декорации 5×5/3×3,
  `shouldGenerateStructures = false` запрещает старты структур в чанке, а
  структуры/их сущности и блок-сущности с `LootTable`/`LootTableSeed`,
  готовыми `Items` и `SpawnData` переносятся в столбец плагина (блок-сущности
  по умолчанию не затирают их). При
  `shouldGenerateMobs = false` начальное заселение чанка мобами
  (`NaturalSpawner.spawnMobsForChunkGeneration`) пропускается. Если генератор
  не ответил или упал, чанк собирает базовый генератор мира.
  `getDefaultPopulators(World)` поддерживаются: после фаз генератора
  вызываются современные `BlockPopulator.populate(WorldInfo, Random, cx, cz,
  LimitedRegion)` и legacy `populate(World, Random, Chunk)` (выбор по
  переопределённому методу). `LimitedRegion` имеет буфер 16 и покрывает 3×3
  чанка вокруг центрального: `getBuffer()`, `isInRegion`, `getBlockData`/
  `getType`/`getBlockState`, `setType`/`setBlockData`/`setBlockState`,
  `getHighestBlockYAt`, `getBlockAt`, `getTileEntities`, `getBiome` и
  `setBiome` читают и пишут соседние чанки. Биомы хранятся в кэше чанка по
  клеткам 4×4×4 (инициализируются из `BiomeProvider` или legacy
  `BiomeGrid`), `setBiome` меняет нужную клетку (без провайдера остальные
  клетки — `plains`), а `encode` пишет итоговую сетку в ответ генератора
  вместе с флагами и состояниями. `ChunkGeneratorHost` держит для мира
  JVM-кэш базовых столбцов и отметок популяторов (до 256 чанков) и перед
  отдачей чанка запускает популяторы его самого и 8 соседей, поэтому записи
  популятора и биомы в соседние чанки не теряются и видны при последующей
  генерации этих чанков. Legacy `Chunk` по-прежнему проецирует центральный
  чанк (`getTileEntities` только его). `scheduleBlockUpdate` и
  `scheduleFluidUpdate` — бездействуют. После генератора и
  популяторов для блоков с `block_entity_type` создаются блок-сущности по
  умолчанию (`generated_block_entity`) с полями `saveAdditional` Paper 26.3:
  контейнеры (включая печь/плавильню/коптильню, варочную стойку, воронку,
  крафтер, полку и точеный книжный шкаф) сохраняют пустой `Items` (у лектерна
  до книги NBT пуст, у украшенного горшка — `item`/`sherds`), печь пишет
  `cooking_time_spent`/`cooking_total_time`/`lit_time_remaining`/
  `lit_total_time`/`speed_multiplier`/`RecipesUsed`/`Paper.CookSpeedMultiplier`,
  варочная стойка — `BrewTime`/`total_brew_time`/`Fuel`/`total_fuel`/
  `speed_multiplier`, воронка — `TransferCooldown: -1`, полка —
  `align_items_to_bottom`, точеный шкаф — `last_interacted_slot: -1`,
  крафтер — `crafting_ticks_remaining`/`disabled_slots`/`triggered`,
  компаратор — `OutputSignal`, маяк — `Levels`/`Paper.Range`, улей —
  `bees`/`Bukkit.MaxEntities`, костёр — `Items`/`CookingTimes`/
  `CookingTotalTimes`/`Paper.StopCooking`, спавнер — короткие `Delay`/
  `MinSpawnDelay`/`MaxSpawnDelay`/`SpawnCount`/`MaxNearbyEntities`/
  `RequiredPlayerRange`/`SpawnRange` и пустые `SpawnPotentials` (без
  `Paper.*` в пределах short, как `BaseSpawner.save`), таблички
  (`front_text`/`back_text`/`is_waxed`), знамёна, черепа, командные блоки,
  редакторы и другие; они сохраняются в регионе и переживают перезапуск.
  Структуры пишут `LootTable`/`LootTableSeed` сундуков и раздатчиков
  (шаблоны также сохраняют готовые `Items`), а спавнеры получают
  `SpawnData.entity.id` (серебряная рыба портала крепости, ифрит трона
  Нижнего мира, пещерный паук шахты, скелет/зомби/паук данжа;
  `SpawnData`/`SpawnPotentials` шаблонов копируются как есть). Наложение на
  чанк плагина переносит эти блок-сущности вместе с NBT, а дефолтные
  блок-сущности не затирают существующие.
- `World.getSeed()` возвращает сид динамического мира, но скопированный в
  каталог мира `level.dat` по-прежнему содержит сид базового мира (нужен для
  Multiverse/BlueMap). Плагины, читающие `level.dat` напрямую, увидят чужой сид.
- `LimitedRegion.generateTree` сажает все `TreeType` прямо в генерируемую
  область 3×3 чанка (запрос `regiontree`): Java отдаёт ядру блоки, ядро
  возвращает изменённые клетки, отбор плагина видит их до записи. Форма
  дерева зависит от `Random` плагина, но с Paper при том же сиде не
  совпадает: в ядро уходит одно число из него, а не сам генератор.
- `LimitedRegion.spawn`/`spawnEntity` запоминает сущность до тех пор, пока её
  чанк не попадёт в мир: тогда она появляется и выполняется код `Consumer`.
  Вернуть её сразу, как Paper, ядро не может — ответ `null`.
- Содержимое сундуков, бочек и спавнеров, записанное популятором через
  `BlockState.update`, уходит в мир вместе с чанком.
- Точку появления нового мира выбирает `ChunkGenerator.getFixedSpawnLocation`
  (между `WorldInitEvent` и `WorldLoadEvent`, как в Paper). Если генератор
  вернул `null`, действует точка основного мира: поиска
  `MinecraftServer.setInitialSpawn` для миров плагинов пока нет.
- События и `World.spawn(…, Consumer)` работают уже в `onEnable`.
- Выгрузка чанков не держит замки хранилища, пока плагины отвечают на
  `EntitiesUnloadEvent`: создание мира и сохранение её не ждут.
- Шаблоны `data/<ns>/structure/*.nbt` из датапаков видны `/place template` и
  пулам структур.
- Сложность у каждого мира своя: `World.setDifficulty` и `/difficulty` не
  трогают остальные.
- После перезапуска миры плагинов сами не поднимаются, как и в Paper: плагин
  снова зовёт `createWorld` и передаёт свой `ChunkGenerator`. Сид, тип и
  `generatorSettings` существующего мира берутся из
  `dimensions/minecraft/<имя>/data/chunkwake_world.json`, а не из
  `WorldCreator`; вместе с каталогом мира забывается и сид. `createWorld` для
  загруженного мира возвращает его же без изменений.
- Persistence работает для загруженных чанков: регионы пишутся под
  `minecraft:<name>`, читаются при `getChunkAt`/`loadchunk` и при первом
  `getBlockAt`. Полного `level.dat`/spawn/entity-состояния пока нет.
- Multiverse `deleteWorld` теперь возвращает `deleted=true`: в каталог
  мира копируется `level.dat` (иначе `WorldNameChecker` не считает папку
  миром), а `unloadWorld` скрывает мир из `getWorld(String)`/`getWorlds`,
  но оставляет его в UID-таблице до завершения удаления.
- События `WorldInitEvent`/`WorldLoadEvent` шлются только для миров,
  созданных через `Bukkit.createWorld`/`WorldCreator`. Стартовые оверворлд,
  Ад и Край этих событий не получают (как и раньше, при запуске сервера).
- Слотов 32 обычных и по 8 для Незера и Края; после исчерпания `WorldCreator.createWorld` вернёт `null`, пока
  слот не освободят. Построение генератора идёт в момент создания мира и
  может занять заметное время (как загрузка мира в Paper).
