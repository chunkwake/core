//! Динамические миры и их описания.

use super::*;
pub use crate::dimension::{DynamicEnvironment, DynamicWorldType, clear_custom_name};

/// Генератор столбца по координатам чанка: `None` — чанк уже отдан.
pub type TerrainFn = Arc<dyn Fn(i32, i32) -> Option<ChunkColumn> + Send + Sync>;

pub type TerrainTrimFn = Arc<dyn Fn() + Send + Sync>;

/// `/locate`: ближайшая точка от блока; `excluded` — уже отмеченные
/// структуры (`skip_existing` у карт).
pub type LocateFn =
    Arc<dyn Fn(&str, [i32; 3], &HashSet<[i32; 3]>) -> Option<[i32; 3]> + Send + Sync>;

/// `StructureManager.getStructureAt`: имена структур в точке (радиус кусков).
pub type StructuresAtFn = Arc<dyn Fn([i32; 3]) -> HashSet<String> + Send + Sync>;

/// `StructureManager.getStructureAt` + `addReference`: позиция старта структуры,
/// в рамку куска которой попадает точка (`ExplorationMapFunction.claimStructureAt`).
pub type StructureStartAtFn = Arc<dyn Fn(&str, [i32; 3]) -> Option<[i32; 3]> + Send + Sync>;
/// Структуры, задевающие чанк: строки `ключ;рамка куска;…`.
pub type StructureListFn = Arc<dyn Fn(i32, i32) -> String + Send + Sync>;

/// Параметры генератора динамического мира без имени: их получает фабрика.
#[derive(Clone, Debug, Default)]
pub struct DynamicSpec {
    pub seed: i64,
    /// Ключ измерения (`minecraft:<имя>`): по нему подключается
    /// Java-`ChunkGenerator` плагина.
    pub key: String,
    pub environment: DynamicEnvironment,
    pub world_type: DynamicWorldType,
    /// `WorldCreator.generatorSettings()`: JSON плоского мира, пресет или биом.
    pub generator_settings: Option<String>,
}

/// Динамические миры с активным Java-`ChunkGenerator` (`generator <ключ> 1`).
/// Флаг ставит Java при `WorldCreator.generator()`, чтобы фабрика террейна
/// знала, когда звать плагин; без флага лишнего upcall на каждый чанк нет.
pub(super) static PLUGIN_GENERATORS: std::sync::OnceLock<Mutex<FastSet<String>>> =
    std::sync::OnceLock::new();

pub(super) fn plugin_generator_set() -> &'static Mutex<FastSet<String>> {
    PLUGIN_GENERATORS.get_or_init(|| Mutex::new(FastSet::default()))
}

/// Есть ли у динамического мира активный Java-`ChunkGenerator`.
pub fn plugin_generator_active(key: &str) -> bool {
    plugin_generator_set().lock().unwrap().contains(key)
}

/// Снять флаг генератора (сервер без плагинов / выгрузка мира).
pub(super) fn clear_plugin_generator(key: &str) {
    plugin_generator_set().lock().unwrap().remove(key);
}

/// `WorldCreator` целиком: имя, сид и параметры генератора.
#[derive(Clone, Debug, Default)]
pub struct DynamicWorldOptions {
    pub name: String,
    pub seed: Option<i64>,
    pub environment: DynamicEnvironment,
    pub world_type: DynamicWorldType,
    pub generator_settings: Option<String>,
}

/// Генератор динамического мира (`WorldCreator`), собранный под его сид.
///
/// Хранится отдельно от `DimSpec`: слоты предвыделены, но тяжёлый генератор
/// строится только при создании мира и освобождается при выгрузке.
pub struct DynamicGen {
    pub seed: i64,
    pub terrain: Option<TerrainFn>,
    pub trim_idle: Option<TerrainTrimFn>,
    pub locate_biome: Option<LocateFn>,
    pub locate_structure: Option<LocateFn>,
    pub structures_at: Option<StructuresAtFn>,
    pub structures_full_at: Option<StructuresAtFn>,
    /// Старт структуры в точке — для `claimStructureAt` у карт.
    pub structure_start_at: Option<StructureStartAtFn>,
    pub structure_list: Option<StructureListFn>,
}

/// Собирает [`DynamicGen`] по параметрам `WorldCreator`.
pub type DynamicFactoryFn = Arc<dyn Fn(&DynamicSpec) -> Result<DynamicGen, String> + Send + Sync>;

