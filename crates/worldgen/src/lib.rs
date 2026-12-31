//! Генератор рельефа оверворлда, перенесённый с ванили 26.3 бит в бит:
//! шумы, функции плотности из `worldgen/density_function`, акиферы.

pub mod aquifer;
pub mod biome;
pub mod carver;
pub mod density;
pub mod feature;
pub mod noise;
pub mod pipeline;
pub mod random;
pub mod surface;
pub mod templates;
pub mod volume;

use aquifer::{Aquifer, Fluid, Samplers};
use density::{Compiler, Ctx, Df, S};
use noise::NormalNoise;
use random::{Bits, Positional};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use volume::Volume;

// Флаги отладки генерации: `CHUNKWAKE_*` читаются один раз.
//
// Условия стоят внутри прото-чанка и декорации, то есть десятки раз на
// чанк, а `env::var_os` — скан окружения; на форсированном прогоне
// (`CHUNKWAKE_PROF`) он попадает в тот же замер, который печатает.
// После первого вызова остаётся одна атомарная загрузка.

/// `CHUNKWAKE_PROF=1` — замеры фаз генерации в stderr.
pub(crate) fn prof() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CHUNKWAKE_PROF").is_some())
}

/// `CHUNKWAKE_FEATURE_TRACE=1` — каждый вызов фичи в stderr: чанк (`D`), шаг и
/// номер (`F`), место, состояние случайности и вид (`P`). С `=2` ещё и блоки (`S`).
pub(crate) fn feature_trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CHUNKWAKE_FEATURE_TRACE").is_some())
}

pub(crate) fn block_trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CHUNKWAKE_FEATURE_TRACE").is_some_and(|v| v == "2"))
}

/// `CHUNKWAKE_ICE_TRACE=1` — какой айсберг и где.
pub(crate) fn ice_trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CHUNKWAKE_ICE_TRACE").is_some())
}

/// `CHUNKWAKE_NO_SURFACE=1` — сверка без стадии поверхности.
pub(crate) fn no_surface() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CHUNKWAKE_NO_SURFACE").is_some())
}

/// Блок стартовой платформы `the_void` (`VoidStartPlatformFeature`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoidPlatformBlock {
    Stone,
    Cobblestone,
}

/// Квадрат 33×33: от `(-8, -8)` до `(24, 24)`, центр `(8, 8)` — булыжник.
/// `None` — клетка вне платформы.
pub fn void_platform_block(x: i32, z: i32) -> Option<VoidPlatformBlock> {
    if (x - 8).abs().max((z - 8).abs()) > 16 {
        return None;
    }
    Some(if x == 8 && z == 8 {
        VoidPlatformBlock::Cobblestone
    } else {
        VoidPlatformBlock::Stone
    })
}

/// Чанк, в который фича пишет свою часть платформы: Чебышёв до `(0, 0)` не больше 1.
pub fn void_platform_chunk(cx: i32, cz: i32) -> bool {
    cx.abs().max(cz.abs()) <= 1
}

/// Высота платформы: три блока над дном мира (`minY + 3`).
pub fn void_platform_y(min_y: i32) -> i32 {
    min_y + 3
}

/// Блок после заполнения шумом (`doFill`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Air,
    /// `default_block` (в оверворлде камень, в Аду незеррак).
    Solid,
    /// `default_fluid` (оверворлд — вода, Ад — лава).
    Liquid,
    Water,
    Lava,
}

/// Рельеф одного мира: скомпилированные функции и настройки.
pub struct Generator {
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
    /// `spawn_target` настроек: точки для поиска спавна мира.
    spawn_target: Vec<Vec<(String, i64, i64)>>,
    /// `default_fluid`: в оверворлде вода, в Аду лава.
    default_fluid: Fluid,
    final_density: Arc<S>,
    /// `None` — у настроек нет `aquifers` (Нижний мир, Край).
    aquifer: Option<Samplers>,
    aquifer_random: Positional,
    /// Шесть осей климата в порядке [`biome::AXES`].
    climate: [Arc<S>; 6],
    /// Имя плотности климата (`minecraft:overworld/continents`) → номер оси.
    climate_names: HashMap<String, usize>,
    biomes: biome::BiomeSource,
    /// `TheEndBiomeSource` вместо климата.
    end: bool,
    /// Предварительная поверхность (`chunk_surface_level`) для правил.
    preliminary: Arc<S>,
    /// Файлы правил и условий поверхности.
    rules: HashMap<String, Value>,
    conditions: HashMap<String, Value>,
    /// Плотности жил в порядке, который ожидает [`surface::Vein`].
    densities: Vec<Arc<S>>,
    /// Случайность стадии поверхности (`minecraft:surface`, `minecraft:deepslate`).
    random: Positional,
    /// Параметры шумов поверхности: из них стадия собирает движок шумов.
    surface_noise_params: HashMap<String, NormalNoise>,
    /// Мир шумов: нужен, чтобы собрать недостающие шумы поверхности.
    world: Positional,
    /// Сид мира: от него `setLargeFeatureSeed` карверов.
    seed: i64,
    /// Карверы `worldgen/carver` в порядке первой ссылки из биомов.
    carvers: Vec<carver::Carver>,
    /// Имя биома → номера его карверов в [`Self::carvers`] по порядку.
    biome_carvers: HashMap<String, Vec<usize>>,
    /// Карверы по чанку-источнику (`carverBiome`): одна точка климата
    /// на чанк, но её спрашивают 289 соседей.
    source_biomes: Vec<BiomeSlotCache>,
    /// `BiomeManager.obfuscateSeed`: сид «дрожания» границ биомов.
    zoom_seed: i64,
    /// Биомы уже посчитанных чанков: «дрожание» границы заглядывает к соседу,
    /// а соседа всё равно генерировать — как биомы в чанках региона ванили.
    biome_cache: Vec<std::sync::Mutex<HashMap<ChunkPos, Arc<PackedBiomes>>>>,
    /// `single_biome_surface`: имя биома и его сетевой ID. Климат для выбора
    /// биома не считается, рельеф — как у выбранных `noise_settings`.
    fixed_biome: Option<String>,
    fixed_biome_id: Option<u32>,
    /// Плотности жил в том же порядке, что [`Self::vein_densities`].
    vein_names: Vec<String>,
    /// Правило поверхности выбранных настроек: файл `overworld` или своё.
    surface_choice: SurfaceChoice,
}

impl Generator {
    /// Освобождает вычисляемые заново биомы и выбор карверов после ухода игроков.
    pub fn trim_idle(&self) {
        for shard in &self.source_biomes {
            *shard.lock().unwrap() = Default::default();
        }
        for shard in &self.biome_cache {
            *shard.lock().unwrap() = Default::default();
        }
    }
}

/// Откуда брать правило поверхности.
#[derive(Clone, Debug)]
enum SurfaceChoice {
    /// Имя в `worldgen/material_rule`.
    Named(String),
    /// Объект `surface_rule` из `noise_settings`, отличный от файла оверворлда.
    Inline(Value),
}

/// Координаты чанка `(cx, cz)`.
type ChunkPos = (i32, i32);
/// Чанк после заполнения шумом: блоки плюс контекст и акифер, нужные
/// карверам (`noiseChunk.aquifer()` той же стадии).
pub struct Terrain<'a> {
    pub fills: Vec<Fill>,
    /// Жидкость, которой акифер велел течь (`shouldScheduleFluidUpdate`):
    /// `markPosForPostprocessing` заполнения и карверов. Мировые координаты.
    pub fluid_posts: Vec<[i32; 3]>,
    ctx: Ctx,
    aquifer: Aquifer<'a>,
    cx: i32,
    cz: i32,
}

/// Биомы соседних чанков на время одного чанка: «дрожание» границы
/// заглядывает только в окно 3×3.
#[derive(Default)]
pub struct BiomeMemo {
    near: [Option<Arc<[u32]>>; 9],
    /// По родительской клетке зума: биом, если все 8 кандидатов совпали,
    /// [`MIXED`] — если нет, [`UNKNOWN`] — ещё не смотрели.
    parents: Vec<u32>,
}

const UNKNOWN: u32 = u32::MAX;
const MIXED: u32 = u32::MAX - 1;

/// Состояния блоков, с которыми работает вырезание.
#[derive(Clone, Copy, Debug)]
pub struct CarveBlocks {
    pub air: u32,
    pub water: u32,
    pub lava: u32,
    /// `default_fluid` настроек: в Аду это лава, хотя карверы кладут воду.
    pub liquid: u32,
    /// `#minecraft:uncarvable`.
    pub bedrock: u32,
    pub dirt: u32,
}

/// `stoneDepthBelow` и `waterHeight` клетки `y` (от низа мира) по столбцу шума.
fn column_context(fills: &[Fill], x: usize, y: i32, z: usize, min_y: i32) -> (i32, i32) {
    let fill = |y: i32| fills.get((y as usize * 16 + z) * 16 + x).copied();
    let open = (0..y).rev().find(|&y| fill(y) != Some(Fill::Solid));
    let ceiling = open.map_or(surface::WAY_BELOW, |y| y + 1);
    let water = (y + 1..)
        .map_while(|y| fill(y).filter(|&f| f != Fill::Air).map(|f| (y, f)))
        .filter(|&(_, f)| f != Fill::Solid)
        .last()
        .map_or(i32::MIN, |(y, _)| min_y + y + 1);
    (y - ceiling + 1, water)
}

/// Блок, которым правила материалов заканчиваются безусловно: камень в
/// оверворлде, незеррак в Аду, камень Края. `rule` читает правило по имени.
pub fn default_block(v: &Value, rule: &dyn Fn(&str) -> Option<Value>) -> Option<String> {
    fn walk(v: &Value, rule: &dyn Fn(&str) -> Option<Value>, depth: usize) -> Option<String> {
        if depth > 32 {
            return None;
        }
        if let Some(name) = v.as_str() {
            return walk(&rule(name)?, rule, depth + 1);
        }
        match v["type"].as_str()?.trim_start_matches("minecraft:") {
            "block" => {
                let state = &v["result_state"];
                let name = state.as_str().or_else(|| state["Name"].as_str())?;
                Some(name.to_owned())
            }
            "sequence" => walk(v["sequence"].as_array()?.last()?, rule, depth + 1),
            _ => None,
        }
    }
    walk(v, rule, 0)
}

