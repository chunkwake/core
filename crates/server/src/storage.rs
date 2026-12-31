//! Мир на диске: `<level-name>/region/*.mca` (Anvil), загрузка при старте,
//! автосохранение и сохранение при остановке.

use crate::players::PlayerFiles;
use chunkwake_data::world::Blocks;
use chunkwake_net::Uuid;
use chunkwake_net::play::{ChunkSource, LoadedChunk, PlayPlan, PlayerSource, RegionBits};
use chunkwake_net::survival::PlayerSave;
use chunkwake_world::ChunkColumn;
use chunkwake_world::anvil::{self, Format, Names, RegionStore};
use chunkwake_world::light::{self, LightTable};
use chunkwake_world::nbt::{Compound, Tag};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

const AUTOSAVE: Duration = Duration::from_secs(30);
/// Чанков в одной записи: NBT пачки живёт в памяти целиком.
const SAVE_BATCH: usize = 128;
/// Как часто выгружать столбцы вдали от игроков.
const UNLOAD_EVERY: Duration = Duration::from_secs(5);

/// Добавляет `key`, если его нет. Замок записи — только для нового ключа:
/// каждая загрузка региона приходит в `WorldStorage::dim`, держа замок шарда
/// `region_load`, а запись и выгрузка читают ту же карту. Запись на каждой
/// загрузке замыкала круг, и пул генерации вставал до перезапуска.
fn ensure_key<V>(
    map: &std::sync::RwLock<std::collections::BTreeMap<String, V>>,
    key: &str,
    make: impl FnOnce() -> V,
) {
    if map.read().unwrap().contains_key(key) {
        return;
    }
    map.write()
        .unwrap()
        .entry(key.to_owned())
        .or_insert_with(make);
}

/// Каталог регионов измерения. Мир 26.3 держит чанки в
/// `dimensions/minecraft/<измерение>/region`; для оверворлда, если такого
/// каталога ещё нет, а старый `region/` есть — читаем старый, чтобы не
/// потерять мир.
fn region_dir(world_dir: &Path, dimension: &str) -> std::path::PathBuf {
    // В ванили `dimensions/minecraft/overworld/region`: двоеточие в ключе
    // становится разделителем каталогов.
    let path = dimension.replace(':', "/");
    let dimension_dir = world_dir.join(format!("dimensions/{path}/region"));
    if dimension_dir.is_dir() || dimension != "minecraft:overworld" {
        dimension_dir
    } else if world_dir.join("region").is_dir() {
        world_dir.join("region")
    } else {
        dimension_dir
    }
}

pub struct WorldStorage {
    /// Хранилище на измерение: в ванили у каждого `ServerLevel` своё.
    dimensions: std::sync::RwLock<std::collections::BTreeMap<String, DimStore>>,
    /// Шаблон и минимум по Y активного измерения (оверворлда при открытии).
    template: ChunkColumn,
    light: Arc<LightTable>,
    format: Format,
    names: StateNames,
    players: PlayerFiles,
    save_lock: Mutex<()>,
    save_notify: Arc<tokio::sync::Notify>,
    world_dir: std::path::PathBuf,
    /// `region-file-compression` для регионов всех измерений.
    codec: chunkwake_world::anvil::Codec,
}

/// Регион (`x.z`) → размер и время записи файла при последней проверке.
type CheckedRegions = std::collections::BTreeMap<String, (u64, u64)>;

/// Есть ли в распакованном NBT чанка тег `Heightmaps` (compound с этим именем).
fn names_heightmaps(raw: &[u8]) -> bool {
    const TAG: &[u8] = b"\x0a\x00\x0aHeightmaps";
    raw.windows(TAG.len()).any(|w| w == TAG)
}

/// Хранилище одного измерения: чанки и сущности.
pub struct DimStore {
    store: RegionStore,
    entities: RegionStore,
    /// Шаблон столбца и формат измерения: у Ада 8 секций от Y 0, у Края 16.
    /// `None` — как у оверворлда.
    layout: Option<(ChunkColumn, Format)>,
}

struct StateNames {
    blocks: Blocks,
    biomes: Vec<String>,
    biome_ids: HashMap<String, u32>,
    zoom_seed: i64,
}

