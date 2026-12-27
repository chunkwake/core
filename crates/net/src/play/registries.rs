//! Данные реестров: теги, структуры, выживание.

use super::*;
pub use crate::tags::*;

/// Теги точек интереса из каталога данных. Нет каталога — пустая карта.
pub fn load_poi_tags(data_dir: &std::path::Path) -> HashMap<String, HashSet<String>> {
    poi::load_tags(data_dir)
}

/// Имена `worldgen/structure` и их `#теги` для подсказок `/locate structure`.
pub fn structure_names(data_dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let data = data_dir.join("data");
    let mut namespaces = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&data) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                namespaces.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    namespaces.sort();
    for ns in namespaces {
        let root = data.join(&ns);
        collect_json_ids(&root.join("worldgen/structure"), "", false, &ns, &mut out);
        collect_json_ids(
            &root.join("tags/worldgen/structure"),
            "",
            true,
            &ns,
            &mut out,
        );
    }
    out.sort();
    out.dedup();
    out
}

pub(super) fn collect_json_ids(
    dir: &std::path::Path,
    prefix: &str,
    tag: bool,
    ns: &str,
    out: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let next = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            collect_json_ids(&path, &next, tag, ns, out);
            continue;
        }
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let id = if prefix.is_empty() {
            stem.to_owned()
        } else {
            format!("{prefix}/{stem}")
        };
        if tag {
            out.push(format!("#{ns}:{id}"));
        } else {
            out.push(format!("{ns}:{id}"));
        }
    }
}