/// Кэш биомов одного зонального слота.
type BiomeSlotCache = std::sync::Mutex<HashMap<ChunkPos, Option<Arc<[usize]>>>>;

/// Каталог `worldgen` одним файлом: сотня мелких открытий на холодном диске
/// стоит дороже, чем разбор уже прочитанного текста.
const CACHE_DIR: &str = "chunkwake-derived-v2";
const CACHE_FILE: &str = "worldgen.v1.bin";
const CACHE_MAGIC: u32 = 0x434B_5747; // "CKWG"
const CACHE_SCHEMA: u32 = 3;

fn cache_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(CACHE_DIR).join(CACHE_FILE)
}

/// Идентификатор ресурса `namespace:path` (без `:` — `minecraft`): только
/// строчные латинские буквы, цифры и `_-.`, путь может содержать `/`, но без
/// пустых сегментов и `.`/`..`. Иначе файл из JSON датапака мог бы выйти за
/// каталог `data/`.
pub(crate) fn valid_id(id: &str) -> bool {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    valid_part(ns, false) && valid_part(path, true)
}

/// Путь внутри `data/<ns>/...`: сегменты через `/` без `.`/`..`, пустых и
/// заканчивающихся точкой (Windows их отбрасывает).
pub(crate) fn valid_path(path: &str) -> bool {
    valid_part(path, true)
}

fn valid_part(part: &str, slash: bool) -> bool {
    !part.is_empty()
        && part
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.ends_with('.'))
        && part.chars().all(|c| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || matches!(c, '_' | '-' | '.')
                || (slash && c == '/')
        })
}

/// `data/<ns>/<folder>/<path>.<ext>` (без `:` — `minecraft`). `None` — id не
/// прошёл [`valid_id`].
pub(crate) fn data_file(
    data_dir: &Path,
    folder: &str,
    id: &str,
    ext: &str,
) -> Option<std::path::PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    Some(
        data_dir
            .join("data")
            .join(ns)
            .join(folder)
            .join(path)
            .with_extension(ext),
    )
}

/// `data/<ns>/worldgen/<kind>/<path>.json` (без `:` — `minecraft`).
pub(crate) fn worldgen_file(data_dir: &Path, kind: &str, id: &str) -> Option<std::path::PathBuf> {
    data_file(data_dir, &format!("worldgen/{kind}"), id, "json")
}

/// Пространства имён в `data/`, по возрастанию; `minecraft` первым.
pub(crate) fn namespaces(data_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(data_dir.join("data")) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out.sort_by_key(|ns| ns != "minecraft");
    out
}

/// Имена `data/<ns>/<folder>/*.json` как `ns:путь`; `minecraft` первым,
/// затем пространства имён и пути по возрастанию.
pub(crate) fn json_names(data_dir: &Path, folder: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for ns in namespaces(data_dir) {
        let dir = data_dir.join("data").join(&ns).join(folder);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|x| x == "json")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                names.push(stem.to_owned());
            }
        }
        names.sort();
        out.extend(names.into_iter().map(|name| format!("{ns}:{name}")));
    }
    Ok(out)
}

/// `worldgen` целиком из всех пространств имён: `noise_settings`, параметры
/// шумов, функции плотности, правила поверхности, карверы и биомы.
/// Кэш общий: какой файл собирать, выбирает загрузчик.
fn worldgen_text(data_dir: &Path) -> Result<Vec<(String, String)>, String> {
    let data = data_dir.join("data");
    let mut namespaces = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&data) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                namespaces.push(entry.file_name());
            }
        }
    }
    namespaces.sort();
    let mut out = Vec::new();
    for ns in namespaces {
        let ns = ns.to_string_lossy();
        let wg = data.join(ns.as_ref()).join("worldgen");
        if !wg.is_dir() {
            continue;
        }
        for (kind, prefix) in [
            ("noise_settings", "@noise_settings/"),
            ("density_function", "@density_function/"),
            ("noise", "@noise/"),
            ("material_rule", "@material_rule/"),
            ("material_condition", "@material_condition/"),
            ("carver", "@carver/"),
        ] {
            for (name, text) in read_tree(&wg.join(kind), &ns)? {
                out.push((format!("{prefix}{name}"), text));
            }
        }
        // Из биома карверам нужен только список: весь файл в кэш не кладём.
        for (name, text) in read_tree(&wg.join("biome"), &ns)? {
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("biome {name}: {e}"))?;
            let carvers = serde_json::json!({ "carvers": v["carvers"] });
            out.push((format!("@biome/{name}"), carvers.to_string()));
        }
    }
    Ok(out)
}

/// Дерево JSON как тексты: `<ns>:<путь без .json>`. Нет каталога — пусто:
/// пространство имён пака может содержать только часть видов `worldgen`.
fn read_tree(root: &Path, ns: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "json") {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .with_extension("")
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                out.push((format!("{ns}:{rel}"), text));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Кэш `worldgen`; `None` — его нет, он от другой версии или повреждён.
fn read_cache(path: &Path, world_version: i32) -> Option<Vec<(String, String)>> {
    let bytes = std::fs::read(path).ok()?;
    let mut at = 0usize;
    let mut word = || -> Option<u32> {
        let w = bytes.get(at..at + 4)?;
        at += 4;
        Some(u32::from_le_bytes(w.try_into().ok()?))
    };
    let string = |at: &mut usize, bytes: &[u8]| -> Option<String> {
        let n = u32::from_le_bytes(bytes.get(*at..*at + 4)?.try_into().ok()?) as usize;
        *at += 4;
        String::from_utf8(bytes.get(*at..*at + n)?.to_vec())
            .ok()
            .inspect(|_| *at += n)
    };
    if word()? != CACHE_MAGIC || word()? != CACHE_SCHEMA || word()? != world_version as u32 {
        return None;
    }
    let n = word()? as usize;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push((string(&mut at, &bytes)?, string(&mut at, &bytes)?));
    }
    // Кэш старого формата собрали до правил поверхности: без них мир будет
    // голым камнем, поэтому такой файл считаем устаревшим.
    if !out
        .iter()
        .any(|(name, _)| name.starts_with("@material_rule/"))
    {
        return None;
    }
    Some(out)
}