impl Names for StateNames {
    fn block_name(&self, id: u32) -> Option<(&str, &[(&str, &str)])> {
        self.blocks.state(id)
    }
    fn block_id(&self, name: &str, props: &[(String, String)]) -> Option<u32> {
        self.blocks.state_id(name, props)
    }
    fn block_default(&self, name: &str) -> Option<u32> {
        self.blocks.default_state(name).ok().map(|s| s as u32)
    }
    fn biome_name(&self, id: u32) -> Option<&str> {
        self.biomes.get(id as usize).map(String::as_str)
    }
    fn biome_id(&self, name: &str) -> Option<u32> {
        self.biome_ids.get(name).copied()
    }
    fn biome_zoom_seed(&self) -> i64 {
        self.zoom_seed
    }
}

impl WorldStorage {
    /// `world_dir` — каталог мира; `data_version` — `world_version` из version.json.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        world_dir: &Path,
        blocks: Blocks,
        biomes: Vec<String>,
        data_version: i32,
        min_y: i32,
        template: ChunkColumn,
        light: Arc<LightTable>,
        items: HashMap<String, i32>,
        effects: HashMap<String, i32>,
        codec: chunkwake_world::anvil::Codec,
    ) -> Self {
        let biome_ids = biomes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as u32))
            .collect();
        // С 26.3 чанки лежат в `dimensions/minecraft/<измерение>/region`.
        // Старый `region/` читаем как запасной путь: миры до переезда живы.
        let region = region_dir(world_dir, "minecraft:overworld");
        let entities = region.with_file_name("entities");
        let mut dimensions = std::collections::BTreeMap::new();
        dimensions.insert(
            "minecraft:overworld".to_owned(),
            DimStore {
                store: RegionStore::new(region).with_codec(codec),
                entities: RegionStore::new(entities).with_codec(codec),
                layout: None,
            },
        );
        Self {
            dimensions: std::sync::RwLock::new(dimensions),
            players: PlayerFiles::new(world_dir, data_version, items, effects),
            save_lock: Mutex::new(()),
            save_notify: Arc::new(tokio::sync::Notify::new()),
            template,
            light,
            world_dir: world_dir.to_path_buf(),
            codec,
            format: Format {
                data_version,
                min_section: min_y.div_euclid(16),
            },
            names: StateNames {
                blocks,
                biomes,
                biome_ids,
                zoom_seed: 0,
            },
        }
    }

    /// Сид мира: по нему раскладываются по блокам биомы чанков до 26.4.
    pub fn with_seed(mut self, seed: i64) -> Self {
        self.names.zoom_seed = chunkwake_worldgen::biome::zoom_seed(seed);
        self
    }

    /// Включает измерение: создаёт каталоги регионов по требованию.
    ///
    /// В ванили `ServerLevel` создаётся сразу; здесь хранилище появляется при
    /// первом обращении — так мир без Ада не обрастает пустыми каталогами.
    pub fn enable_dimension(&self, dimension: &str) {
        ensure_key(&self.dimensions, dimension, || {
            let region = region_dir(&self.world_dir, dimension);
            DimStore {
                store: RegionStore::new(region.clone()).with_codec(self.codec),
                entities: RegionStore::new(region.with_file_name("entities"))
                    .with_codec(self.codec),
                layout: None,
            }
        });
    }

    /// Включает измерение со своим шаблоном столбца и нижней границей.
    pub fn enable_dimension_with(&self, dimension: &str, template: ChunkColumn, min_y: i32) {
        self.enable_dimension(dimension);
        let mut dims = self.dimensions.write().unwrap();
        if dimension != "minecraft:overworld"
            && let Some(dim) = dims.get_mut(dimension)
        {
            let format = Format {
                data_version: self.format.data_version,
                min_section: min_y.div_euclid(16),
            };
            dim.layout = Some((template, format));
        }
    }

    /// Шаблон и формат измерения.
    fn layout<'a>(&'a self, dim: &'a DimStore) -> (&'a ChunkColumn, Format) {
        match &dim.layout {
            Some((template, format)) => (template, *format),
            None => (&self.template, self.format),
        }
    }

    /// Хранилище измерения с загрузкой при необходимости.
    fn dim(
        &self,
        dimension: &str,
    ) -> std::sync::RwLockReadGuard<'_, std::collections::BTreeMap<String, DimStore>> {
        self.enable_dimension(dimension);
        self.dimensions.read().unwrap()
    }

    /// Дописывает `Heightmaps` в чанки мира, где раздела нет. Возвращает число
    /// обновлённых чанков.
    ///
    /// Зачем: раньше сервер не писал `Heightmaps` вообще, и внешние читатели
    /// мира (BlueMap, редакторы карт, ванильные инструменты) не находили
    /// поверхность — BlueMap из-за этого не рисовал чанк. Блоки не трогаем:
    /// чанк читается, heightmaps считаются по его секциям и пишутся рядом.
    ///
    /// Регионы идут по одному, и разбираются только чанки без раздела: весь
    /// мир в виде NBT занимал гигабайты при каждом старте. Проверенные файлы
    /// запоминаются по размеру и времени записи, поэтому второй старт читает
    /// лишь те, что с тех пор менялись.
    pub fn backfill_heightmaps(&self) -> Result<usize, String> {
        let _guard = self.save_lock.lock().unwrap();
        let dims = self.dim("minecraft:overworld");
        let store = &dims.get("minecraft:overworld").unwrap().store;
        let list = self
            .world_dir
            .join("data")
            .join("chunkwake_heightmaps.json");
        let before: CheckedRegions = std::fs::read(&list)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut checked = CheckedRegions::new();
        let mut updated = 0;
        for (rx, rz) in store.regions()? {
            let key = format!("{rx}.{rz}");
            let stamp = store.region_stamp(rx, rz);
            if let Some(stamp) = stamp
                && before.get(&key) == Some(&stamp)
            {
                checked.insert(key, stamp);
                continue;
            }
            match self.backfill_region(store, rx, rz) {
                Ok(n) => updated += n,
                // Битый регион не мешает остальным; проверим его снова.
                Err(error) => {
                    tracing::warn!("heightmaps: {error}");
                    continue;
                }
            }
            if let Some(stamp) = store.region_stamp(rx, rz) {
                checked.insert(key, stamp);
            }
        }
        if checked != before {
            // Список — только ускорение: без него следующий старт проверит всё.
            let written = std::fs::create_dir_all(list.parent().unwrap_or(&self.world_dir))
                .map_err(|e| e.to_string())
                .and_then(|()| serde_json::to_vec(&checked).map_err(|e| e.to_string()))
                .and_then(|bytes| std::fs::write(&list, bytes).map_err(|e| e.to_string()));
            if let Err(error) = written {
                tracing::warn!("heightmaps: {}: {error}", list.display());
            }
        }
        Ok(updated)
    }

    /// Чанки одного региона без `Heightmaps`: досчитать и записать.
    fn backfill_region(&self, store: &RegionStore, rx: i32, rz: i32) -> Result<usize, String> {
        let missing = store.load_region_where(rx, rz, |raw| !names_heightmaps(raw))?;
        let mut updated = Vec::with_capacity(missing.len());
        for (pos, mut root) in missing {
            // Считаем по самому чанку: `chunk_from_nbt` даёт секции, а
            // `heightmaps_for_nbt` — готовый раздел из них.
            let Ok((column, _)) =
                anvil::chunk_from_nbt(&root, &self.template, self.format, &self.names)
            else {
                continue;
            };
            root.insert("Heightmaps".into(), anvil::heightmaps_for_nbt(&column));
            updated.push((pos, root));
        }
        if !updated.is_empty() {
            store.save(&updated)?;
        }
        Ok(updated.len())
    }

    /// Записывает изменённые чанки; возвращает их число.
    pub fn save(&self, plan: &PlayPlan) -> Result<usize, String> {
        let _guard = self.save_lock.lock().unwrap();
        let mut errors = save_player_batch(
            plan.pending_player_saves(),
            |uuid, s| self.players.save(uuid, s),
            |uuid, s| plan.mark_player_saved(uuid, s),
        );
        if let Err(e) = plan.save_maps(self.format.data_version) {
            errors.push(format!("save maps: {e}"));
        }
        if let Err(e) = plan.save_clocks(self.format.data_version) {
            errors.push(format!("save world clocks: {e}"));
        }
        if let Err(e) = plan.save_dragon_fight(self.format.data_version) {
            errors.push(format!("save dragon fight: {e}"));
        }
        if let Err(e) = plan.save_raids(self.format.data_version) {
            errors.push(format!("save raids: {e}"));
        }
        let mut saved = 0;
        for (dim, _, _) in plan.dimension_layouts() {
            let unsaved = plan.unsaved_in(dim);
            if unsaved.is_empty() {
                continue;
            }
            let dims = self.dim(dim.key());
            let Some(store) = dims.get(dim.key()) else {
                continue;
            };
            let (_, format) = self.layout(store);
            // Пачками: NBT-деревья всех несохранённых чанков разом — сотни
            // мегабайт пика после полёта, когда правлены тысячи столбцов.
            for batch in unsaved.chunks(SAVE_BATCH) {
                let nbt = batch
                    .iter()
                    .map(|(pos, c, _)| {
                        Ok((*pos, anvil::chunk_to_nbt(c, *pos, format, &self.names)?))
                    })
                    .collect::<Result<Vec<_>, String>>();
                match nbt.and_then(|nbt| store.store.save(&nbt).map(|()| nbt.len())) {
                    Ok(n) => {
                        plan.mark_saved_in(dim, batch.iter().map(|(pos, _, rev)| (*pos, *rev)));
                        saved += n;
                    }
                    Err(e) => {
                        errors.push(format!("save chunks {}: {e}", dim.key()));
                        break;
                    }
                }
            }
        }
        // Сущности — по своему измерению, плюс очистка устаревших чанков.
        for (dim, _, _) in plan.dimension_layouts() {
            let mut mobs = plan.unsaved_entities_in(dim);
            // Позиции всех уже подготовленных чанков: проверка через `any`
            // по всему списку делала этот проход квадратичным на больших
            // мирах (тысячи чанков с сущностями × тысячи записанных).
            let mut known: std::collections::HashSet<(i32, i32)> =
                mobs.iter().map(|(pos, _)| *pos).collect();
            for pos in plan.entity_chunks_written_in(dim) {
                if known.insert(pos) {
                    mobs.push((pos, Vec::new()));
                }
            }
            if mobs.is_empty() {
                continue;
            }
            let nbt: Vec<_> = mobs
                .iter()
                .map(|(pos, list)| {
                    let mut root = Compound::new();
                    root.insert("DataVersion".into(), Tag::Int(self.format.data_version));
                    root.insert("Position".into(), Tag::IntArray(vec![pos.0, pos.1]));
                    root.insert(
                        "Entities".into(),
                        Tag::List(list.iter().cloned().map(Tag::Compound).collect()),
                    );
                    (*pos, root)
                })
                .collect();
            let dims = self.dim(dim.key());
            let Some(store) = dims.get(dim.key()) else {
                continue;
            };
            match store.entities.save(&nbt) {
                Ok(()) => plan.mark_entities_saved_in(dim, &mobs),
                Err(e) => errors.push(format!("save entities {}: {e}", dim.key())),
            }
        }
        plan.save_scoreboard();
        if errors.is_empty() {
            Ok(saved)
        } else {
            Err(errors.join("\n"))
        }
    }

    /// Выгружает столбцы вдали от игроков, дописывая на диск те, которых
    /// там ещё нет. Снимок и запись региона — под замком сейва: они не
    /// перемешаются с автосейвом; пока плагины отвечают, замок свободен.
    pub fn unload(&self, plan: &PlayPlan) -> (usize, bool, String) {
        let mut total = 0;
        let mut breakdown = Vec::new();
        let pause_saves = || self.save_lock.lock().unwrap();
        for (dim, _, _) in plan.dimension_layouts() {
            // Карта измерений закрыта только на время записи: между регионами
            // выгрузчик ждёт плагинов, а плагин в это время может создавать мир.
            let write = |cols: &[chunkwake_net::play::UnloadWrite]| {
                let dims = self.dim(dim.key());
                let store = dims
                    .get(dim.key())
                    .ok_or_else(|| format!("no dimension {}", dim.key()))?;
                let (_, format) = self.layout(store);
                for batch in cols.chunks(SAVE_BATCH) {
                    let nbt = batch
                        .iter()
                        .map(|(pos, c)| {
                            Ok((*pos, anvil::chunk_to_nbt(c, *pos, format, &self.names)?))
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    store.store.save(&nbt)?;
                }
                Ok(())
            };
            let n = plan.unload_far(dim, &pause_saves, &write);
            total += n;
            if n != 0 {
                breakdown.push(format!("{}={n}", dim.key()));
            }
        }
        plan.trim_idle_generators();
        let packed = plan.pack_columns();
        if packed || total != 0 {
            // Сборка идёт в блокирующем выгрузчике, вне потока тика.
            unsafe { libmimalloc_sys::mi_collect(true) };
        }
        (total, packed, breakdown.join(" "))
    }

    /// Выгрузка раз в несколько секунд, в блокирующем пуле.
    pub fn spawn_unloader(self: &Arc<Self>, plan: Arc<PlayPlan>) -> tokio::task::JoinHandle<()> {
        let storage = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(UNLOAD_EVERY);
            tick.tick().await;
            // Сколько проходов ещё просить потоки отдать память: генератор и
            // очереди отправки отпускают своё позже самой выгрузки.
            let mut trims = 0u8;
            loop {
                tick.tick().await;
                let started = std::time::Instant::now();
                let (storage, world) = (storage.clone(), plan.clone());
                match tokio::task::spawn_blocking(move || storage.unload(&world)).await {
                    Ok((0, false, _)) => {}
                    Ok((n, _, by)) => {
                        trims = 3;
                        tracing::debug!(
                            "unloaded {n} chunks ({} ms) [{by}]",
                            started.elapsed().as_millis()
                        );
                    }
                    Err(e) => tracing::error!("unload task: {e}"),
                }
                if trims != 0 {
                    trims -= 1;
                    chunkwake_server::trim_threads(plan.online_names().is_empty()).await;
                }
            }
        })
    }

    /// Автосохранение каждые 30 с в блокирующем пуле (сжатие и диск не держат сеть).
    pub fn spawn_autosave(self: &Arc<Self>, plan: Arc<PlayPlan>) -> tokio::task::JoinHandle<()> {
        let storage = self.clone();
        let notify = self.save_notify.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(AUTOSAVE);
            tick.tick().await;
            loop {
                tokio::select! {
                    _ = tick.tick() => {},
                    _ = notify.notified() => {},
                }
                // `World.save()` и `/save-all` просят запись через флаг:
                // без этого они ставили флаг, а читать его было некому.
                let requested = plan.take_save_request();
                let started = std::time::Instant::now();
                // `block_in_place` вместо `spawn_blocking`: при исчерпании
                // лимита ОС на потоки tokio паниковал в воркере
                // ("OS can't spawn worker thread"). block_in_place
                // переиспользует уже существующий воркер.
                let result = tokio::task::block_in_place(|| storage.save(&plan));
                match result {
                    Ok(0) => {}
                    Ok(n) if requested => {
                        tracing::info!(
                            "saved {n} chunks on request ({} ms)",
                            started.elapsed().as_millis()
                        )
                    }
                    Ok(n) => tracing::info!("autosaved {n} chunks"),
                    Err(e) => tracing::error!("autosave failed: {e}"),
                }
            }
        })
    }
}