/// Аргументы `createworld <имя> [сид]`. Старый формат — одно имя.
pub(super) fn dynamic_world_args(rest: &str) -> (&str, Option<i64>) {
    let rest = rest.trim();
    match rest.rsplit_once(' ') {
        Some((name, seed)) if !name.trim().is_empty() => match seed.parse::<i64>() {
            Ok(seed) => (name.trim(), Some(seed)),
            Err(_) => (rest, None),
        },
        _ => (rest, None),
    }
}

/// `WorldCreator` из JSON Java-моста. Старый формат `<имя> [сид]` тоже
/// принимается: стабильный сид тогда выводится из имени.
pub(super) fn parse_dynamic_world(rest: &str) -> Option<DynamicWorldOptions> {
    let rest = rest.trim();
    if rest.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(rest).ok()?;
        return dynamic_options_from_json(&value);
    }
    let (name, seed) = dynamic_world_args(rest);
    let name = name.trim();
    (!name.is_empty()).then(|| DynamicWorldOptions {
        name: name.to_owned(),
        seed,
        ..DynamicWorldOptions::default()
    })
}

/// Поля `WorldCreator` из JSON: имя, сид, окружение, тип и generatorSettings.
pub(super) fn dynamic_options_from_json(value: &serde_json::Value) -> Option<DynamicWorldOptions> {
    let name = value.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    Some(DynamicWorldOptions {
        name: name.to_owned(),
        seed: value.get("seed").and_then(|v| v.as_i64()),
        environment: value
            .get("environment")
            .and_then(|v| v.as_str())
            .map(DynamicEnvironment::from_bukkit)
            .unwrap_or_default(),
        world_type: value
            .get("type")
            .and_then(|v| v.as_str())
            .map(DynamicWorldType::from_bukkit)
            .unwrap_or_default(),
        generator_settings: value
            .get("generatorSettings")
            .and_then(|v| v.as_str())
            .filter(|settings| !settings.is_empty())
            .map(str::to_owned),
    })
}

/// Сид динамического мира без `WorldCreator.seed()`: FNV-1a от имени.
///
/// Не `RandomState`: тот солится при старте, и после перезапуска тот же мир
/// получил бы другой рельеф.
pub(super) fn derived_seed(name: &str) -> i64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

/// Имя мира в ключе измерения и в пути: строчные буквы, цифры и `_-.`.
fn clean_world_name(name: &str) -> String {
    let clean: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "world".to_owned()
    } else {
        clean
    }
}

/// Тело [`PlayPlan::create_world`]: вынести из плана, чтобы слоты и фабрику
/// можно было проверить без сборки пакетов.
pub(super) fn create_dynamic_world(
    dims: &FastMap<Dimension, DimState>,
    factory: Option<&DynamicFactoryFn>,
    options: &DynamicWorldOptions,
) -> Option<String> {
    let clean = clean_world_name(&options.name);
    let key = format!("minecraft:{clean}");
    // Повторный `WorldCreator` для уже загруженного мира возвращает его же,
    // как `CraftServer.createWorld`: сид и тип существующего мира не меняются.
    if let Some(slot) = find_custom_slot(&key)
        && dims
            .get(&Dimension::Custom(slot))
            .is_some_and(|state| state.enabled.load(std::sync::atomic::Ordering::Acquire))
    {
        return Some(key);
    }
    let seed = options.seed.unwrap_or_else(|| derived_seed(&clean));
    let slot = reserve_custom_slot(
        &key,
        options.environment,
        options.world_type,
        options.generator_settings.as_deref(),
    )?;
    let dim = Dimension::Custom(slot);
    let Some(state) = dims.get(&dim) else {
        clear_custom_name(slot);
        return None;
    };
    state.reset_custom();
    state.set_seed(seed);
    let spec = DynamicSpec {
        seed,
        key: key.clone(),
        environment: options.environment,
        world_type: options.world_type,
        generator_settings: options.generator_settings.clone(),
    };
    if let Some(factory) = factory {
        match factory(&spec) {
            Ok(generator) => state.install_generator(generator),
            Err(e) => {
                // Без генератора мир молча получил бы рельеф оверворлда:
                // лучше вернуть `null`, как `createWorld` при ошибке загрузки.
                tracing::warn!("dynamic world {key} (seed {seed}): {e}");
                state.disable_custom();
                clear_custom_name(slot);
                return None;
            }
        }
    }
    Some(key)
}

/// Каталог динамического мира: `dimensions/minecraft/<имя>`.
pub(super) fn dynamic_world_dir(world_dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    world_dir
        .join("dimensions")
        .join("minecraft")
        .join(clean_world_name(name))
}

/// Описание мира в его каталоге: удалили каталог — забыли и сид.
fn dynamic_world_file(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("data").join("chunkwake_world.json")
}