pub struct SurvivalData {
    /// Стол зачарования: чары, предметы, полки.
    pub enchanting: Arc<chunkwake_data::enchanting::Enchanting>,
    pub menu_enchantment: i32,
    pub menu_grindstone: i32,
    pub menu_anvil: i32,
    pub menu_smithing: i32,
    pub menu_stonecutter: i32,
    pub menu_loom: i32,
    pub menu_cartography: i32,
    pub menu_lectern: i32,
    /// `JukeboxMenu`: сундук над проигрывателем.
    pub menu_jukebox: i32,
    pub menu_brewing: i32,
    pub menu_beacon: i32,
    pub brewing: chunkwake_data::recipes::BrewingData,
    pub loom_basic: Vec<i32>,
    pub loom_special: HashMap<i32, Vec<i32>>,
    /// `banner_pattern` 26.3: имя записи -> ID реестра (0-база, как в
    /// компоненте `minecraft:banner_patterns`).
    pub banner_patterns: HashMap<String, i32>,
    /// Сделки жителей по `villager_trade`/`trade_set`.
    pub trades: chunkwake_data::trades::Trades,
    /// `map_decoration_type`: имя -> ID реестра (значки карт).
    pub map_decorations: HashMap<String, i32>,
    pub anvil_repair: std::collections::HashMap<i32, std::collections::HashSet<i32>>,
    pub smithing: chunkwake_data::recipes::SmithingData,
    /// Чары для плагинов по порядку сетевых ID (строки запроса `enchantments`).
    pub enchantments: Vec<String>,
    /// Твёрдость по состоянию блока (-1 — неразрушимый, 0 — ломается сразу).
    pub hardness: Vec<f32>,
    /// Рецепты верстака и сетки 2×2.
    pub recipes: chunkwake_data::recipes::Recipes,
    /// Рецепты, которые добавили и убрали плагины.
    pub plugin_recipes: PluginRecipes,
    /// Типы меню (`menu`): сундук 9×3, двойной 9×6 и верстак.
    pub menu_chest: i32,
    pub menu_double_chest: i32,
    /// Меню воронки и раздатчика/выбрасывателя (`generic_3x3`).
    pub menu_hopper: i32,
    pub menu_3x3: i32,
    /// `crafter_3x3`.
    pub menu_crafter: i32,
    /// `minecraft:merchant`.
    pub menu_merchant: i32,
    /// Профессии жителей (`villager_profession`) по именам.
    pub villager_professions: HashMap<String, i32>,
    /// Типы жителей (`villager_type`) по именам.
    pub villager_types: HashMap<String, i32>,
    /// Типы статистики (`stat_type`) по именам.
    pub stat_types: HashMap<String, i32>,
    /// Пользовательские счётчики (`custom_stat`) по именам.
    pub custom_stats: HashMap<String, i32>,
    /// Определения достижений из `data/minecraft/advancement` (грузятся лениво).
    pub advancements: Advancements,
    /// `recipe_book_category` по именам.
    pub recipe_book_categories: HashMap<String, i32>,
    /// Рецепты для книги (`RecipeManager.allDisplays` + раскладка).
    pub recipe_book: recipe_book::RecipeBookData,
    /// `generic_9x1` … `generic_9x6` для окон плагинов.
    pub menu_rows: [i32; 6],
    /// Состояния сундуков (`ChestBlock`): свойства по состоянию и обратно.
    pub chests: HashMap<u32, ChestState>,
    pub chest_states: HashMap<ChestState, u32>,
    pub menu_crafting: i32,
    /// Меню печей по порядку `FURNACES`.
    pub menu_furnace: [i32; 3],
    /// Состояние печи → то же с переключённым `lit`.
    pub furnace_lit: HashMap<u32, u32>,
    /// Ключи всех реестров (`attribute`, `worldgen/biome` …) для `Registry` плагинов.
    pub registry_keys: HashMap<String, Vec<String>>,
    /// Теги всех сетевых реестров, как в `update_tags` (`Registry.getTag`).
    pub registry_tags: Vec<chunkwake_data::registries::RegistryTags>,
    /// Эффекты по имени (`minecraft:haste`) в реестре `mob_effect`.
    pub effects: HashMap<String, i32>,
    /// Сетевые ID атрибутов (`attribute`).
    pub attributes: HashMap<String, i32>,
    /// Сетевые ID звуков (`sound_event`).
    pub sounds: HashMap<String, i32>,
    /// Имена правил по номеру в реестре `game_rule`.
    pub game_rules: Vec<String>,
    /// ID `minecraft:movement_speed` в реестре `attribute`.
    pub attribute_speed: i32,
    /// ID `minecraft:jump_strength` и `minecraft:gravity`.
    pub attribute_jump: i32,
    pub attribute_gravity: i32,
    /// Ориентация ставимых блоков.
    pub placement: crate::placement::Placement,
    /// Инструмент нотного блока по состоянию (`reports/instruments.csv`).
    pub instruments: chunkwake_data::world::Instruments,
    /// Цвет на карте по состоянию (`reports/map_colors.csv`), 0 — `NONE`.
    pub map_colors: Arc<Vec<u8>>,
    /// Пластинки: ID предмета → песня (`jukebox_playable`).
    pub jukebox_songs: HashMap<i32, chunkwake_data::world::JukeboxSong>,
    /// Нужен ли правильный инструмент для дропа, по состоянию блока.
    pub requires_tool: Vec<bool>,
    /// Компонент `minecraft:tool` по ID предмета.
    pub tools: Vec<Option<chunkwake_data::tools::Tool>>,
    /// Имя блока по состоянию (для правил инструментов).
    pub block_names: Arc<Vec<Arc<str>>>,
    /// Состояние блока по умолчанию по имени (`Block.setType` у плагинов).
    pub block_defaults: HashMap<String, u32>,
    /// ID типа блока в реестре `block` (для `block_event`, не состояние).
    pub block_types: HashMap<String, i32>,
    /// Предмет, выпадающий из состояния блока.
    pub loot: Arc<chunkwake_data::world::LootSource>,
    /// Свойства предметов по ID: размер стопки, еда.
    pub items: Vec<chunkwake_data::world::ItemInfo>,
    /// ID `minecraft:fall` и `minecraft:out_of_world` в реестре `damage_type`.
    pub damage_fall: i32,
    pub damage_void: i32,
    pub damage_starve: i32,
    pub damage_magic: i32,
    /// `minecraft:sonic_boom` (звуковой удар стража).
    pub damage_sonic_boom: i32,
    pub damage_wither: i32,
    pub damage_arrow: i32,
    /// `minecraft:player_attack` (PvP).
    pub damage_player_attack: i32,
    pub damage_explosion: i32,
    pub damage_bad_respawn: i32,
    pub damage_fire: i32,
    pub damage_lava: i32,
    pub damage_drown: i32,
    pub damage_cactus: i32,
    /// Сетевые номера `damage_type` по ключу.
    pub damage_ids: HashMap<String, i32>,
    pub damage_berry: i32,
    pub damage_freeze: i32,
    pub damage_magma: i32,
    pub damage_campfire: i32,
    /// `minecraft:mob_attack`: удар моба по игроку.
    pub damage_mob: i32,
    pub arrow_entity_type: i32,
    pub tnt_entity_type: i32,
    pub firework_entity_type: i32,
    pub snowball_entity_type: i32,
    pub egg_entity_type: i32,
    pub pearl_entity_type: i32,
    pub eye_entity_type: i32,
    pub potion_entity_type: i32,
    pub lingering_entity_type: i32,
    pub area_cloud_entity_type: i32,
    pub lightning_entity_type: i32,
    /// Текущая сложность: `/difficulty` меняет её, пока сервер запущен.
    pub difficulty: AtomicU8,
    /// `difficultyLocked`: смена сложности из клиента и `/difficulty` не проходит.
    pub difficulty_locked: AtomicBool,
    /// ID предмета по имени (`minecraft:bread`) для `/give`.
    pub item_ids: HashMap<String, i32>,
    /// Имя зелья по сетевому ID реестра `potion` (`minecraft:swiftness`).
    pub potions: Vec<String>,
    /// Сетевой ID компонента `minecraft:potion_contents`.
    pub potion_component: i32,
    /// ID `minecraft:item` в реестре `entity_type`.
    pub item_entity_type: i32,
    pub orb_entity_type: i32,
    /// ID корова, свинья, овца, курица (`mobs::Species`) в реестре `entity_type`.
    /// ID типа сущности по виду, в порядке `Species::ALL`.
    pub mob_entity_types: Vec<i32>,
    /// Весь реестр `entity_type` по имени: лодки и плоты (`minecraft:oak_boat`).
    pub entity_types: HashMap<String, i32>,
    /// Дальность слежения в блоках (`clientTrackingRange` × 16) по ID типа
    /// из `reports/entities.csv`; нет записи — [`DEFAULT_TRACKING_RANGE`].
    pub tracking_ranges: FastMap<i32, i32>,
    /// Категория `creature` биомов по сетевому ID биома.
    pub creature_spawns: Vec<CreatureSpawns>,
    /// Категория `monster` биомов по сетевому ID биома (`chance` не используется).
    pub monster_spawns: Vec<CreatureSpawns>,
    pub ambient_spawns: Vec<CreatureSpawns>,
    pub axolotl_spawns: Vec<CreatureSpawns>,
    pub underground_water_spawns: Vec<CreatureSpawns>,
    pub water_creature_spawns: Vec<CreatureSpawns>,
    pub water_ambient_spawns: Vec<CreatureSpawns>,
    /// `Structure.spawnOverrides`: структура -> категория -> список мобов.
    pub structure_spawns: HashMap<String, HashMap<String, crate::mobs::StructureSpawn>>,
    /// Коллизия и трение блоков; `None` — старый кэш без `shapes.csv`.
    pub physics: Option<Arc<chunkwake_data::world::BlockPhysics>>,
    /// Клетки поиска пути по id состояния (`path_types.csv`); `None` — по форме.
    pub path_cells: Option<Arc<Vec<crate::mobs::path::Cell>>>,
    /// Тег предмета (`minecraft:dirt`) → id предметов.
    pub item_tags: chunkwake_data::world::TagMap,
    /// Тег эффекта (`minecraft:…`) → id эффектов. В 26.3 ванильных тегов нет.
    pub effect_tags: chunkwake_data::world::TagMap,
    /// Тег блока → id блоков. `/fill … replace #тег`.
    pub block_tags: chunkwake_data::world::TagMap,
    /// Теги типов урона (`#minecraft:bypasses_shield`).
    pub damage_tags: chunkwake_data::world::TagMap,
    /// Теги видов сущностей (`#minecraft:arrows`).
    pub entity_type_tags: chunkwake_data::world::TagMap,
    /// Имя биома по сетевому ID (`worldgen/biome`).
    pub biome_names: Vec<String>,
    /// Осадки и базовая температура из `worldgen/biome`.
    pub weather_biomes: Vec<crate::weather::BiomeWeather>,
    /// Тег биома (`minecraft:is_forest`) → имена биомов.
    pub biome_tags: chunkwake_data::world::TagMap,
    /// Каталог данных: `/place template` читает из него `.nbt`.
    pub data_dir: std::path::PathBuf,
    /// Состояния блоков (`reports/blocks.json`): палитра шаблонов.
    pub block_states: Arc<Vec<Option<chunkwake_data::world::BlockState>>>,
    /// Превращения блоков предметами, воск и окисление меди.
    pub transforms: crate::transform::Transforms,
    /// Поведение раздатчика и `equippable` предметов по умолчанию.
    pub dispense: crate::dispense::Dispense,
}

/// `natural_mob_spawns.creature` и `creature_world_gen_spawn_probability` биома.
#[derive(Debug, Clone, Default)]
pub struct CreatureSpawns {
    pub chance: f32,
    /// Вид, вес, размер группы от и до.
    pub entries: Vec<(String, u32, u32, u32)>,
    /// `spawn_costs`: вид, `energy_budget`, `charge`.
    pub costs: Vec<(String, f64, f64)>,
}