fn write_cache(path: &Path, rows: &[(String, String)], world_version: i32) {
    let mut bytes = Vec::new();
    for w in [
        CACHE_MAGIC,
        CACHE_SCHEMA,
        world_version as u32,
        rows.len() as u32,
    ] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    for (name, text) in rows {
        for s in [name, text] {
            bytes.extend_from_slice(&(s.len() as u32).to_le_bytes());
            bytes.extend_from_slice(s.as_bytes());
        }
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Ограничение кэша биомов на шард. Один чанк — 1536 клеток (24 секции ×
/// 64) байтом в палитру, то есть ~1.5 КиБ; 512 чанков на шард, 32 шарда —
/// ~25 МБ.
const BIOME_CACHE_SHARD: usize = 512;

/// Шардов кэша биомов. Промах стоит ~4 мс климата, поэтому замок должен
/// быть мелким: с одним общим мьютексом все потоки генерации выстраивались
/// в очередь на каждом промахе.
const BIOME_SHARDS: usize = 32;

/// Биомы чанка в кэше: палитра и индекс байтом на клетку. В чанке редко
/// больше десятка биомов, а `u32` на клетку держал бы вчетверо больше.
struct PackedBiomes {
    palette: Vec<u32>,
    cells: Box<[u8]>,
}

impl PackedBiomes {
    /// `None`, если биомов в чанке больше 256 (не бывает, но тогда не кэшируем).
    fn pack(ids: &[u32]) -> Option<Self> {
        let mut palette: Vec<u32> = Vec::new();
        let mut cells = Vec::with_capacity(ids.len());
        let mut last = (u32::MAX, 0u8);
        for &id in ids {
            if id != last.0 {
                let i = match palette.iter().position(|&p| p == id) {
                    Some(i) => i,
                    None if palette.len() < 256 => {
                        palette.push(id);
                        palette.len() - 1
                    }
                    None => return None,
                };
                last = (id, i as u8);
            }
            cells.push(last.1);
        }
        Some(Self {
            palette,
            cells: cells.into(),
        })
    }

    fn unpack(&self) -> Arc<[u32]> {
        self.cells
            .iter()
            .map(|&i| self.palette[i as usize])
            .collect()
    }
}

fn biome_shard(cx: i32, cz: i32) -> usize {
    ((cx.wrapping_mul(73_856_093) ^ cz.wrapping_mul(19_349_663)) as u32 as usize) % BIOME_SHARDS
}

impl Generator {
    /// `data_dir` — корень сгенерированных данных (с `data/minecraft/worldgen`).
    pub fn load(data_dir: &Path, seed: i64) -> Result<Self, String> {
        Self::load_with_version(data_dir, seed, None)
    }

    /// То же, но `world_version` позволяет переиспользовать кэш `worldgen`:
    /// без него дерево JSON читается заново на каждый запуск.
    /// Собирает `minecraft:overworld`.
    pub fn load_with_version(
        data_dir: &Path,
        seed: i64,
        world_version: Option<i32>,
    ) -> Result<Self, String> {
        Self::load_settings(data_dir, seed, world_version, "minecraft:overworld")
    }

    /// Как [`Self::load_with_version`], но `settings` — имя `noise_settings`
    /// (`minecraft:overworld`, `minecraft:large_biomes`, `minecraft:amplified`).
    pub fn load_settings(
        data_dir: &Path,
        seed: i64,
        world_version: Option<i32>,
        settings: &str,
    ) -> Result<Self, String> {
        let settings_name = if settings.contains(':') {
            settings.to_owned()
        } else {
            format!("minecraft:{settings}")
        };
        let rows = match world_version.and_then(|v| read_cache(&cache_path(data_dir), v)) {
            Some(rows) => rows,
            None => {
                let rows = worldgen_text(data_dir)?;
                if let Some(v) = world_version {
                    write_cache(&cache_path(data_dir), &rows, v);
                }
                rows
            }
        };
        let mut settings_files = HashMap::new();
        let mut registry = HashMap::new();
        let mut noises = HashMap::new();
        let mut rules = HashMap::new();
        let mut conditions = HashMap::new();
        let mut carver_files = HashMap::new();
        let mut biome_files = HashMap::new();
        for (name, text) in rows {
            let value: Value =
                serde_json::from_str(&text).map_err(|e| format!("worldgen {name}: {e}"))?;
            if let Some(id) = name.strip_prefix("@noise_settings/") {
                settings_files.insert(id.to_owned(), value);
            } else if let Some(id) = name.strip_prefix("@noise/") {
                noises.insert(id.to_owned(), NormalNoise::from_json(&value)?);
            } else if let Some(id) = name.strip_prefix("@density_function/") {
                registry.insert(id.to_owned(), value);
            } else if let Some(id) = name.strip_prefix("@material_rule/") {
                rules.insert(id.to_owned(), value);
            } else if let Some(id) = name.strip_prefix("@material_condition/") {
                conditions.insert(id.to_owned(), value);
            } else if let Some(id) = name.strip_prefix("@carver/") {
                carver_files.insert(id.to_owned(), value);
            } else if let Some(id) = name.strip_prefix("@biome/") {
                biome_files.insert(id.to_owned(), value);
            }
        }
        let settings = settings_files
            .remove(&settings_name)
            .ok_or_else(|| format!("worldgen: no noise settings {settings_name}"))?;
        let mut g = Self::assemble(
            data_dir, seed, settings, registry, noises, rules, conditions,
        )?;
        g.bind_carvers(&carver_files, &biome_files)?;
        Ok(g)
    }

    /// Карверы и их списки по биомам. Карвер, на который ссылается хоть один
    /// биом, обязан разбираться: молча пропущенный дал бы мир без пещер.
    fn bind_carvers(
        &mut self,
        files: &HashMap<String, Value>,
        biomes: &HashMap<String, Value>,
    ) -> Result<(), String> {
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut names: Vec<&String> = biomes.keys().collect();
        names.sort();
        for biome in names {
            let list = match &biomes[biome]["carvers"] {
                Value::String(one) => vec![one.clone()],
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect(),
                _ => Vec::new(),
            };
            let mut ids = Vec::with_capacity(list.len());
            for name in list {
                let id = match index.get(&name) {
                    Some(&i) => i,
                    None => {
                        let file = files
                            .get(&name)
                            .ok_or_else(|| format!("biome {biome}: no carver {name}"))?;
                        let c = carver::Carver::parse(file, self.min_y, self.height)
                            .map_err(|e| format!("carver {name}: {e}"))?;
                        self.carvers.push(c);
                        index.insert(name, self.carvers.len() - 1);
                        self.carvers.len() - 1
                    }
                };
                ids.push(id);
            }
            self.biome_carvers.insert(biome.clone(), ids);
        }
        Ok(())
    }

    fn assemble(
        data_dir: &Path,
        seed: i64,
        settings: Value,
        registry: HashMap<String, Value>,
        noises: HashMap<String, NormalNoise>,
        rules: HashMap<String, Value>,
        conditions: HashMap<String, Value>,
    ) -> Result<Self, String> {
        // `RandomState.create`: при `legacy_random_source` (Нижний мир, Край)
        // фабрика — `LegacyPositionalRandomFactory`, иначе Xoroshiro.
        let legacy = settings["legacy_random_source"].as_bool().unwrap_or(false);
        let world = Positional::from_seed(seed, legacy);
        // Плотности жил берутся из того же каталога, что рельеф: копия нужна,
        // потому что компилятор забирает реестр себе.
        let density_values = registry.clone();
        let noise_params = noises.clone();
        let mut c = Compiler::with_legacy(registry, noises, world, legacy, seed);
        let mut get = |v: &Value| Df::parse(v).and_then(|d| c.sampler(&d));
        // `aquifers` у Нижнего мира и Края нет: там `Aquifer.createDisabled`,
        // а `barrier` и остальные функции роутера называются иначе.
        let aquifer = match &settings["aquifers"] {
            Value::Null => None,
            aq => Some(Samplers {
                barrier: get(&aq["barrier"])?,
                floodedness: get(&aq["fluid_level_floodedness"])?,
                spread: get(&aq["fluid_level_spread"])?,
                lava: get(&aq["lava"])?,
                exclusion: get(&aq["exclusion"])?,
                surface: get(&aq["surface_level"])?,
            }),
        };
        let final_density = get(&settings["noise_router"]["final_density"])?;
        // Оси климата из роутера: `humidity` там называется `vegetation`,
        // `continentalness` — `continents`, `weirdness` — `ridges`.
        let mut climate = Vec::with_capacity(6);
        // Имя плотности в `spawn_target` → номер оси. Ключи роутера
        // (`temperature`, `vegetation`, …) — это те же имена.
        let mut climate_names: HashMap<String, usize> = HashMap::new();
        for axis in biome::AXES {
            let key = match axis {
                "humidity" => "vegetation",
                "continentalness" => "continents",
                "weirdness" => "ridges",
                other => other,
            };
            // Номер оси — по порядку `AXES`, а не по числу записей в карте.
            let index = climate.len();
            climate_names.insert(format!("minecraft:overworld/{key}"), index);
            climate_names.insert(format!("minecraft:nether/{key}"), index);
            climate.push(get(&settings["noise_router"][key])?);
        }
        let climate: [Arc<S>; 6] = climate.try_into().expect("six climate axes");
        // `read_biomes`: у Ада свой пресет (`Preset.NETHER`), в `biomes.csv`
        // лежит только оверворлд.
        // Край узнаём по основному блоку: у Ада те же высоты и тот же
        // `legacy_random_source`, но незеррак.
        let end = default_block(&settings["material_rule"], &|name| rules.get(name).cloned())
            .is_some_and(|name| name == "minecraft:end_stone");
        let biomes = if end {
            biome::BiomeSource::end()
        } else if settings["legacy_random_source"].as_bool().unwrap_or(false)
            && settings["noise"]["min_y"].as_i64() == Some(0)
            && settings["noise"]["height"].as_i64() == Some(128)
        {
            biome::BiomeSource::nether()
        } else {
            read_biomes(data_dir)?
        };
        // Предварительная поверхность и стадия поверхности.
        let preliminary = get(&settings["noise_router"]["chunk_surface_level"])?;
        // Плотности жил: сначала четыре оверворлда (их индексы уже в правилах),
        // затем имена из выбранного `surface_rule`, если они другие.
        let surface_choice = surface_choice(&settings, &rules);
        let mut vein_names = default_vein_names();
        if let Some(rule) = rules.get("minecraft:overworld") {
            collect_vein_names(rule, &mut vein_names);
        }
        if let Some(rule) = rules.get("minecraft:nether") {
            collect_vein_names(rule, &mut vein_names);
        }
        match &surface_choice {
            SurfaceChoice::Inline(rule) => collect_vein_names(rule, &mut vein_names),
            SurfaceChoice::Named(id) => {
                if let Some(rule) = rules.get(id) {
                    collect_vein_names(rule, &mut vein_names);
                }
            }
        }
        let mut densities = Vec::with_capacity(vein_names.len());
        for name in &vein_names {
            let value = density_values
                .get(name)
                .cloned()
                .ok_or_else(|| format!("no density function {name}"))?;
            densities.push(get(&value)?);
        }
        let int = |v: &Value| v.as_i64().map(|x| x as i32);
        let min_y = int(&settings["noise"]["min_y"]).ok_or("noise_settings: no min_y")?;
        let height = int(&settings["noise"]["height"]).ok_or("noise_settings: no height")?;
        // `spawn_target`: точки, по которым ванила ищет спавн мира.
        let mut spawn_target: Vec<Vec<(String, i64, i64)>> = Vec::new();
        for point in settings["spawn_target"].as_array().into_iter().flatten() {
            let mut list = Vec::new();
            for (name, range) in point.as_object().into_iter().flatten() {
                let (Some(lo), Some(hi)) = (
                    range.get(0).and_then(Value::as_f64),
                    range.get(1).and_then(Value::as_f64),
                ) else {
                    continue;
                };
                list.push((
                    name.clone(),
                    biome::quantize(lo as f32),
                    biome::quantize(hi as f32),
                ));
            }
            if !list.is_empty() {
                spawn_target.push(list);
            }
        }
        // Шумы поверхности: параметры уже прочитаны из `worldgen/noise`.
        let mut surface_noise_params = HashMap::new();
        for (name, params) in &noise_params {
            surface_noise_params.insert(name.clone(), params.clone());
        }
        Ok(Self {
            end,
            min_y,
            height,
            spawn_target,
            sea_level: int(&settings["sea_level"]).ok_or("noise_settings: no sea_level")?,
            // `default_fluid`: в Аду `minecraft:lava`, иначе `minecraft:water`.
            default_fluid: if settings["default_fluid"]
                .as_str()
                .is_some_and(|n| n.contains("lava"))
            {
                Fluid::Lava
            } else {
                Fluid::Water
            },
            final_density,
            aquifer,
            aquifer_random: world.from_hash_of("minecraft:aquifer").fork_positional(),
            climate,
            climate_names,
            biomes,
            preliminary,
            rules,
            conditions,
            densities,
            // `MaterialSystem.noiseRandom` — сама позиционная фабрика мира
            // (`RandomState.random`), без отдельной ветки по имени.
            random: world,
            // Параметры шумов: движок собирается при первом запросе стадии.
            surface_noise_params,
            world,
            seed,
            carvers: Vec::new(),
            biome_carvers: HashMap::new(),
            source_biomes: (0..BIOME_SHARDS)
                .map(|_| std::sync::Mutex::new(HashMap::new()))
                .collect(),
            zoom_seed: biome::zoom_seed(seed),
            biome_cache: (0..BIOME_SHARDS)
                .map(|_| std::sync::Mutex::new(HashMap::new()))
                .collect(),
            fixed_biome: None,
            fixed_biome_id: None,
            vein_names,
            surface_choice,
        })
    }

    /// Заполнить чанк шумом (`NoiseBasedChunkGenerator.doFill`). Индекс —
    /// `((y - min_y) * 16 + z) * 16 + x`.
    pub fn fill(&self, cx: i32, cz: i32) -> Vec<Fill> {
        self.terrain(cx, cz).fills
    }

    /// То же, что [`Self::fill`], но с акифером для стадии карверов.
    pub fn terrain(&self, cx: i32, cz: i32) -> Terrain<'_> {
        self.terrain_beard(cx, cz, &feature::structure::Beard::default())
    }

    /// Рельеф с добавкой `beard_thin` к финальной плотности, до акифера.
    pub(crate) fn terrain_beard(
        &self,
        cx: i32,
        cz: i32,
        beard: &feature::structure::Beard,
    ) -> Terrain<'_> {
        let t0 = std::time::Instant::now();
        let v = Volume::blocks([16, self.height, 16], [cx * 16, self.min_y, cz * 16]);
        let mut ctx = Ctx::default();
        let mut aquifer = Aquifer::new(
            self.aquifer.as_ref(),
            self.aquifer_random,
            self.sea_level,
            self.default_fluid,
            &mut ctx,
            &v,
        );
        let mut density = vec![0f32; v.len()];
        self.final_density.volume(&mut ctx, &mut density, &v);
        let t_density = t0.elapsed().as_secs_f64() * 1000.0;
        let mut out = vec![Fill::Air; v.len()];
        let mut fluid_posts = Vec::new();
        let mut sums = Vec::new();
        for z in 0..16 {
            for x in 0..16 {
                let (bx, bz) = (v.block_x(x), v.block_z(z));
                let from = v.index(x, 0, z);
                let column = &mut density[from..from + self.height as usize];
                if !beard.is_empty() {
                    beard.add_column(bx, bz, self.min_y, column, &mut sums);
                }
                let top = aquifer.open_above(column, |y, fluid| {
                    out[((y * 16 + z) * 16 + x) as usize] = match fluid {
                        None => Fill::Solid,
                        Some(Fluid::Water) => Fill::Liquid,
                        Some(Fluid::Lava) => Fill::Lava,
                        Some(Fluid::Air) => Fill::Air,
                    };
                });
                for y in (0..top).rev() {
                    let by = v.block_y(y);
                    let d = column[y as usize];
                    let found = aquifer.substance(&mut ctx, bx, by, bz, d as f64);
                    if aquifer.should_schedule && matches!(found, Some(Fluid::Water | Fluid::Lava))
                    {
                        fluid_posts.push([bx, by, bz]);
                    }
                    let fill = match found {
                        None => Fill::Solid,
                        // `globalFluidPicker`: `default_fluid` настроек, а не
                        // всегда вода — в Аду это лава.
                        Some(Fluid::Water) => Fill::Liquid,
                        Some(Fluid::Lava) => Fill::Lava,
                        Some(Fluid::Air) => Fill::Air,
                    };
                    out[((y * 16 + z) * 16 + x) as usize] = fill;
                }
            }
        }
        if prof() {
            let total = t0.elapsed().as_secs_f64() * 1000.0;
            let corners = density::CORNERS.with(|c| c.replace(0.0));
            eprintln!(
                "  рельеф: плотность {t_density:.2} (углы {corners:.2}) | акифер {:.2} мс",
                total - t_density
            );
        }
        Terrain {
            fills: out,
            fluid_posts,
            ctx,
            aquifer,
            cx,
            cz,
        }
    }

    /// Один столбец шума с акифером (`iterateNoiseColumn`): объём 1×высота×1,
    /// как у ванильных `getBaseHeight` и `getBaseColumn`. Акифер строится по
    /// этому же объёму, поэтому его `skipSamplingAboveY` — столбца, а не чанка.
    /// Индекс — `y - min_y`.
    pub(crate) fn column_fills(&self, x: i32, z: i32) -> Vec<Fill> {
        let v = Volume::blocks([1, self.height, 1], [x, self.min_y, z]);
        let mut ctx = Ctx::default();
        let mut aquifer = Aquifer::new(
            self.aquifer.as_ref(),
            self.aquifer_random,
            self.sea_level,
            self.default_fluid,
            &mut ctx,
            &v,
        );
        let mut density = vec![0f32; v.len()];
        self.final_density.volume(&mut ctx, &mut density, &v);
        let mut out = vec![Fill::Air; self.height as usize];
        for y in (0..self.height).rev() {
            let by = v.block_y(y);
            let d = density[v.index(0, y, 0)];
            out[y as usize] = match aquifer.substance(&mut ctx, x, by, z, d as f64) {
                None => Fill::Solid,
                Some(Fluid::Water) => Fill::Liquid,
                Some(Fluid::Lava) => Fill::Lava,
                Some(Fluid::Air) => Fill::Air,
            };
        }
        out
    }

    /// Карверы чанка-источника по биому в квартовой клетке его угла на y=0
    /// (`getBiomeGenerationSettingsForCarver`).
    fn source_carvers(&self, sx: i32, sz: i32) -> Option<Arc<[usize]>> {
        if let Some(name) = &self.fixed_biome {
            return self
                .biome_carvers
                .get(name)
                .filter(|l| !l.is_empty())
                .map(|l| Arc::from(l.as_slice()));
        }
        let shard = &self.source_biomes[biome_shard(sx, sz)];
        if let Some(hit) = shard.lock().unwrap().get(&(sx, sz)) {
            return hit.clone();
        }
        let p = self.climate_at(sx * 4, 0, sz * 4);
        let mut q = [0i64; 6];
        for (q, v) in q.iter_mut().zip(&p) {
            *q = biome::quantize(*v);
        }
        let found = self
            .biomes
            .name(&q)
            .and_then(|n| self.biome_carvers.get(n))
            .filter(|l| !l.is_empty())
            .map(|l| Arc::from(l.as_slice()));
        let mut cache = shard.lock().unwrap();
        // Кэш ограничен: игрок, улетевший далеко, не должен копить его вечно.
        if cache.len() > 1 << 12 {
            cache.clear();
        }
        cache.insert((sx, sz), found.clone());
        found
    }

    /// Маска вырезов чанка (`generateCarvers`): карверы всех чанков в
    /// радиусе 8. Верхние 7 блоков мира защищены, как у не обновляемого чанка.
    pub fn carving_mask(&self, cx: i32, cz: i32) -> Option<carver::Mask> {
        if self.carvers.is_empty() || (self.fixed_biome.is_none() && self.biomes.is_empty()) {
            return None;
        }
        let max_y = self.min_y + self.height - 1 - 7;
        let mut mask = carver::Mask::new(self.min_y + 1, max_y);
        let mut r = random::Legacy::new(0);
        for dx in -8..=8 {
            for dz in -8..=8 {
                let (sx, sz) = (cx + dx, cz + dz);
                let Some(list) = self.source_carvers(sx, sz) else {
                    continue;
                };
                for (index, &id) in list.iter().enumerate() {
                    let c = &self.carvers[id];
                    r.set_large_feature_seed(self.seed.wrapping_add(index as i64), sx, sz);
                    if c.is_start(&mut r) {
                        c.carve(&mut r, cx, cz, sx, sz, self.min_y, self.height, &mut mask);
                    }
                }
            }
        }
        (!mask.is_empty()).then_some(mask)
    }

    /// `applyCarvingMask`: вырез по маске с заливкой акифером. Индекс
    /// `states` — как у [`Self::fill`]. `top(состояния, x, y, z, под_жидкостью)` —
    /// `topMaterial` поверхности для земли под вырезанной травой.
    pub fn carve(
        &self,
        terrain: &mut Terrain,
        mask: &carver::Mask,
        b: &CarveBlocks,
        states: &mut [u32],
        mut top: impl FnMut(&mut [u32], [usize; 2], i32, i32, i32) -> Option<u32>,
    ) {
        let (bx0, bz0) = (terrain.cx * 16, terrain.cz * 16);
        let min_y = self.min_y;
        let height = self.height;
        let at = |x: usize, y: i32, z: usize| ((y - min_y) as usize * 16 + z) * 16 + x;
        mask.visit(|x, z, bottom, top_y| {
            // Верхний блок столбца вырезан, и ниже пока вырезано всё: первая
            // уцелевшая земля становится поверхностью.
            let mut open = false;
            for wy in (min_y.max(bottom - 1)..=top_y).rev() {
                let i = at(x, wy, z);
                if terrain.fills[i] != Fill::Solid {
                    open &= wy >= bottom;
                    continue;
                }
                let fluid = (wy >= bottom && states[i] != b.bedrock)
                    .then(|| {
                        let (bx, bz) = (bx0 + x as i32, bz0 + z as i32);
                        terrain.aquifer.substance(&mut terrain.ctx, bx, wy, bz, 0.0)
                    })
                    .flatten();
                if let Some(fluid) = fluid {
                    open |=
                        wy + 1 >= min_y + height || terrain.fills[at(x, wy + 1, z)] != Fill::Solid;
                    states[i] = match fluid {
                        Fluid::Air => b.air,
                        Fluid::Water => b.water,
                        Fluid::Lava => b.lava,
                    };
                    if terrain.aquifer.should_schedule && fluid != Fluid::Air {
                        terrain
                            .fluid_posts
                            .push([bx0 + x as i32, wy, bz0 + z as i32]);
                    }
                    continue;
                }
                if std::mem::take(&mut open) && states[i] == b.dirt {
                    let (below, water) = column_context(&terrain.fills, x, wy - min_y, z, min_y);
                    if let Some(state) = top(states, [x, z], wy, below, water) {
                        states[i] = state;
                    }
                }
            }
        });
    }

    /// Финальная плотность в точке (`final_density` без акуифера). Нужна
    /// сверке с ванилью: по знаку видно, камень там или жидкость.
    pub fn debug_density(&self, x: i32, y: i32, z: i32) -> f32 {
        let mut ctx = Ctx::default();
        self.final_density.value(&mut ctx, x, y, z)
    }

    /// Плотность из объёма чанка (как её видит `doFill`): с интерполяцией
    /// `interpolated`, в отличие от точечного [`Self::debug_density`].
    pub fn debug_volume_density(&self, cx: i32, cz: i32, x: i32, y: i32, z: i32) -> Option<f32> {
        let v =
            crate::volume::Volume::blocks([16, self.height, 16], [cx * 16, self.min_y, cz * 16]);
        let mut ctx = Ctx::default();
        let mut buf = vec![0f32; v.len()];
        self.final_density.volume(&mut ctx, &mut buf, &v);
        let lx = x - cx * 16;
        let lz = z - cz * 16;
        let ly = y - self.min_y;
        if !(0..16).contains(&lx) || !(0..16).contains(&lz) || !(0..self.height).contains(&ly) {
            return None;
        }
        Some(buf[v.index(lx, ly, lz)])
    }

    /// `Aquifer.Config` этого мира: `None` — акуиферов нет.
    pub fn aquifers(&self) -> Option<&aquifer::Samplers> {
        self.aquifer.as_ref()
    }

    /// Отладка границ акуифера для чанка: `skip_above_y` и сетка.
    pub fn debug_aquifer_skip(&self, cx: i32, cz: i32) -> String {
        let Some(s) = self.aquifer.as_ref() else {
            return "no aquifers".into();
        };
        let v =
            crate::volume::Volume::blocks([16, self.height, 16], [cx * 16, self.min_y, cz * 16]);
        let mut ctx = Ctx::default();
        let aq = aquifer::Aquifer::new(
            Some(s),
            self.aquifer_random,
            self.sea_level,
            self.default_fluid,
            &mut ctx,
            &v,
        );
        format!("skip_above_y {} (для чанка {cx},{cz})", aq.skip_above())
    }

    /// Входы акуифера в точке: плотность, `chunk_surface_level`, barrier,
    /// floodedness, spread, lava, exclusion. Нужна сверке с ванилью.
    pub fn debug_aquifer(&self, x: i32, y: i32, z: i32) -> [f32; 7] {
        let mut ctx = Ctx::default();
        let d = self.final_density.value(&mut ctx, x, y, z);
        let Some(s) = self.aquifer.as_ref() else {
            return [d, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        };
        // Ровно те же координаты, что сэмплирует выгрузка ванили: так
        // сравниваются сами функции шума, без пересчёта сеток акуифера.
        [
            d,
            s.surface.value(&mut ctx, x, y, z),
            s.barrier.value(&mut ctx, x, y, z),
            s.floodedness.value(&mut ctx, x, y, z),
            s.spread.value(&mut ctx, x, y, z),
            s.lava.value(&mut ctx, x, y, z),
            s.exclusion.value(&mut ctx, x, y, z),
        ]
    }

    /// `NoiseSpawnFinder.findSpawnPosition`: точка спавна мира. Первый
    /// кандидат — `(0, 0)`, затем два радиальных прохода с шагом 512 и 32.
    pub fn spawn_position(&self) -> Option<[i32; 3]> {
        if self.spawn_target.is_empty() {
            return None;
        }
        let mut best = self.spawn_fitness(0, 0);
        // `radialSearch` вызывается дважды, и второй проход начинает от
        // лучшей точки первого: `searchOrigin = this.result.location()`.
        for (max_radius, step) in [(2048.0f32, 512.0f32), (512.0f32, 32.0f32)] {
            let origin = (best.1, best.2);
            let mut angle = 0.0f32;
            let mut radius = step;
            while radius <= max_radius {
                let x = origin.0 + (angle.sin() as f64 * radius as f64) as i32;
                let z = origin.1 + (angle.cos() as f64 * radius as f64) as i32;
                let candidate = self.spawn_fitness(x, z);
                if candidate < best {
                    best = candidate;
                }
                angle += step / radius;
                if angle as f64 > std::f64::consts::PI * 2.0 {
                    angle = 0.0;
                    radius += step;
                }
            }
        }
        Some([best.1, 0, best.2])
    }

    /// `NoiseSpawnFinder.getSpawnPositionAndFitness`: меньше — лучше.
    /// Возвращает `(фитнес, x, z)`.
    fn spawn_fitness(&self, x: i32, z: i32) -> (i64, i32, i32) {
        let qx = (x >> 2) << 2;
        let qz = (z >> 2) << 2;
        let mut ctx = Ctx::default();
        let mut min = i64::MAX;
        for point in &self.spawn_target {
            let mut fitness = 0i64;
            for (name, lo, hi) in point {
                let Some(&index) = self.climate_names.get(name) else {
                    continue;
                };
                let value = biome::quantize(self.climate[index].value(&mut ctx, qx, 0, qz));
                // `Parameter.distance`: верхняя граница в диапазон не входит.
                let d = if value >= *hi {
                    value - hi + 1
                } else if value < *lo {
                    lo - value
                } else {
                    0
                };
                fitness += d * d;
            }
            min = min.min(fitness);
        }
        let with_distance = min
            .saturating_mul(2048 * 2048)
            .saturating_add((x as i64) * (x as i64) + (z as i64) * (z as i64));
        (with_distance, x, z)
    }

    /// `chunk_surface_level` по квартовой сетке 4×4: по одному значению на    /// клетку столбца, как интерполяция ванили.
    pub fn preliminary(&self, cx: i32, cz: i32) -> Vec<f32> {
        // Как `MaterialRuleContext.preliminarySurfaceVolume`: объём 16×1×16
        // с шагом 1 в y=0, значение на каждый блок столбца.
        let v = Volume::new([16, 1, 16], [cx * 16, 0, cz * 16], [1, 1, 1]);
        let mut ctx = Ctx::default();
        let mut buf = vec![0f32; v.len()];
        self.preliminary.volume(&mut ctx, &mut buf, &v);
        buf
    }

    /// Файлы правил поверхности и условий: их компилирует сервер, у которого
    /// есть реестр блоков (имя состояния → ID).
    pub fn surface_files(&self) -> (&HashMap<String, Value>, &HashMap<String, Value>) {
        (&self.rules, &self.conditions)
    }

    /// Плотности жил в порядке [`surface::Vein`].
    pub fn vein_densities(&self) -> &[Arc<S>] {
        &self.densities
    }

    /// Случайность стадии поверхности: столбцы и имена (`deepslate`).
    pub fn surface_random(&self) -> Positional {
        self.random
    }

    /// Есть ли правила поверхности в загруженных данных.
    pub fn has_surface(&self) -> bool {
        !self.rules.is_empty()
    }

    /// Шумы правил поверхности в порядке, который ожидает [`surface::Stage`].
    /// Список берётся из самих правил: ванила ссылается и на `surface_swamp`,
    /// и на шумы айсбергов, которых в фиксированном перечне не было.
    pub fn surface_noises(&self) -> Vec<(String, Arc<noise::Stack>)> {
        let mut names: Vec<String> = Vec::new();
        for rule in self.rules.values().chain(self.conditions.values()) {
            collect_noises(rule, &mut names);
        }
        if let SurfaceChoice::Inline(rule) = &self.surface_choice {
            collect_noises(rule, &mut names);
        }
        // `bandlands` берёт этот шум кодом, в файлах правил его имени нет.
        names.push("minecraft:clay_bands_offset".to_owned());
        names.sort();
        names.dedup();
        // `surface` и `surface_secondary` нужны всегда: стадия берёт их по
        // индексам 0 и 1 — для глубины поверхности и вторичного шума.
        for first in ["minecraft:surface", "minecraft:surface_secondary"] {
            names.retain(|n| n != first);
        }
        names.insert(0, "minecraft:surface_secondary".to_owned());
        names.insert(0, "minecraft:surface".to_owned());
        names
            .into_iter()
            .filter_map(|n| {
                let params = self.surface_noise_params.get(&n)?;
                Some((
                    n.clone(),
                    Arc::new(noise::instantiate(params, &self.world, &n)),
                ))
            })
            .collect()
    }

    /// `default_fluid` настроек шума — лава (Нижний мир).
    pub fn lava_sea(&self) -> bool {
        matches!(self.default_fluid, Fluid::Lava)
    }

    /// Шум реестра `worldgen/noise` по имени (`RandomState.getOrCreateNoise`).
    pub fn surface_noise(&self, name: &str) -> Option<Arc<noise::Stack>> {
        let params = self.surface_noise_params.get(name)?;
        Some(Arc::new(noise::instantiate(params, &self.world, name)))
    }

    /// Привязка имён биомов из `biomes.csv` к сетевым ID этого сервера.
    pub fn bind_biomes(&mut self, ids: HashMap<String, u32>) {
        self.biomes.bind(ids);
    }

    /// Подменить таблицу `MultiNoiseBiomeSource` из `"biomes"` пресета
    /// датапака (CSV в формате `reports/biomes.csv`).
    pub fn set_biome_text(&mut self, text: &str) -> Result<(), String> {
        self.biomes = biome::BiomeSource::parse(text)?;
        Ok(())
    }

    /// `single_biome_surface`: каждая клетка — этот биом, климат его не выбирает.
    pub fn set_fixed_biome(
        &mut self,
        name: &str,
        ids: &HashMap<String, u32>,
    ) -> Result<(), String> {
        let id = *ids
            .get(name)
            .ok_or_else(|| format!("biome {name} is not in the registry"))?;
        self.fixed_biome = Some(name.to_owned());
        self.fixed_biome_id = Some(id);
        Ok(())
    }

    pub fn fixed_biome(&self) -> Option<&str> {
        self.fixed_biome.as_deref()
    }
    pub fn has_biomes(&self) -> bool {
        !self.biomes.is_empty()
    }

    /// Биомы источника в порядке `possibleBiomes()`: первое появление в
    /// списке точек климата.
    pub fn biome_order(&self) -> Vec<String> {
        self.biomes.names()
    }

    /// Биомы, чьи фичи грузит декорация: один фиксированный или все климатические.
    pub fn feature_biomes(&self) -> Vec<String> {
        if let Some(name) = &self.fixed_biome {
            return vec![name.clone()];
        }
        self.biome_order()
    }

    /// Имена плотностей жил в порядке [`Self::vein_densities`].
    pub fn vein_names(&self) -> &[String] {
        &self.vein_names
    }

    /// Имя правила поверхности или встроенный объект настроек.
    pub fn surface_rule(&self) -> Result<(&str, Option<&Value>), String> {
        match &self.surface_choice {
            SurfaceChoice::Named(id) => Ok((id, None)),
            SurfaceChoice::Inline(rule) => Ok(("@selected", Some(rule))),
        }
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// Биомы чанка по клеткам 4×4×4 (`ChunkGenerator.createBiomes`): по 64 на
    /// секцию, индекс внутри секции `x + 4*z + 16*y`, как у палитры биомов.
    /// `None` — климатические данные не выгружены, мир остаётся одним биомом.
    pub fn biomes(&self, cx: i32, cz: i32) -> Option<Vec<u32>> {
        self.cached_biomes(cx, cz).map(|b| b.to_vec())
    }

    fn cached_biomes(&self, cx: i32, cz: i32) -> Option<Arc<[u32]>> {
        let shard = &self.biome_cache[biome_shard(cx, cz)];
        let hit = shard.lock().unwrap().get(&(cx, cz)).cloned();
        if let Some(hit) = hit {
            return Some(hit.unpack());
        }
        // Считаем без замка: климат дорогой, держать его под общим мьютексом
        // значит сериализовать все потоки генерации.
        let ids: Arc<[u32]> = self.compute_biomes(cx, cz)?.into();
        let mut cache = shard.lock().unwrap();
        if cache.len() >= BIOME_CACHE_SHARD {
            let drop: Vec<(i32, i32)> = cache.keys().take(BIOME_CACHE_SHARD / 2).copied().collect();
            for k in drop {
                cache.remove(&k);
            }
        }
        if let Some(packed) = PackedBiomes::pack(&ids) {
            cache.insert((cx, cz), Arc::new(packed));
        }
        Some(ids)
    }

    fn compute_biomes(&self, cx: i32, cz: i32) -> Option<Vec<u32>> {
        if let Some(id) = self.fixed_biome_id {
            let cells = (self.height / 4) as usize * 16;
            return Some(vec![id; cells]);
        }
        if self.end {
            // Все клетки чанка смотрят в одну точку и одинаковы по высоте:
            // `end/islands` от `y` не зависит.
            let id = self.biomes.id_of(self.end_biome(cx * 4, 0, cz * 4))?;
            let cells = (self.height / 4) as usize * 16;
            return Some(vec![id; cells]);
        }
        let points = self.climate(cx, cz)?;
        let mut ids = vec![u32::MAX; points.len()];
        let mut hint = None;
        let mut names: Vec<(usize, u32)> = Vec::new();
        // `LevelChunkSection.fillBiomesFromNoise`: секции снизу вверх, внутри
        // x, y, z. Порядок важен: ничью `Climate.RTree` решает `lastResult` —
        // ответ предыдущего запроса.
        for sy in 0..points.len() / 64 {
            for qx in 0..4 {
                for qy in 0..4 {
                    for qz in 0..4 {
                        let at = sy * 64 + qy * 16 + qz * 4 + qx;
                        let mut q = [0i64; 6];
                        for (q, v) in q.iter_mut().zip(&points[at]) {
                            *q = biome::quantize(*v);
                        }
                        hint = self.biomes.find_from(&q, hint);
                        ids[at] = hint.map_or(u32::MAX, |h| {
                            if let Some(&(_, id)) = names.iter().find(|(p, _)| *p == h) {
                                return id;
                            }
                            let id = self.biomes.id_of(h).unwrap_or(u32::MAX);
                            names.push((h, id));
                            id
                        });
                    }
                }
            }
        }
        Some(ids)
    }

    /// Сырой климат чанка по квартовой решётке (шаг 4 блока), в порядке клеток
    /// секции. `None` — климатических данных нет. Для сверки с ванилью.
    pub fn climate(&self, cx: i32, cz: i32) -> Option<Vec<[f32; 6]>> {
        if self.biomes.is_empty() {
            return None;
        }
        let quarters = self.height / 4;
        // Шаг 4 блока — квартовая решётка ванили (`QuartPos.toBlock`).
        let v = Volume::new([4, quarters, 4], [cx * 16, self.min_y, cz * 16], [4, 4, 4]);
        let mut ctx = Ctx::default();
        let mut axes = Vec::with_capacity(6);
        for s in &self.climate {
            let mut buf = vec![0f32; v.len()];
            s.volume(&mut ctx, &mut buf, &v);
            axes.push(buf);
        }
        let mut points = vec![[0f32; 6]; v.len()];
        for qy in 0..quarters as usize {
            for qz in 0..4usize {
                for qx in 0..4usize {
                    let i = v.index(qx as i32, qy as i32, qz as i32);
                    // Индекс клетки секции: `x + 4*z + 16*y`.
                    let at = qy * 16 + qz * 4 + qx;
                    for (axis, buf) in axes.iter().enumerate() {
                        points[at][axis] = buf[i];
                    }
                }
            }
        }
        Some(points)
    }

    /// Климат в одной квартовой клетке без кэшей чанка
    /// (`BiomeSource.createUncachedResolver`): так ванила берёт биом карвера.
    pub fn climate_at(&self, qx: i32, qy: i32, qz: i32) -> [f32; 6] {
        let mut ctx = Ctx::default();
        let mut p = [0f32; 6];
        for (p, s) in p.iter_mut().zip(&self.climate) {
            *p = s.value(&mut ctx, qx * 4, qy * 4, qz * 4);
        }
        p
    }

    /// Биом блока, как его видит стадия поверхности (`BiomeManager.getBiome`):
    /// клетка выбирается с «дрожанием» и может лежать в соседнем чанке.
    /// `own` — биомы этого чанка по [`Self::biomes`], `memo` — кэш соседних
    /// клеток на время одного чанка.
    #[allow(clippy::too_many_arguments)]
    pub fn zoomed_biome(
        &self,
        cx: i32,
        cz: i32,
        own: &[u32],
        x: i32,
        y: i32,
        z: i32,
        memo: &mut BiomeMemo,
    ) -> u32 {
        // `ChunkAccess.getBiome` прижимает к границам мира саму высоту, до
        // «дрожания». Ад и Край выше своего шума: там мир кончается на 256.
        let y = y.clamp(self.min_y, (self.min_y + self.height).max(256) - 1);
        let min_q = self.min_y >> 2;
        let max_q = min_q + (self.height >> 2) - 1;
        let mut cell = |qx: i32, qy: i32, qz: i32| {
            let qy = qy.clamp(min_q, max_q);
            let i = ((qy - min_q) * 16 + (qz & 3) * 4 + (qx & 3)) as usize;
            if qx >> 2 == cx && qz >> 2 == cz {
                return own.get(i).copied().unwrap_or(0);
            }
            let (dx, dz) = ((qx >> 2) - cx, (qz >> 2) - cz);
            let slot = &mut memo.near[((dz + 1) * 3 + dx + 1) as usize];
            if slot.is_none() {
                *slot = self.cached_biomes(qx >> 2, qz >> 2);
            }
            slot.as_ref().and_then(|b| b.get(i).copied()).unwrap_or(0)
        };
        // Все восемь кандидатов одного биома — «дрожание» ничего не решает.
        // Родитель общий у блоков 4×4×4, поэтому ответ кэшируется по нему.
        let (px, py, pz) = ((x - 2) >> 2, (y - 2) >> 2, (z - 2) >> 2);
        let span = (self.height >> 2) + 2;
        let slot = {
            let (rx, ry, rz) = (px - cx * 4 + 1, py - min_q + 1, pz - cz * 4 + 1);
            (0..5).contains(&rx) && (0..span).contains(&ry) && (0..5).contains(&rz)
        }
        .then(|| (((pz - cz * 4 + 1) * 5 + px - cx * 4 + 1) * span + py - min_q + 1) as usize);
        let known = match slot {
            Some(i) => {
                if memo.parents.is_empty() {
                    memo.parents = vec![UNKNOWN; (25 * span) as usize];
                }
                memo.parents[i]
            }
            None => UNKNOWN,
        };
        let verdict = if known != UNKNOWN {
            known
        } else {
            let first = cell(px, py, pz);
            let uniform =
                (1..8).all(|i| cell(px + (i >> 2 & 1), py + (i >> 1 & 1), pz + (i & 1)) == first);
            let v = if uniform { first } else { MIXED };
            if let Some(i) = slot {
                memo.parents[i] = v;
            }
            v
        };
        if verdict != MIXED {
            return verdict;
        }
        let (qx, qy, qz) = biome::zoom(self.zoom_seed, x, y, z);
        cell(qx, qy, qz)
    }

    /// Биомы чанка по блокам — в таком виде их хранит мир. `own` — его клетки
    /// 4×4×4 по [`Self::biomes`]; выше шума у соседей повторяется верхний слой.
    pub fn block_biomes(&self, cx: i32, cz: i32, own: &[u32]) -> Vec<chunkwake_world::Biomes> {
        let near: [Option<Arc<[u32]>>; 9] = std::array::from_fn(|i| {
            let (dx, dz) = (i as i32 % 3 - 1, i as i32 / 3 - 1);
            ((dx, dz) != (0, 0))
                .then(|| self.cached_biomes(cx + dx, cz + dz))
                .flatten()
        });
        chunkwake_world::spread(
            self.zoom_seed,
            [cx, cz],
            self.min_y >> 2,
            own.len() / 64,
            |qx, qy, qz| {
                let at = |qy: i32| (qy * 16 + (qz & 3) * 4 + (qx & 3)) as usize;
                let side = ((qz >> 2) + 1) * 3 + (qx >> 2) + 1;
                match &near[side as usize] {
                    Some(cells) => cells[at(qy.min(cells.len() as i32 / 16 - 1))],
                    None => own[at(qy)],
                }
            },
        )
    }

    /// Все биомы, которые [`Self::zoomed_biome`] может вернуть для блоков
    /// чанка: кандидаты лежат в его клетках и в одном ряду клеток вокруг.
    pub fn zoomed_biomes(&self, cx: i32, cz: i32, own: &[u32], memo: &mut BiomeMemo) -> Vec<u32> {
        let mut found: Vec<u32> = Vec::new();
        let layers = (self.height >> 2) as usize;
        let mut last = None;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let slot = &mut memo.near[((dz + 1) * 3 + dx + 1) as usize];
                let biomes = if (dx, dz) == (0, 0) {
                    own
                } else {
                    if slot.is_none() {
                        *slot = self.cached_biomes(cx + dx, cz + dz);
                    }
                    slot.as_deref().unwrap_or(&[])
                };
                let edge = |d: i32| match d {
                    -1 => 3..4,
                    0 => 0..4,
                    _ => 0..1usize,
                };
                for qy in 0..layers {
                    for qz in edge(dz) {
                        for qx in edge(dx) {
                            let id = biomes.get(qy * 16 + qz * 4 + qx).copied().unwrap_or(0);
                            if last != Some(id) {
                                last = Some(id);
                                if !found.contains(&id) {
                                    found.push(id);
                                }
                            }
                        }
                    }
                }
            }
        }
        found
    }

    /// Биом квартовой клетки по климату; `None` — климата нет.
    pub fn biome_at(&self, qx: i32, qy: i32, qz: i32) -> Option<u32> {
        if self.biomes.is_empty() {
            return None;
        }
        if self.end {
            return self.biomes.id_of(self.end_biome(qx, qy, qz));
        }
        let p = self.climate_at(qx, qy, qz);
        let mut q = [0i64; 6];
        for (q, v) in q.iter_mut().zip(&p) {
            *q = biome::quantize(*v);
        }
        self.biomes.biome(&q)
    }

    /// Имя биома блока (`minecraft:plains`). Фиксированный мир отвечает им
    /// на любую точку; климатический — клеткой 4×4×4.
    pub fn biome_name_at(&self, x: i32, y: i32, z: i32) -> Option<String> {
        if let Some(name) = &self.fixed_biome {
            return Some(name.clone());
        }
        if self.biomes.is_empty() {
            return None;
        }
        if self.end {
            let i = self.end_biome(x >> 2, y >> 2, z >> 2);
            return self.biomes.name_of(i).map(str::to_owned);
        }
        let p = self.climate_at(x >> 2, y >> 2, z >> 2);
        let mut q = [0i64; 6];
        for (q, v) in q.iter_mut().zip(&p) {
            *q = biome::quantize(*v);
        }
        self.biomes.name(&q).map(str::to_owned)
    }

    /// `BiomeSource.findClosestBiome3d`: ближайшая точка биома `name`.
    ///
    /// Столбцы идут спиралью с шагом 32 до `radius` блоков, в столбце — высоты
    /// от `origin` наружу через 64: пещерные биомы видны и с поверхности.
    /// Столбцы считают несколько потоков, ответ — первый по порядку обхода.
    pub fn find_biome(&self, name: &str, origin: [i32; 3], radius: i32) -> Option<[i32; 3]> {
        const COLUMN: i32 = 32;
        const LEVEL: i32 = 64;
        /// Столбцов за один заход потока.
        const BATCH: usize = 64;
        // Имён может быть несколько через запятую: биомы одного тега.
        let known = |want: &String| match &self.fixed_biome {
            Some(fixed) => fixed == want,
            None => self.biomes.names().contains(want),
        };
        let want: Vec<String> = name
            .split(',')
            .map(|name| match name.contains(':') {
                true => name.to_owned(),
                false => format!("minecraft:{name}"),
            })
            .filter(known)
            .collect();
        if want.is_empty() {
            return None;
        }
        let levels = out_from(origin[1], self.min_y + 1, self.min_y + self.height, LEVEL);
        let columns = spiral(radius.div_euclid(COLUMN));
        let hit = |&(dx, dz): &(i32, i32)| {
            let (x, z) = (origin[0] + dx * COLUMN, origin[2] + dz * COLUMN);
            let there = |&&y: &&i32| {
                self.biome_name_at(x, y, z)
                    .is_some_and(|n| want.contains(&n))
            };
            levels.iter().find(there).map(|&y| [x, y, z])
        };
        let next = std::sync::atomic::AtomicUsize::new(0);
        let best = std::sync::Mutex::new((usize::MAX, None));
        let workers = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 8));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let from = next.fetch_add(BATCH, std::sync::atomic::Ordering::Relaxed);
                        if from >= columns.len() || best.lock().unwrap().0 < from {
                            return;
                        }
                        let batch = &columns[from..(from + BATCH).min(columns.len())];
                        let found = batch
                            .iter()
                            .enumerate()
                            .find_map(|(i, c)| Some((i, hit(c)?)));
                        if let Some((i, pos)) = found {
                            let mut best = best.lock().unwrap();
                            if from + i < best.0 {
                                *best = (from + i, Some(pos));
                            }
                        }
                    }
                });
            }
        });
        best.into_inner().unwrap().1
    }

    /// Имя биома для сырой точки климата — для тестов и сверки.
    pub fn biome_name(&self, point: &[f32; 6]) -> Option<&str> {
        let mut q = [0i64; 6];
        for (q, v) in q.iter_mut().zip(point) {
            *q = biome::quantize(*v);
        }
        self.biomes.name(&q)
    }

    /// `TheEndBiomeSource.getNoiseBiome`: номер в [`biome::END_BIOMES`].
    fn end_biome(&self, qx: i32, qy: i32, qz: i32) -> usize {
        let (bx, by, bz) = (qx << 2, qy << 2, qz << 2);
        let (cx, cz) = (bx >> 4, bz >> 4);
        if (cx as i64) * (cx as i64) + (cz as i64) * (cz as i64) <= 4096 {
            return 0;
        }
        let mut ctx = Ctx::default();
        // `erosion` роутера Края — `end/islands`.
        let h = self.climate[3].value(&mut ctx, (cx * 2 + 1) * 8, by, (cz * 2 + 1) * 8) as f64;
        if h > 0.25 {
            1
        } else if h >= -0.0625 {
            2
        } else if h < -0.21875 {
            3
        } else {
            4
        }
    }

    /// Одна ось климата чанка — для замера, какая из шести дороже.
    pub fn axis_ms(&self, cx: i32, cz: i32, axis: &str) -> f64 {
        let Some(i) = biome::AXES.iter().position(|a| *a == axis) else {
            return 0.0;
        };
        let quarters = self.height / 4;
        let v = Volume::new([4, quarters, 4], [cx * 16, self.min_y, cz * 16], [4, 4, 4]);
        let mut ctx = Ctx::default();
        let mut buf = vec![0f32; v.len()];
        let t = std::time::Instant::now();
        self.climate[i].volume(&mut ctx, &mut buf, &v);
        t.elapsed().as_secs_f64() * 1000.0
    }
}