fn save_player_batch(
    saves: Vec<(Uuid, PlayerSave)>,
    mut write: impl FnMut(Uuid, &PlayerSave) -> Result<(), String>,
    mut acknowledge: impl FnMut(Uuid, &PlayerSave),
) -> Vec<String> {
    let mut errors = Vec::new();
    for (uuid, save) in saves {
        match write(uuid, &save) {
            Ok(()) => acknowledge(uuid, &save),
            Err(error) => errors.push(format!("save player {uuid}: {error}")),
        }
    }
    errors
}

impl PlayerSource for WorldStorage {
    fn load_player(&self, uuid: Uuid) -> Option<PlayerSave> {
        self.players
            .load(uuid)
            .inspect_err(|e| tracing::error!("load player {uuid}: {e}"))
            .ok()
            .flatten()
    }

    fn schedule_save(&self) {
        self.save_notify.notify_one();
    }
}

impl ChunkSource for WorldStorage {
    fn register_dimension(&self, dimension: &str, template: ChunkColumn, min_y: i32) {
        self.enable_dimension_with(dimension, template, min_y);
    }

    fn saved_chunks_in(&self, dimension: &str, rx: i32, rz: i32) -> Result<RegionBits, String> {
        self.dim(dimension)
            .get(dimension)
            .ok_or_else(|| format!("no dimension {dimension}"))?
            .store
            .saved_chunks(rx, rz)
    }