/// `CraftServer.createWorld`: у мира, который уже есть на диске, сид, тип и
/// настройки генератора свои, а не из `WorldCreator`. Окружение и
/// `ChunkGenerator` каждый раз задаёт плагин.
pub(super) fn saved_world_options(
    world_dir: &std::path::Path,
    options: &DynamicWorldOptions,
) -> DynamicWorldOptions {
    let mut options = options.clone();
    let dir = dynamic_world_dir(world_dir, &options.name);
    if !dir.is_dir() {
        return options;
    }
    let read = |path: &std::path::Path| {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str::<serde_json::Value>(&text).ok()
    };
    let saved = read(&dynamic_world_file(&dir))
        .as_ref()
        .and_then(dynamic_options_from_json)
        .or_else(|| {
            // Общий список прежних версий ядра.
            let list = read(&world_dir.join("data").join("chunkwake_worlds.json"))?;
            let name = clean_world_name(&options.name);
            list.get("worlds")?
                .as_array()?
                .iter()
                .filter_map(dynamic_options_from_json)
                .find(|world| clean_world_name(&world.name) == name)
        });
    if let Some(saved) = saved {
        options.seed = saved.seed.or(options.seed);
        options.world_type = saved.world_type;
        options.generator_settings = saved.generator_settings;
    }
    options
}

/// Записать описание загруженного мира в его каталог.
pub(super) fn save_dynamic_world(world_dir: &std::path::Path, key: &str, state: &DimState) {
    let Some(world) = Dimension::from_key(key).and_then(|dim| match dim {
        Dimension::Custom(slot) => custom_world(slot),
        _ => None,
    }) else {
        return;
    };
    let name = key.strip_prefix("minecraft:").unwrap_or(key);
    let value = serde_json::json!({
        "name": name,
        "seed": state.seed.load(std::sync::atomic::Ordering::Relaxed),
        "environment": world.environment.bukkit_name(),
        "type": world.world_type.bukkit_name(),
        "generatorSettings": world.generator_settings,
    });
    let path = dynamic_world_file(&dynamic_world_dir(world_dir, name));
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, value.to_string()));
    if let Err(e) = written {
        tracing::warn!("dynamic world {key}: {e}");
    }
}

/// Что нужно одному измерению при сборке плана.
#[derive(Clone)]
pub struct DimSpec {
    /// Сетевой id в реестре `dimension_type` (`minecraft:the_nether`).
    pub dimension_type: i32,
    pub template: ChunkColumn,
    pub terrain: Option<TerrainFn>,
    pub trim_idle: Option<TerrainTrimFn>,
    pub locate_biome: Option<LocateFn>,
    pub locate_structure: Option<LocateFn>,
    pub structures_at: Option<StructuresAtFn>,
    pub structures_full_at: Option<StructuresAtFn>,
    /// Старт структуры в точке — `claimStructureAt` у карт.
    pub structure_start_at: Option<StructureStartAtFn>,
    pub structure_list: Option<StructureListFn>,
    pub void_platform: Option<(u32, u32)>,
    pub min_y: i32,
    /// Сид этого измерения (`World.getSeed`); у динамического мира — свой.
    pub seed: i64,
}

/// Мир и данные, нужные сессиям.
pub struct WorldSpec {
    /// Измерения: оверворлд обязателен, остальные — если включены.
    pub dimensions: Vec<(Dimension, DimSpec)>,
    /// Шаблон оверворлда: нужен для `chunk_body` (одинаков для координат).
    pub template: ChunkColumn,
    pub trees: Arc<chunkwake_worldgen::feature::RuntimeTrees>,
    /// Фабрика генераторов динамических миров; `None` — плоский мир.
    pub dynamic_factory: Option<DynamicFactoryFn>,
    /// Теги `point_of_interest_type` из датапака.
    pub poi_tags: HashMap<String, HashSet<String>>,
    /// Id и `#теги` структур для `/locate structure`.
    pub structure_names: Vec<String>,
    /// ID предмета → состояние блока, который он ставит.
    pub item_blocks: Vec<Option<u32>>,
    pub spawn: [f64; 3],
    /// ID `minecraft:player` в реестре `entity_type`.
    pub player_type: i32,
    /// Свойства света состояний блоков (шаблон уже освещён).
    pub light: Arc<LightTable>,
    /// Состояние блока → имя блока.
    pub block_names: Arc<Vec<Arc<str>>>,
    /// ID типов аргументов и подсказок для пакета `commands`.
    pub parsers: text::CommandParsers,
    pub survival: SurvivalData,
}