/// Четыре плотности жил оверворлда. Индексы в уже скомпилированных правилах
/// смотрят сюда; дополнительные имена дописываются в конец.
fn default_vein_names() -> Vec<String> {
    [
        "minecraft:overworld/ore_vein/copper_density",
        "minecraft:overworld/ore_vein/iron_density",
        "minecraft:overworld/ore_vein/richness",
        "minecraft:overworld/ore_vein/gap",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

fn push_unique(names: &mut Vec<String>, name: &str) {
    if !names.iter().any(|n| n == name) {
        names.push(name.to_owned());
    }
}

/// Имена `density` / `richness` / `filler_gap` у правил `ore_vein`.
fn collect_vein_names(v: &Value, names: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            if map.get("type").and_then(|t| t.as_str()) == Some("minecraft:ore_vein") {
                for key in ["density", "richness", "filler_gap"] {
                    if let Some(name) = map.get(key).and_then(|x| x.as_str()) {
                        push_unique(names, name);
                    }
                }
            }
            for child in map.values() {
                collect_vein_names(child, names);
            }
        }
        Value::Array(list) => {
            for child in list {
                collect_vein_names(child, names);
            }
        }
        _ => {}
    }
}

/// Имя правила поверхности из настроек. Ключ `surface_rule` — старый формат
/// (оверворлд), в 26.3 файлы пишут `material_rule` (`minecraft:overworld`,
/// `minecraft:nether`). Правило в самих настройках берём как есть.
fn surface_choice(settings: &Value, rules: &HashMap<String, Value>) -> SurfaceChoice {
    let named = settings
        .get("surface_rule")
        .or_else(|| settings.get("material_rule"))
        .cloned()
        .unwrap_or(Value::Null);
    match named {
        Value::String(id) => SurfaceChoice::Named(id),
        Value::Null => SurfaceChoice::Named("minecraft:overworld".into()),
        other => {
            if rules
                .get("minecraft:overworld")
                .is_some_and(|r| r == &other)
            {
                SurfaceChoice::Named("minecraft:overworld".into())
            } else {
                SurfaceChoice::Inline(other)
            }
        }
    }
}