    fn load_chunk_in(&self, dimension: &str, x: i32, z: i32) -> Result<Vec<LoadedChunk>, String> {
        let (column, lit) = {
            let dims = self.dim(dimension);
            let store = dims
                .get(dimension)
                .ok_or_else(|| format!("no dimension {dimension}"))?;
            let (template, format) = self.layout(store);
            let Some(nbt) = store.store.load_chunk((x, z))? else {
                return Ok(Vec::new());
            };
            if !anvil::is_full(&nbt) {
                return Ok(Vec::new());
            }
            anvil::chunk_from_nbt(&nbt, template, format, &self.names)?
        };
        if lit {
            return Ok(vec![((x, z), column)]);
        }
        self.load_dark_region(dimension, x >> 5, z >> 5)
    }

    fn chunks_with_in(
        &self,
        dimension: &str,
        region: (i32, i32),
        among: &RegionBits,
        needle: &str,
    ) -> Result<Vec<(i32, i32)>, String> {
        self.dim(dimension)
            .get(dimension)
            .ok_or_else(|| format!("no dimension {dimension}"))?
            .store
            .chunks_with(region, among, needle.as_bytes())
    }

    fn load_entities_in(
        &self,
        dimension: &str,
        rx: i32,
        rz: i32,
    ) -> Result<Vec<chunkwake_net::play::StoredEntities>, String> {
        self.dim(dimension)
            .get(dimension)
            .ok_or_else(|| format!("no dimension {dimension}"))?
            .entities
            .load_region(rx, rz)
    }
}

impl WorldStorage {
    /// Весь регион, в котором есть чанк без света.
    fn load_dark_region(
        &self,
        dimension: &str,
        rx: i32,
        rz: i32,
    ) -> Result<Vec<LoadedChunk>, String> {
        let dims = self.dim(dimension);
        let store = dims
            .get(dimension)
            .ok_or_else(|| format!("no dimension {dimension}"))?;
        let (template, format) = self.layout(store);
        let mut out: Vec<((i32, i32), ChunkColumn, bool)> = store
            .store
            .load_region(rx, rz)?
            .iter()
            .filter(|(_, nbt)| anvil::is_full(nbt))
            .map(|(pos, nbt)| {
                anvil::chunk_from_nbt(nbt, template, format, &self.names)
                    .map(|(c, lit)| (*pos, c, lit))
                    .map_err(|e| format!("chunk {pos:?}: {e}"))
            })
            .collect::<Result<_, _>>()?;
        // Чанк без света в файле (сохранён до его появления, `isLightOn=0`)
        // нельзя освещать поодиночке: `relight_column` не видит соседей и
        // оставляет тёмные грани. Пока такие есть, светим весь регион сразу —
        // `spread_wave` для них и пролив от соседей для остальных.
        let dark: Vec<(i32, i32)> = out
            .iter()
            .filter(|(_, _, lit)| !lit)
            .map(|(pos, _, _)| *pos)
            .collect();
        if !dark.is_empty() {
            let mut columns: HashMap<(i32, i32), ChunkColumn> =
                out.drain(..).map(|(pos, c, _)| (pos, c)).collect();
            let origins: std::collections::HashSet<(i32, i32)> = dark.iter().copied().collect();
            light::spread_wave(&mut columns, &origins, &self.light);
            // Соседи, у которых свет был, тоже получили пролив от тёмных —
            // их столбцы в `columns` уже обновлены.
            out = columns.into_iter().map(|(pos, c)| (pos, c, true)).collect();
        }
        Ok(out.into_iter().map(|(pos, c, _)| (pos, c)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{ensure_key, region_dir, save_player_batch};
    use chunkwake_net::Uuid;
    use chunkwake_net::survival::PlayerState;
    use std::collections::HashMap;

    /// Мир 26.3 держит чанки в `dimensions/minecraft/<измерение>/region`;
    /// старый `region/` берётся только когда нового каталога ещё нет.
    #[test]
    fn region_lives_in_dimension_folder() {
        let base = std::env::temp_dir().join(format!("chunkwake-region-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("dimensions/minecraft/overworld/region")).unwrap();
        let fresh = region_dir(&base, "minecraft:overworld");
        assert!(
            fresh.ends_with("dimensions/minecraft/overworld/region"),
            "{fresh:?}"
        );

        // Мир до переезда: только `region/`, его и берём.
        let legacy = base.join("legacy");
        std::fs::create_dir_all(legacy.join("region")).unwrap();
        let old = region_dir(&legacy, "minecraft:overworld");
        assert!(old.ends_with("region") && !old.to_string_lossy().contains("dimensions"));

        // Пустой мир: пишем сразу в ванильный путь.
        let empty = base.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let next = region_dir(&empty, "minecraft:overworld");
        assert!(
            next.ends_with("dimensions/minecraft/overworld/region"),
            "{next:?}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// Дописывается только недостающий раздел, проверенный регион второй раз
    /// не читается, а изменённый — проверяется снова.
    #[test]
    fn heightmaps_are_backfilled_region_by_region() {
        use chunkwake_world::anvil::{Codec, RegionStore, chunk_to_nbt};
        let world =
            std::env::temp_dir().join(format!("chunkwake-heightmaps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&world);
        let blocks = chunkwake_data::world::Blocks::parse(&serde_json::json!({
            "minecraft:air": {"states": [{"id": 0, "default": true}]},
            "minecraft:stone": {"states": [{"id": 1, "default": true}]},
        }))
        .unwrap();
        let column = chunkwake_world::ChunkColumn::flat(&[(1, 1)], 24, 0, 1, 0, true);
        let storage = super::WorldStorage::new(
            &world,
            blocks,
            vec!["minecraft:plains".into()],
            chunkwake_protocol::DATA_VERSION,
            -64,
            column.clone(),
            std::sync::Arc::new(chunkwake_world::light::LightTable::new([
                (0, 0, true),
                (0, 15, false),
            ])),
            HashMap::new(),
            HashMap::new(),
            Codec::Deflate,
        );
        let full = |pos| chunk_to_nbt(&column, pos, storage.format, &storage.names).unwrap();
        let bare = |pos| {
            let mut nbt = full(pos);
            nbt.remove("Heightmaps").unwrap();
            (pos, nbt)
        };
        let store = RegionStore::new(region_dir(&world, "minecraft:overworld"));
        store
            .save(&[bare((0, 0)), ((1, 0), full((1, 0))), bare((40, 0))])
            .unwrap();
        assert_eq!(storage.backfill_heightmaps().unwrap(), 2);
        for (pos, nbt) in store.load_all().unwrap() {
            assert_eq!(nbt, full(pos), "{pos:?}");
        }
        assert_eq!(storage.backfill_heightmaps().unwrap(), 0);
        // Регион поменял внешний редактор: он проверяется снова.
        store.save(&[bare((2, 0)), bare((3, 0))]).unwrap();
        assert_eq!(storage.backfill_heightmaps().unwrap(), 2);
        std::fs::remove_dir_all(&world).unwrap();
    }

    /// Известное измерение не берёт замок записи: выгрузчик держит замок
    /// чтения, пока загрузчик региона сюда заходит.
    #[test]
    fn known_dimension_does_not_wait_for_readers() {
        let map = std::sync::Arc::new(std::sync::RwLock::new(std::collections::BTreeMap::new()));
        ensure_key(&map, "minecraft:overworld", || 1);
        let held = map.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _reader = held.read().unwrap();
            ensure_key(&held, "minecraft:overworld", || 2);
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("ensure_key ждёт замок записи при известном ключе");
        assert_eq!(map.read().unwrap()["minecraft:overworld"], 1);
    }

    #[test]
    fn failed_player_write_is_reported_and_retried() {
        let uuid = Uuid::nil();
        let save = PlayerState::default().save([1.0, 64.0, 1.0], 0.0, 0.0);
        let mut pending = HashMap::from([(uuid, save.clone())]);
        let errors = save_player_batch(
            pending
                .iter()
                .map(|(id, save)| (*id, save.clone()))
                .collect(),
            |_, _| Err("disk full".into()),
            |id, _| {
                pending.remove(&id);
            },
        );
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("disk full"));
        assert_eq!(pending.get(&uuid), Some(&save));
        let errors = save_player_batch(
            pending
                .iter()
                .map(|(id, save)| (*id, save.clone()))
                .collect(),
            |_, _| Ok(()),
            |id, _| {
                pending.remove(&id);
            },
        );
        assert!(errors.is_empty());
        assert!(pending.is_empty());
    }
}