/// Все имена шумов, на которые ссылаются правила (`"noise": "minecraft:x"`),
/// плюс шумы внутри `noise_threshold` в условиях.
fn collect_noises(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            // Ссылку на шум видно по ключу `noise`, поэтому строки не берём.
            let _ = s;
        }
        Value::Object(map) => {
            if let Some(name) = map.get("noise").and_then(|n| n.as_str())
                && name.starts_with("minecraft:")
            {
                out.push(name.to_owned());
            }
            if let Some(name) = map.get("random_name").and_then(|n| n.as_str()) {
                let _ = name;
            }
            for child in map.values() {
                collect_noises(child, out);
            }
        }
        Value::Array(list) => {
            for child in list {
                collect_noises(child, out);
            }
        }
        _ => {}
    }
}

/// `reports/biomes.csv` из выгрузки `ChunkwakeBiomes`. Нет файла — пустой
/// источник: старый кэш данных продолжает работать на одном биоме.
fn read_biomes(data_dir: &Path) -> Result<biome::BiomeSource, String> {
    let path = data_dir.join("reports/biomes.csv");
    match std::fs::read_to_string(&path) {
        Ok(text) => biome::BiomeSource::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(biome::BiomeSource::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// `BlockPos.spiralAround(ZERO, radius, EAST, SOUTH)`: квадрат со стороной
/// `2 · radius + 1` витками от середины.
fn spiral(radius: i32) -> Vec<(i32, i32)> {
    const STEPS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let mut out = vec![(0, 0)];
    let (mut x, mut z) = (0, 0);
    for leg in 0..4 * radius {
        let (dx, dz) = STEPS[(leg % 4) as usize];
        for _ in 0..leg / 2 + 1 {
            x += dx;
            z += dz;
            out.push((x, z));
        }
    }
    // Последний виток ваниль проходит без одной клетки в конце.
    if radius > 0 {
        let (dx, dz) = STEPS[0];
        for _ in 0..2 * radius {
            x += dx;
            z += dz;
            out.push((x, z));
        }
    }
    out
}

/// `Mth.outFromOrigin`: от `origin` наружу через `step`, сначала вверх.
fn out_from(origin: i32, low: i32, high: i32, step: i32) -> Vec<i32> {
    let origin = origin.clamp(low, high);
    let mut out = vec![origin];
    let mut away = step;
    while origin + away <= high || origin - away >= low {
        out.extend(
            [origin + away, origin - away]
                .into_iter()
                .filter(|y| (low..=high).contains(y)),
        );
        away += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spiral_visits_every_cell_of_the_square_once() {
        let cells = spiral(3);
        assert_eq!(cells[..5], [(0, 0), (1, 0), (1, 1), (0, 1), (-1, 1)]);
        let unique: std::collections::HashSet<_> = cells.iter().copied().collect();
        assert_eq!((cells.len(), unique.len()), (49, 49));
        assert!(cells.iter().all(|(x, z)| x.abs() <= 3 && z.abs() <= 3));
        assert_eq!(spiral(0), [(0, 0)]);
    }

    #[test]
    fn heights_go_out_from_the_origin_up_first() {
        assert_eq!(out_from(62, -64, 319, 64), [62, 126, -2, 190, 254, 318]);
        assert_eq!(out_from(500, -64, 319, 200), [319, 119]);
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("chunkwake-worldgen-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("worldgen.v1.bin")
    }

    fn rows(with_rules: bool) -> Vec<(String, String)> {
        let mut rows = vec![
            ("@noise_settings/overworld".to_owned(), "{}".to_owned()),
            ("@density_function/x".to_owned(), "{}".to_owned()),
        ];
        if with_rules {
            rows.push(("@material_rule/overworld".to_owned(), "{}".to_owned()));
        }
        rows
    }

    #[test]
    fn worldgen_text_reads_custom_namespace() {
        let cache = temp("namespaced");
        let root = cache.parent().unwrap().to_path_buf();
        let wg = root.join("data/custom/worldgen");
        std::fs::create_dir_all(wg.join("noise_settings")).unwrap();
        std::fs::create_dir_all(wg.join("density_function")).unwrap();
        std::fs::create_dir_all(wg.join("biome")).unwrap();
        std::fs::write(
            wg.join("noise_settings/custom.json"),
            r#"{"noise":{"min_y":0}}"#,
        )
        .unwrap();
        std::fs::write(
            wg.join("density_function/df.json"),
            r#"{"type":"constant","argument":1}"#,
        )
        .unwrap();
        std::fs::write(
            wg.join("biome/bio.json"),
            r#"{"carvers":{"air":["custom:cave"]}}"#,
        )
        .unwrap();
        let rows = worldgen_text(&root).unwrap();
        assert!(
            rows.iter()
                .any(|(name, _)| name == "@noise_settings/custom:custom")
        );
        assert!(
            rows.iter()
                .any(|(name, _)| name == "@density_function/custom:df")
        );
        assert!(
            rows.iter().any(|(name, text)| {
                name == "@biome/custom:bio" && text.contains("custom:cave")
            })
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn cache_without_surface_rules_is_stale() {
        // Старый кэш собирали до правил поверхности: без них мир был бы
        // голым камнем, поэтому такой файл читать нельзя.
        let path = temp("norules");
        write_cache(&path, &rows(false), 5141);
        assert!(read_cache(&path, 5141).is_none());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn cache_with_surface_rules_is_used() {
        let path = temp("withrules");
        write_cache(&path, &rows(true), 5141);
        let rows = read_cache(&path, 5141).expect("кэш с правилами годен");
        assert_eq!(rows.len(), 3);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn cache_of_another_schema_is_ignored() {
        let path = temp("oldschema");
        write_cache(&path, &rows(true), 5141);
        // Подменяем номер схемы на прежний, как в файле от прошлой сборки.
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert!(read_cache(&path, 5141).is_none());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn cache_of_another_data_version_is_ignored() {
        let path = temp("oldversion");
        write_cache(&path, &rows(true), 5141);
        assert!(read_cache(&path, 4900).is_none());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn void_platform_is_33_square() {
        let mut stone = 0;
        let mut cobble = 0;
        for z in -16..40 {
            for x in -16..40 {
                match void_platform_block(x, z) {
                    Some(VoidPlatformBlock::Stone) => stone += 1,
                    Some(VoidPlatformBlock::Cobblestone) => cobble += 1,
                    None => {}
                }
            }
        }
        assert_eq!(stone + cobble, 33 * 33);
        assert_eq!(cobble, 1);
        assert_eq!(
            void_platform_block(8, 8),
            Some(VoidPlatformBlock::Cobblestone)
        );
        assert_eq!(void_platform_block(-8, -8), Some(VoidPlatformBlock::Stone));
        assert_eq!(void_platform_block(24, 24), Some(VoidPlatformBlock::Stone));
        assert_eq!(void_platform_block(-9, 8), None);
        assert_eq!(void_platform_block(25, 8), None);
        assert_eq!(void_platform_block(8, -9), None);
        assert_eq!(void_platform_block(8, 25), None);
        assert!(void_platform_chunk(0, 0));
        assert!(void_platform_chunk(-1, 1));
        assert!(!void_platform_chunk(2, 0));
        assert_eq!(void_platform_y(-64), -61);
    }

    #[test]
    fn data_file_rejects_traversal_ids() {
        let root = Path::new("data-root");
        for id in [
            "../escape",
            "minecraft:../escape",
            "custom:a/../../escape",
            "/absolute",
            "custom:/absolute",
            "custom:a//b",
            "custom:./a",
            "custom:a/",
            "custom:a\\b",
            "custom:Upper",
            "custom:pack.",
            "custom:a:b",
            "custom:",
            ":path",
        ] {
            assert!(data_file(root, "structure", id, "nbt").is_none(), "{id:?}");
        }
        for id in [
            "path",
            "minecraft:overworld",
            "custom:folder/sub/file-1.2",
            "custom:a_b/c.d",
        ] {
            assert!(data_file(root, "structure", id, "nbt").is_some(), "{id:?}");
        }
        let path = data_file(root, "structure", "custom:folder/sub/file", "nbt").unwrap();
        assert!(path.starts_with(root.join("data").join("custom").join("structure")));
        for bad in [
            "../escape",
            "a/../../escape",
            "/abs",
            "a//b",
            "./a",
            "a/",
            "a\\b",
            "A",
        ] {
            assert!(!valid_path(bad), "{bad:?}");
        }
        for good in ["leaves", "a/b-c.d", "a_b/c"] {
            assert!(valid_path(good), "{good:?}");
        }
    }

    #[test]
    fn identical_surface_rule_uses_overworld_file() {
        let rule = serde_json::json!({"type": "minecraft:sequence", "sequence": []});
        let mut rules = HashMap::new();
        rules.insert("minecraft:overworld".into(), rule.clone());
        let settings = serde_json::json!({"surface_rule": rule});
        assert!(matches!(
            surface_choice(&settings, &rules),
            SurfaceChoice::Named(id) if id == "minecraft:overworld"
        ));
    }

    #[test]
    fn different_surface_rule_stays_inline() {
        let mut rules = HashMap::new();
        rules.insert(
            "minecraft:overworld".into(),
            serde_json::json!({"type": "minecraft:block"}),
        );
        let settings = serde_json::json!({"surface_rule": {"type": "minecraft:sequence"}});
        assert!(matches!(
            surface_choice(&settings, &rules),
            SurfaceChoice::Inline(_)
        ));
    }

    #[test]
    fn vein_names_keep_overworld_order_and_append_extras() {
        let mut names = default_vein_names();
        let rule = serde_json::json!({
            "type": "minecraft:ore_vein",
            "density": "minecraft:overworld/ore_vein/copper_density",
            "richness": "minecraft:custom/rich",
            "filler_gap": "minecraft:overworld/ore_vein/gap"
        });
        collect_vein_names(&rule, &mut names);
        assert_eq!(names[0], "minecraft:overworld/ore_vein/copper_density");
        assert_eq!(names.len(), 5);
        assert_eq!(names[4], "minecraft:custom/rich");
    }

    /// `large_biomes` и `amplified` собираются из тех же данных, что оверворлд.
    /// Без `CHUNKWAKE_DATA` тест пропускается.
    #[test]
    fn alternate_noise_settings_compile() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        for name in [
            "minecraft:overworld",
            "minecraft:large_biomes",
            "minecraft:amplified",
        ] {
            Generator::load_settings(&data, 1, None, name)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
