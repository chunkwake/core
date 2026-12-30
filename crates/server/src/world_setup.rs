//! Мир: плоский overworld по `level.dat` / `server.properties` и параметры входа игрока.

mod level;

use crate::MC_VERSION;
use crate::config::Properties;
use crate::storage::WorldStorage;
use chunkwake_data::boot::Boot;
use chunkwake_data::registries::{Builtin, RegistryData};
use chunkwake_data::world::Blocks;
use chunkwake_net::play::{PlayPlan, SurvivalData, WorldSpec};
use chunkwake_net::survival::Difficulty;
use chunkwake_protocol::play::{Login, SpawnInfo};
use chunkwake_world::{ChunkColumn, bits_for};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

const DIMENSION: &str = "overworld";

/// `/locate`: ближайшая точка от блока. Функция нужна и биомам, и структурам.
type Locate = std::sync::Arc<
    dyn Fn(&str, [i32; 3], &std::collections::HashSet<[i32; 3]>) -> Option<[i32; 3]> + Send + Sync,
>;
type StructuresAtFn =
    std::sync::Arc<dyn Fn([i32; 3]) -> std::collections::HashSet<String> + Send + Sync>;

/// Части образа, которые нужны только выживанию.
struct Loaded {
    hardness: Vec<f32>,
    sturdy: Vec<u8>,
    requires_tool: Vec<bool>,
    item_info: Vec<chunkwake_data::world::ItemInfo>,
    tools: Vec<Option<chunkwake_data::tools::Tool>>,
    recipes: chunkwake_data::recipes::Recipes,
    enchanting: chunkwake_data::enchanting::Enchanting,
    enchantment_names: Vec<String>,
    enchantment_lines: Vec<String>,
}

/// Собранный шумовой генератор: общий код базового оверворлда и динамических
/// миров. Динамическому миру нужен тот же тип/настройки, но другой сид.
struct NoisePipeline {
    world: std::sync::Arc<chunkwake_worldgen::pipeline::Overworld>,
    sea_level: i32,
    has_biomes: bool,
}

/// Загрузить `noise_settings` и собрать по ним `Overworld`.
#[allow(clippy::too_many_arguments)]
fn load_noise_pipeline(
    data_dir: &Path,
    seed: i64,
    data_version: Option<i32>,
    noise: &level::Noise,
    state: &dyn Fn(&str) -> Option<u32>,
    biome_ids: &HashMap<String, u32>,
    min_y: i32,
    height: i32,
    memory: crate::config::MemoryBudget,
    palette: &chunkwake_worldgen::feature::Palette,
) -> Result<NoisePipeline, String> {
    let mut loaded = chunkwake_worldgen::Generator::load_settings(
        data_dir,
        seed,
        data_version,
        &noise.settings,
    )?;
    if loaded.min_y != min_y || loaded.height != height {
        return Err(format!(
            "noise settings y {} height {} do not match the overworld y {min_y} height {height}",
            loaded.min_y, loaded.height
        ));
    }
    // Биомы выбирает климат (`MultiNoiseBiomeSource`), а не один plains.
    // Пресет датапака может задать свою таблицу `"biomes"`; иначе — встроенный.
    if let Some(text) = &noise.biome_source {
        loaded.set_biome_text(text)?;
    }
    // `single_biome_surface` подменяет климат одним биомом.
    loaded.bind_biomes(biome_ids.clone());
    if let Some(name) = &noise.biome {
        loaded.set_fixed_biome(name, biome_ids)?;
    }
    let sea_level = loaded.sea_level;
    let has_biomes = loaded.has_biomes();
    let built = chunkwake_worldgen::pipeline::Overworld::new(
        std::sync::Arc::new(loaded),
        state,
        biome_ids,
    )?
    .with_memory_limits(memory.proto_limit, memory.base_column_limit)
    .with_features_palette(data_dir, palette.clone(), biome_ids)?;
    if let Some((done, all)) = built.feature_coverage() {
        tracing::info!("worldgen features: {done} of {all} ported");
        for (name, why) in built.feature_failures().iter().take(5) {
            tracing::warn!("worldgen feature {name}: {why}");
        }
    }
    if !built.has_surface() {
        tracing::warn!("no material_rule in the data cache: the world keeps bare stone");
    }
    Ok(NoisePipeline {
        world: std::sync::Arc::new(built),
        sea_level,
        has_biomes,
    })
}

/// Генератор → `DimSpec::terrain`: блоки, биомы, лут структур и тики блоков.
fn terrain_from_pipeline(
    world: std::sync::Arc<chunkwake_worldgen::pipeline::Overworld>,
    block_bits: u32,
    biome_bits: u32,
    fallback_biome: u32,
    sky: bool,
) -> chunkwake_net::play::TerrainFn {
    std::sync::Arc::new(move |cx, cz| {
        // `None` — чанк уже отдан: генератор его не повторяет, и вызывающему
        // нужен готовый столбец из мира, а не копия.
        let chunk = world.chunk(cx, cz)?;
        let mut column = match chunk.biomes {
            Some(biomes) => ChunkColumn::from_blocks_with_biomes(
                &chunk.states,
                world.generator().block_biomes(cx, cz, &biomes),
                block_bits,
                biome_bits,
                sky,
            ),
            None => {
                ChunkColumn::from_blocks(&chunk.states, fallback_biome, block_bits, biome_bits, sky)
            }
        };
        // Лут структур: ванила кладёт в сундук `LootTable` и
        // `LootTableSeed`, содержимое считается при открытии.
        column.fluid_posts = chunk.fluid_posts.clone();
        column.block_ticks = chunk.block_ticks.clone();
        for ([x, y, z], id, nbt) in &chunk.block_entities {
            column.block_entities.insert(
                [*x, *y, *z],
                chunkwake_world::BlockEntity {
                    id: id.clone(),
                    nbt: nbt.clone(),
                },
            );
        }
        column.entities = chunk.entities;
        Some(column)
    })
}

/// Базовые параметры измерения для динамической фабрики: Ад и Край строятся
/// тем же `build_dimension`, что и ванильные измерения, но со своим сидом.
#[derive(Clone)]
struct DynamicBase {
    key: String,
    dimension_type: i32,
    settings: String,
    default_block: String,
    default_fluid: String,
    fallback_biome: String,
    biome_source: Option<String>,
    fixed_biome: Option<String>,
    min_y: i32,
    height: i32,
    sky: bool,
}

impl DynamicBase {
    #[allow(clippy::too_many_arguments)]
    fn new(
        data_dir: &Path,
        key: &str,
        dimension_type: i32,
        settings: &str,
        default_block: &str,
        default_fluid: &str,
        fallback_biome: &str,
        biome_source: Option<&str>,
        fixed_biome: Option<&str>,
    ) -> Self {
        let dim = chunkwake_data::world::DimensionType::load(data_dir, key).ok();
        Self {
            key: key.to_owned(),
            dimension_type,
            settings: settings.to_owned(),
            default_block: default_block.to_owned(),
            default_fluid: default_fluid.to_owned(),
            fallback_biome: fallback_biome.to_owned(),
            biome_source: biome_source.map(str::to_owned),
            fixed_biome: fixed_biome.map(str::to_owned),
            min_y: dim.as_ref().map_or(-64, |dim| dim.min_y),
            height: dim.as_ref().map_or(256, |dim| dim.height),
            sky: dim.as_ref().is_some_and(|dim| dim.has_skylight),
        }
    }
}

/// Тип мира, чей пресет изменён датапаком: `WorldCreator.type` берёт из него
/// измерение (высоту, небо) и генератор.
struct TypePreset {
    base: DynamicBase,
    /// Настройки плоского генератора; `None` — шумовой по `base`.
    flat: Option<String>,
}

/// Изменённые пресеты всех типов мира (`WorldPresets`).
fn type_presets(
    data_dir: &Path,
    registries: &RegistryData,
) -> Vec<(chunkwake_net::play::DynamicWorldType, TypePreset)> {
    use chunkwake_net::play::DynamicWorldType::{Amplified, Flat, LargeBiomes, Normal};
    let mut out = Vec::new();
    for (world_type, name) in [
        (Normal, "normal"),
        (Flat, "flat"),
        (LargeBiomes, "large_biomes"),
        (Amplified, "amplified"),
    ] {
        let (dimension, settings) = match level::changed_type_preset(data_dir, name) {
            Ok(Some(changed)) => changed,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!("{e}; using the built-in preset");
                continue;
            }
        };
        let id = match registries.network_id("dimension_type", &dimension.dimension_type) {
            Ok(id) => id,
            Err(e) => {
                tracing::warn!("world preset {name}: {e}; using the built-in preset");
                continue;
            }
        };
        let base = |settings: &str, source: Option<&str>, biome: Option<&str>| {
            let (block, fluid, fallback) = level::noise_defaults(data_dir, settings);
            DynamicBase::new(
                data_dir,
                &dimension.dimension_type,
                id,
                settings,
                &block,
                &fluid,
                &fallback,
                source,
                biome,
            )
        };
        let preset = match &dimension.generator {
            level::CustomGenerator::Flat(_) => TypePreset {
                base: base("minecraft:overworld", None, None),
                flat: Some(settings),
            },
            level::CustomGenerator::Noise {
                settings,
                biome_source,
                biome,
            } => TypePreset {
                base: base(settings, biome_source.as_deref(), biome.as_deref()),
                flat: None,
            },
        };
        out.push((world_type, preset));
    }
    out
}

/// Плоский динамический мир: слои из `WorldCreator.generatorSettings`
/// (`{"layers":…}`), пресета или `classic_flat`.
#[allow(clippy::too_many_arguments)]
fn dynamic_flat_generator(
    data_dir: &Path,
    settings: Option<&str>,
    states: &HashMap<String, u32>,
    biome_ids: &HashMap<String, u32>,
    fallback_biome: u32,
    block_bits: u32,
    biome_bits: u32,
    seed: i64,
    height: i32,
    sky: bool,
) -> Result<chunkwake_net::play::DynamicGen, String> {
    let flat = level::flat_settings(data_dir, settings.unwrap_or(""))?;
    let layers = flat
        .layers
        .iter()
        .map(|(name, count)| {
            states
                .get(name)
                .map(|state| (*state, *count))
                .ok_or_else(|| format!("flat layer: неизвестный блок {name}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if layers.is_empty() {
        return Err("flat: нет слоёв".into());
    }
    let biome = biome_ids
        .get(&flat.biome)
        .copied()
        .unwrap_or(fallback_biome);
    let sections = (height.div_euclid(16)).max(1) as usize;
    let template = ChunkColumn::flat(&layers, sections, biome, block_bits, biome_bits, sky);
    let terrain: chunkwake_net::play::TerrainFn =
        std::sync::Arc::new(move |_, _| Some(template.clone()));
    Ok(chunkwake_net::play::DynamicGen {
        seed,
        terrain: Some(terrain),
        trim_idle: None,
        locate_biome: None,
        locate_structure: None,
        structures_at: None,
        structures_full_at: None,
        structure_start_at: None,
        structure_list: None,
    })
}

/// `DEBUG_ALL_BLOCK_STATES`: барьерный пол на y=60 и все состояния блоков
/// сеткой через один блок на y=70 (`DebugLevelSource`).
#[allow(clippy::too_many_arguments)]
fn dynamic_debug_generator(
    all_states: &std::sync::Arc<Vec<u32>>,
    states: &HashMap<String, u32>,
    biome_ids: &HashMap<String, u32>,
    fallback_biome: u32,
    block_bits: u32,
    biome_bits: u32,
    seed: i64,
    min_y: i32,
    height: i32,
    sky: bool,
) -> Result<chunkwake_net::play::DynamicGen, String> {
    let barrier = states
        .get("minecraft:barrier")
        .copied()
        .ok_or("DEBUG_ALL_BLOCK_STATES: нет minecraft:barrier")?;
    let biome = biome_ids
        .get("minecraft:plains")
        .copied()
        .unwrap_or(fallback_biome);
    let all_states = all_states.clone();
    let count = all_states.len();
    let grid_width = (count as f64).sqrt().ceil() as i32;
    let grid_height = (count as f64 / grid_width.max(1) as f64).ceil() as i32;
    let sections = (height.div_euclid(16)).max(1) as usize;
    let terrain: chunkwake_net::play::TerrainFn = std::sync::Arc::new(move |cx, cz| {
        let barrier_y = 60 - min_y;
        let block_y = 70 - min_y;
        if barrier_y < 0 || block_y < 0 || barrier_y >= height || block_y >= height {
            return None;
        }
        let mut column = ChunkColumn::flat(&[], sections, biome, block_bits, biome_bits, sky);
        for lz in 0..16 {
            for lx in 0..16 {
                column.set_block(lx, barrier_y as usize, lz, barrier);
            }
        }
        for lz in 0..16 {
            let z = cz * 16 + lz as i32;
            if z <= 0 || z % 2 == 0 {
                continue;
            }
            for lx in 0..16 {
                let x = cx * 16 + lx as i32;
                if x <= 0 || x % 2 == 0 {
                    continue;
                }
                let gx = x / 2;
                let gz = z / 2;
                if gx > grid_width || gz > grid_height {
                    continue;
                }
                let index = (gx * grid_width + gz).unsigned_abs() as usize;
                if let Some(&state) = all_states.get(index) {
                    column.set_block(lx, block_y as usize, lz, state);
                }
            }
        }
        Some(column)
    });
    Ok(chunkwake_net::play::DynamicGen {
        seed,
        terrain: Some(terrain),
        trim_idle: None,
        locate_biome: None,
        locate_structure: None,
        structures_at: None,
        structures_full_at: None,
        structure_start_at: None,
        structure_list: None,
    })
}

/// Флаги `shouldGenerateDecorations/Mobs/Structures` Java-генератора.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PluginChunkFlags {
    decorations: bool,
    mobs: bool,
    structures: bool,
}

impl PluginChunkFlags {
    fn from_bits(bits: u8) -> Self {
        Self {
            decorations: bits & chunkwake_bridge::CHUNK_FLAG_DECORATIONS != 0,
            mobs: bits & chunkwake_bridge::CHUNK_FLAG_MOBS != 0,
            structures: bits & chunkwake_bridge::CHUNK_FLAG_STRUCTURES != 0,
        }
    }
}

struct DecodedPluginChunk {
    states: Vec<u32>,
    biomes: Option<Vec<u32>>,
    flags: PluginChunkFlags,
    /// Блок-сущности популяторов: номер блока в чанке и его NBT.
    tiles: Vec<(usize, chunkwake_world::nbt::Compound)>,
}

/// Разобрать ответ Java-`ChunkGenerator`:
/// `[флаги][состояния u16 BE][биомы u16 BE][строки <номер блока> <NBT>]`.
fn decode_plugin_chunk_parts(bytes: &[u8], height: usize) -> Option<DecodedPluginChunk> {
    if height == 0 || !height.is_multiple_of(16) {
        return None;
    }
    let (&flags, _) = bytes.split_first()?;
    if flags & !chunkwake_bridge::CHUNK_FLAG_KNOWN != 0 {
        tracing::warn!("plugin generator: неизвестные флаги {flags}");
        return None;
    }
    let states_len = height * 256;
    let biomes_len = (height / 16) * 64;
    let has_biomes = flags & chunkwake_bridge::CHUNK_FLAG_BIOMES != 0;
    let expected = 1 + states_len * 2 + if has_biomes { biomes_len * 2 } else { 0 };
    let has_tiles = flags & chunkwake_bridge::CHUNK_FLAG_TILES != 0;
    if bytes.len() < expected || (bytes.len() > expected && !has_tiles) {
        tracing::warn!(
            "plugin generator: ответ {} байт, ожидалось {expected}",
            bytes.len()
        );
        return None;
    }
    let u16_at = |offset: usize| u32::from(u16::from_be_bytes([bytes[offset], bytes[offset + 1]]));
    let mut states = Vec::with_capacity(states_len);
    for i in 0..states_len {
        states.push(u16_at(1 + i * 2));
    }
    let biomes = if has_biomes {
        let base = 1 + states_len * 2;
        let mut biomes = Vec::with_capacity(biomes_len);
        for i in 0..biomes_len {
            biomes.push(u16_at(base + i * 2));
        }
        Some(biomes)
    } else {
        None
    };
    let tiles = String::from_utf8_lossy(&bytes[expected..])
        .lines()
        .filter_map(|line| {
            let (at, nbt) = line.split_once(' ')?;
            let at = at.parse::<usize>().ok().filter(|at| *at < states_len)?;
            Some((at, chunkwake_net::play::plugin_tile_nbt(nbt)?))
        })
        .collect();
    Some(DecodedPluginChunk {
        states,
        biomes,
        tiles,
        flags: PluginChunkFlags::from_bits(flags),
    })
}

/// `spread` раскладывает биомы провайдера, заданные клетками 4×4×4, по блокам.
fn column_from_plugin(
    decoded: &DecodedPluginChunk,
    spread: impl Fn(&[u32]) -> Vec<chunkwake_world::Biomes>,
    block_bits: u32,
    biome_bits: u32,
    fallback_biome: u32,
    sky: bool,
) -> ChunkColumn {
    match &decoded.biomes {
        Some(biomes) => ChunkColumn::from_blocks_with_biomes(
            &decoded.states,
            spread(biomes),
            block_bits,
            biome_bits,
            sky,
        ),
        None => {
            ChunkColumn::from_blocks(&decoded.states, fallback_biome, block_bits, biome_bits, sky)
        }
    }
}

#[cfg(test)]
fn decode_plugin_chunk(
    bytes: &[u8],
    block_bits: u32,
    biome_bits: u32,
    fallback_biome: u32,
    height: usize,
    sky: bool,
) -> Option<ChunkColumn> {
    let decoded = decode_plugin_chunk_parts(bytes, height)?;
    Some(column_from_plugin(
        &decoded,
        |quarts| chunkwake_world::spread_alone(0, [0, 0], 0, quarts),
        block_bits,
        biome_bits,
        fallback_biome,
        sky,
    ))
}

fn plugin_raw_chunk(key: &str, cx: i32, cz: i32, height: usize) -> Option<DecodedPluginChunk> {
    let bytes = chunkwake_bridge::plugin_chunk(key, cx, cz, height)?;
    decode_plugin_chunk_parts(&bytes, height)
}

/// Создать блок-сущности по умолчанию для блоков, которые генератор или
/// популятор плагина записал напрямую в `ChunkData` (без прохода через
/// `LevelChunk.setBlockState`). Возвращает число добавленных блок-сущностей.
fn attach_plugin_block_entities(
    column: &mut ChunkColumn,
    cx: i32,
    cz: i32,
    min_y: i32,
    state_names: &[Arc<str>],
) -> usize {
    let height = column.sections.len() * 16;
    let mut cache: HashMap<u32, Option<chunkwake_world::BlockEntity>> = HashMap::new();
    let mut added = 0;
    for y in 0..height {
        for z in 0..16 {
            for x in 0..16 {
                let state = column.block(x, y, z);
                let entity = cache.entry(state).or_insert_with(|| {
                    state_names
                        .get(state as usize)
                        .and_then(|name| chunkwake_net::play::generated_block_entity(name))
                });
                if let Some(be) = entity {
                    let pos = [cx * 16 + x as i32, min_y + y as i32, cz * 16 + z as i32];
                    // Структуры/генератор могли уже положить сюда NBT с
                    // LootTable/Items — не затираем игровые данные.
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        column.block_entities.entry(pos)
                    {
                        slot.insert(be.clone());
                        added += 1;
                    }
                }
            }
        }
    }
    added
}

/// Чанк от Java-`ChunkGenerator` (`chunkwake_bridge::plugin_chunk`): состояния,
/// биомы (если провайдер задан) и наложенные базовые украшения/структуры,
/// когда `shouldGenerateDecorations` вернул true.
#[allow(clippy::too_many_arguments)]
fn plugin_generator_chunk(
    key: &str,
    zoom_seed: i64,
    cx: i32,
    cz: i32,
    block_bits: u32,
    biome_bits: u32,
    fallback_biome: u32,
    min_y: i32,
    height: usize,
    sky: bool,
    state_names: &[Arc<str>],
    overlay: Option<&Arc<chunkwake_worldgen::pipeline::Overworld>>,
) -> Option<ChunkColumn> {
    let mut decoded = plugin_raw_chunk(key, cx, cz, height)?;
    let flags = decoded.flags;
    let overlay_chunk = match overlay {
        Some(world) if flags.decorations => {
            let center_flags = chunkwake_worldgen::pipeline::PluginOverlayFlags {
                decorations: flags.decorations,
                structures: flags.structures,
            };
            let neighbor_flags = std::sync::Mutex::new(HashMap::<
                (i32, i32),
                chunkwake_worldgen::pipeline::PluginOverlayFlags,
            >::new());

            {
                let center = &decoded;
                let terrain =
                    |fcx: i32, fcz: i32| -> Option<chunkwake_worldgen::pipeline::PluginTerrain> {
                        if fcx == cx && fcz == cz {
                            return Some((center.states.clone(), center.biomes.clone()));
                        }
                        plugin_raw_chunk(key, fcx, fcz, height).map(|d| (d.states, d.biomes))
                    };
                let flags_fn =
                    |fcx: i32, fcz: i32| -> chunkwake_worldgen::pipeline::PluginOverlayFlags {
                        if fcx == cx && fcz == cz {
                            return center_flags;
                        }
                        let pos = (fcx, fcz);
                        if let Some(found) = neighbor_flags.lock().unwrap().get(&pos).copied() {
                            return found;
                        }
                        let bits = chunkwake_bridge::plugin_chunk_flags(key, fcx, fcz).unwrap_or(0);
                        let parsed = chunkwake_worldgen::pipeline::PluginOverlayFlags {
                            decorations: bits & chunkwake_bridge::CHUNK_FLAG_DECORATIONS != 0,
                            structures: bits & chunkwake_bridge::CHUNK_FLAG_STRUCTURES != 0,
                        };
                        neighbor_flags.lock().unwrap().insert(pos, parsed);
                        parsed
                    };
                world.plugin_chunk(cx, cz, &terrain, &flags_fn)
            }
        }
        _ => None,
    };
    if let Some(overlay_chunk) = &overlay_chunk {
        let n = overlay_chunk.states.len().min(decoded.states.len());
        // Украшения легли поверх блока популятора: его NBT там больше ни к чему.
        let DecodedPluginChunk { tiles, states, .. } = &mut decoded;
        tiles.retain(|(at, _)| *at >= n || overlay_chunk.states[*at] == states[*at]);
        decoded.states[..n].copy_from_slice(&overlay_chunk.states[..n]);
    }
    let mut column = column_from_plugin(
        &decoded,
        |quarts| chunkwake_world::spread_alone(zoom_seed, [cx, cz], min_y >> 2, quarts),
        block_bits,
        biome_bits,
        fallback_biome,
        sky,
    );
    if let Some(mut overlay_chunk) = overlay_chunk {
        for (pos, id, nbt) in overlay_chunk.block_entities.drain(..) {
            column
                .block_entities
                .entry(pos)
                .or_insert(chunkwake_world::BlockEntity { id, nbt });
        }
        column.entities.append(&mut overlay_chunk.entities);
        column.fluid_posts.append(&mut overlay_chunk.fluid_posts);
        column.block_ticks.append(&mut overlay_chunk.block_ticks);
    }
    attach_plugin_block_entities(&mut column, cx, cz, min_y, state_names);
    merge_plugin_tiles(&mut column, cx, cz, min_y, decoded.tiles);
    column.skip_initial_mobs = !flags.mobs;
    Some(column)
}

/// Наложить NBT, записанный популяторами плагина, на блок-сущности чанка.
fn merge_plugin_tiles(
    column: &mut ChunkColumn,
    cx: i32,
    cz: i32,
    min_y: i32,
    tiles: Vec<(usize, chunkwake_world::nbt::Compound)>,
) {
    for (at, nbt) in tiles {
        let (x, y, z) = (at % 16, at / 256, at / 16 % 16);
        let pos = [cx * 16 + x as i32, min_y + y as i32, cz * 16 + z as i32];
        if let Some(be) = column.block_entities.get_mut(&pos) {
            be.nbt.extend(nbt);
        }
    }
}

/// Обернуть террейн динамического мира: при активном Java-`ChunkGenerator`
/// чанк отдаёт плагин, иначе (или при ошибке) — базовый генератор.
#[allow(clippy::too_many_arguments)]
fn wrap_plugin_terrain(
    key: &str,
    seed: i64,
    generator: chunkwake_net::play::DynamicGen,
    block_bits: u32,
    biome_bits: u32,
    fallback_biome: u32,
    min_y: i32,
    height: i32,
    sky: bool,
    state_names: &Arc<Vec<Arc<str>>>,
    overlay: Option<Arc<chunkwake_worldgen::pipeline::Overworld>>,
) -> chunkwake_net::play::DynamicGen {
    if key.is_empty() || height <= 0 {
        return generator;
    }
    let key = key.to_owned();
    let zoom_seed = chunkwake_worldgen::biome::zoom_seed(seed);
    let height = height as usize;
    let state_names = Arc::clone(state_names);
    let base = generator.terrain.clone();
    let terrain: chunkwake_net::play::TerrainFn = std::sync::Arc::new(move |cx, cz| {
        if chunkwake_net::play::plugin_generator_active(&key)
            && let Some(column) = plugin_generator_chunk(
                &key,
                zoom_seed,
                cx,
                cz,
                block_bits,
                biome_bits,
                fallback_biome,
                min_y,
                height,
                sky,
                &state_names,
                overlay.as_ref(),
            )
        {
            return Some(column);
        }
        base.as_ref().and_then(|terrain| terrain(cx, cz))
    });
    let mut generator = generator;
    generator.terrain = Some(terrain);
    generator
}

/// Фабрика генераторов динамических миров (`WorldCreator`): окружение, тип,
/// `generatorSettings` и свой сид. Строится лениво — предвыделенные слоты не
/// держат копии генераторов до создания мира.
#[allow(clippy::too_many_arguments)]
fn dynamic_world_factory(
    data_dir: &Path,
    data_version: i32,
    base_noise: Option<&level::Noise>,
    blocks: &Blocks,
    state_names: &Arc<Vec<Arc<str>>>,
    biome_ids: &HashMap<String, u32>,
    fallback_biome: u32,
    dim: chunkwake_data::world::DimensionType,
    nether: Option<DynamicBase>,
    end: Option<DynamicBase>,
    presets: Vec<(chunkwake_net::play::DynamicWorldType, TypePreset)>,
    memory: crate::config::MemoryBudget,
    palette: chunkwake_worldgen::feature::Palette,
) -> chunkwake_net::play::DynamicFactoryFn {
    let data_dir = data_dir.to_path_buf();
    let base_noise = base_noise.cloned();
    // Имена → состояния по умолчанию: `Blocks` целиком не нужен, а `Arc`
    // позволяет фабрике жить в `PlayPlan` без заимствований.
    let states = std::sync::Arc::new(blocks.defaults());
    let all_states = std::sync::Arc::new(
        (0..blocks.state_count() as u32)
            .filter(|id| blocks.state(*id).is_some())
            .collect::<Vec<u32>>(),
    );
    let state_names = Arc::clone(state_names);
    let biome_ids = std::sync::Arc::new(biome_ids.clone());
    let block_bits = bits_for(blocks.state_count());
    let biome_bits = bits_for(biome_ids.len());
    let (min_y, height) = (dim.min_y, dim.height);
    let sky = dim.has_skylight;
    std::sync::Arc::new(move |spec: &chunkwake_net::play::DynamicSpec| {
        use chunkwake_net::play::{DynamicEnvironment, DynamicWorldType};
        let state = |name: &str| states.get(name).copied();
        let preset = presets
            .iter()
            .find(|(t, _)| spec.environment == DynamicEnvironment::Normal && *t == spec.world_type)
            .map(|(_, preset)| preset);
        let base = match spec.environment {
            DynamicEnvironment::Normal => preset.map(|preset| &preset.base),
            DynamicEnvironment::Nether => nether.as_ref(),
            DynamicEnvironment::End => end.as_ref(),
        };
        let (env_min_y, env_height, env_sky) = match base {
            Some(base) => (base.min_y, base.height, base.sky),
            None => (min_y, height, sky),
        };
        let wrap = |generator, overlay| {
            wrap_plugin_terrain(
                &spec.key,
                spec.seed,
                generator,
                block_bits,
                biome_bits,
                fallback_biome,
                env_min_y,
                env_height,
                env_sky,
                &state_names,
                overlay,
            )
        };
        if spec.world_type == DynamicWorldType::DebugAllBlockStates {
            if spec.environment != DynamicEnvironment::Normal {
                return Err("DEBUG_ALL_BLOCK_STATES: только обычное окружение".into());
            }
            return dynamic_debug_generator(
                &all_states,
                &states,
                &biome_ids,
                fallback_biome,
                block_bits,
                biome_bits,
                spec.seed,
                min_y,
                height,
                sky,
            )
            .map(|generator| wrap(generator, None));
        }
        let preset_flat = preset.and_then(|preset| preset.flat.as_deref());
        let flat_like = spec.world_type == DynamicWorldType::Flat
            || preset_flat.is_some()
            || spec.generator_settings.as_deref().is_some_and(|settings| {
                settings.trim_start().starts_with('{') && settings.contains("\"layers\"")
            });
        if flat_like {
            return dynamic_flat_generator(
                &data_dir,
                spec.generator_settings
                    .as_deref()
                    .filter(|settings| !settings.trim().is_empty())
                    .or(preset_flat),
                &states,
                &biome_ids,
                fallback_biome,
                block_bits,
                biome_bits,
                spec.seed,
                env_height,
                env_sky,
            )
            .map(|generator| wrap(generator, None));
        }
        if let Some(base) = base {
            let built = build_dimension_with_state(
                &data_dir,
                spec.seed,
                data_version,
                &state,
                block_bits,
                &biome_ids,
                base.dimension_type,
                &base.key,
                &base.settings,
                &base.default_block,
                &base.default_fluid,
                &base.fallback_biome,
                base.biome_source.as_deref(),
                base.fixed_biome.as_deref(),
                memory,
                palette.clone(),
            )?;
            let Some((dim, overlay_world)) = built else {
                return Err(format!("{}: генератор не собрался", base.key));
            };
            return Ok(wrap(
                chunkwake_net::play::DynamicGen {
                    seed: spec.seed,
                    terrain: dim.terrain,
                    trim_idle: dim.trim_idle,
                    locate_biome: dim.locate_biome,
                    locate_structure: dim.locate_structure,
                    structures_at: dim.structures_at,
                    structures_full_at: dim.structures_full_at,
                    structure_start_at: dim.structure_start_at,
                    structure_list: dim.structure_list,
                },
                Some(overlay_world),
            ));
        }
        let mut noise = base_noise.clone().unwrap_or_else(level::Noise::overworld);
        match spec.world_type {
            DynamicWorldType::LargeBiomes => noise.settings = "minecraft:large_biomes".into(),
            DynamicWorldType::Amplified => noise.settings = "minecraft:amplified".into(),
            DynamicWorldType::SingleBiomeSurface => {
                noise.biome = spec
                    .generator_settings
                    .clone()
                    .or(noise.biome)
                    .map(|biome| biome.trim().to_owned())
                    .filter(|biome| !biome.is_empty());
            }
            DynamicWorldType::Normal | DynamicWorldType::Flat => {
                if let Some(settings) = spec.generator_settings.as_deref() {
                    let settings = settings.trim();
                    // Идентификатор пресета/`noise_settings`; JSON шума не
                    // поддерживаем — он уже обработан как плоский выше.
                    if !settings.is_empty() && !settings.starts_with('{') {
                        noise.settings = settings.to_owned();
                    }
                }
            }
            DynamicWorldType::DebugAllBlockStates => {
                return Err("DEBUG_ALL_BLOCK_STATES: отдельный debug-мир не поддержан".into());
            }
        }
        let pipeline = load_noise_pipeline(
            &data_dir,
            spec.seed,
            Some(data_version),
            &noise,
            &state,
            &biome_ids,
            min_y,
            height,
            memory,
            &palette,
        )?;
        let world = pipeline.world;
        let overlay_world = world.clone();
        let terrain =
            terrain_from_pipeline(world.clone(), block_bits, biome_bits, fallback_biome, sky);
        let trim_world = world.clone();
        let trim_idle: chunkwake_net::play::TerrainTrimFn =
            std::sync::Arc::new(move || trim_world.trim_idle());
        let locate_world = world.clone();
        let locate_biome: chunkwake_net::play::LocateFn =
            std::sync::Arc::new(move |name, origin, _excluded| {
                locate_world.locate_biome(name, origin)
            });
        let locate_struct_world = world.clone();
        let locate_structure: chunkwake_net::play::LocateFn =
            std::sync::Arc::new(move |name, origin, excluded| {
                locate_struct_world.locate_structure(name, origin, excluded)
            });
        let structures_full_world = world.clone();
        let list_world = world.clone();
        let structure_list: chunkwake_net::play::StructureListFn =
            std::sync::Arc::new(move |x, z| list_world.structures_referenced(x, z));
        let structure_start_world = world.clone();
        let structures_world = world;
        let structures_at: chunkwake_net::play::StructuresAtFn =
            std::sync::Arc::new(move |pos| structures_world.structures_at(pos));
        let structures_full_at: chunkwake_net::play::StructuresAtFn =
            std::sync::Arc::new(move |pos| structures_full_world.structures_full_at(pos));
        let structure_start_at: chunkwake_net::play::StructureStartAtFn =
            std::sync::Arc::new(move |name, pos| {
                structure_start_world.structure_start_at(name, pos)
            });
        Ok(wrap(
            chunkwake_net::play::DynamicGen {
                seed: spec.seed,
                terrain: Some(terrain),
                trim_idle: Some(trim_idle),
                locate_biome: Some(locate_biome),
                locate_structure: Some(locate_structure),
                structures_at: Some(structures_at),
                structures_full_at: Some(structures_full_at),
                structure_start_at: Some(structure_start_at),
                structure_list: Some(structure_list),
            },
            Some(overlay_world),
        ))
    })
}

pub fn build_play_plan(
    data_dir: &Path,
    boot: Boot,
    props: &Properties,
    world_dir: &Path,
) -> Result<(PlayPlan, WorldStorage), String> {
    let memory = crate::config::MemoryBudget::resolve(props.memory_profile, props.view_distance);
    let s = |e: chunkwake_data::DataError| e.to_string();
    let t = std::time::Instant::now();
    let Boot {
        world_version,
        packets,
        builtin,
        registries,
        blocks,
        dimension: dim,
        light: light_rows,
        items: item_info,
        tools,
        recipes,
        enchanting,
        enchantment_names,
        enchantment_lines,
        hardness,
        sturdy,
        requires_tool,
        ..
    } = boot;
    let data_version = world_version;
    let level = level::load_or_create(
        world_dir,
        data_dir,
        &props.level_seed,
        &props.level_type,
        &props.generator_settings,
        data_version,
    )?;
    // `dimensions.minecraft:overworld.type` пресета: своя высота/небо.
    let dimension_type = match &level.kind {
        level::Kind::Noise(noise) => noise
            .dimension_type
            .as_deref()
            .unwrap_or("minecraft:overworld"),
        level::Kind::Flat(_) => "minecraft:overworld",
    };
    let dim = if dimension_type == "minecraft:overworld" {
        dim
    } else {
        chunkwake_data::world::DimensionType::load(data_dir, dimension_type).unwrap_or(dim)
    };
    match &level.kind {
        level::Kind::Noise(noise) => {
            if let Some(biome) = &noise.biome {
                tracing::info!(
                    "world: seed {}, noise {}, biome {biome}",
                    level.seed,
                    noise.settings
                );
            } else {
                tracing::info!("world: seed {}, noise {}", level.seed, noise.settings);
            }
        }
        level::Kind::Flat(flat) => tracing::info!(
            "world: seed {}, flat {}",
            level.seed,
            flat.layers
                .iter()
                .map(|(b, h)| format!("{h}×{}", b.trim_start_matches("minecraft:")))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
    let biome_name = match &level.kind {
        level::Kind::Flat(flat) => flat.biome.as_str(),
        level::Kind::Noise(noise) => noise.biome.as_deref().unwrap_or("minecraft:plains"),
    };
    let biome = registries
        .network_id("worldgen/biome", biome_name)
        .or_else(|_| registries.network_id("worldgen/biome", "minecraft:plains"))
        .map_err(s)?;
    let biomes: Vec<String> = registries
        .synchronized
        .iter()
        .find(|r| r.name == "worldgen/biome")
        .map(|r| r.entries.clone())
        .unwrap_or_default();
    let biome_count = biomes.len().max(1);
    // Имя → сетевой ID: климат выбирает биом по имени, сервер по своему реестру.
    let biome_ids: std::collections::HashMap<String, u32> = biomes
        .iter()
        .enumerate()
        .map(|(i, name)| (name.clone(), i as u32))
        .collect();

    let mut states = Vec::new();
    if let level::Kind::Flat(flat) = &level.kind {
        for (name, n) in &flat.layers {
            states.push((blocks.default_state(name).map_err(s)? as u32, *n));
        }
    }
    let top = match &level.kind {
        level::Kind::Flat(flat) => flat.layers.iter().map(|l| l.1).sum::<usize>() as f64,
        level::Kind::Noise(_) => 0.0,
    };
    let t_light = std::time::Instant::now();
    let light = std::sync::Arc::new(chunkwake_world::light::LightTable::new(light_rows));
    tracing::debug!("light table {} ms", t_light.elapsed().as_millis());
    let t_chunk = std::time::Instant::now();
    let mut chunk = ChunkColumn::flat(
        &states,
        dim.sections(),
        biome as u32,
        bits_for(blocks.state_count()),
        bits_for(biome_count),
        dim.has_skylight,
    );
    tracing::debug!("template column {} ms", t_chunk.elapsed().as_millis());
    let t_relight = std::time::Instant::now();
    chunkwake_world::light::relight_column(&mut chunk, &light);
    tracing::debug!("template relight {} ms", t_relight.elapsed().as_millis());

    let block_bits = bits_for(blocks.state_count());
    let biome_bits = bits_for(biome_count);
    let poi_tags = chunkwake_net::play::load_poi_tags(data_dir);
    let structure_names = chunkwake_net::play::structure_names(data_dir);
    chunkwake_world::set_fluid_states(fluid_states(&blocks.states()));
    chunkwake_world::set_state_flags(state_flags(&blocks.states()));
    chunkwake_world::set_extra_flags(extra_flags(&blocks.states()));
    chunkwake_world::set_rare_flags(rare_flags(&blocks.states()));
    chunkwake_world::set_poi_bits(poi_bits(&blocks.states()));
    chunkwake_world::set_height_classes(height_classes(data_dir, &blocks.states())?);
    let palette = chunkwake_worldgen::feature::Palette::new(data_dir, &blocks.states(), &|name| {
        blocks.default_state(name).ok().map(|s| s as u32)
    });
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("после Palette::new");
    // Ад и Край: у ванили они есть в любом пресете `world_preset`, плоский
    // мир и пустота тоже получают обычные `nether` и `end`. Строятся в своих
    // потоках, пока этот строит оверворлд: генераторы независимы, а старт
    // сервера раньше ждал все три по очереди.
    let (nether_over, end_over) = match &level.kind {
        level::Kind::Noise(noise) => (
            noise.dimensions.get("minecraft:the_nether").cloned(),
            noise.dimensions.get("minecraft:the_end").cloned(),
        ),
        level::Kind::Flat(_) => (None, None),
    };
    let nether_key = nether_over
        .as_ref()
        .and_then(|o| o.dimension_type.clone())
        .unwrap_or_else(|| "minecraft:the_nether".into());
    let end_key = end_over
        .as_ref()
        .and_then(|o| o.dimension_type.clone())
        .unwrap_or_else(|| "minecraft:the_end".into());
    let nether_type = registries
        .network_id("dimension_type", &nether_key)
        .or_else(|_| registries.network_id("dimension_type", "minecraft:the_nether"))
        .map_err(s)?;
    let end_type = registries
        .network_id("dimension_type", &end_key)
        .or_else(|_| registries.network_id("dimension_type", "minecraft:the_end"))
        .map_err(s)?;
    let nether_settings = nether_over
        .as_ref()
        .map_or_else(|| "minecraft:nether".to_owned(), |o| o.settings.clone());
    let end_settings = end_over
        .as_ref()
        .map_or_else(|| "minecraft:end".to_owned(), |o| o.settings.clone());
    let (overworld_parts, nether_dim, end_dim) = std::thread::scope(|scope| {
        let nether = scope.spawn(|| {
            build_dimension(
                data_dir,
                level.seed,
                data_version,
                &blocks,
                &biome_ids,
                nether_type,
                &nether_key,
                &nether_settings,
                "minecraft:netherrack",
                "minecraft:lava",
                "minecraft:nether_wastes",
                nether_over.as_ref().and_then(|o| o.biome_source.as_deref()),
                nether_over.as_ref().and_then(|o| o.biome.as_deref()),
                memory,
                palette.clone(),
            )
        });
        let end = scope.spawn(|| {
            build_dimension(
                data_dir,
                level.seed,
                data_version,
                &blocks,
                &biome_ids,
                end_type,
                &end_key,
                &end_settings,
                "minecraft:end_stone",
                "minecraft:air",
                "minecraft:the_end",
                end_over.as_ref().and_then(|o| o.biome_source.as_deref()),
                end_over.as_ref().and_then(|o| o.biome.as_deref()),
                memory,
                palette.clone(),
            )
        });
        let overworld = (|| -> Result<_, String> {
            Ok(match &level.kind {
                level::Kind::Flat(_) => {
                    // Ванильный `FlatLevelGeneratorSettings.seaLevel` — на 1
                    // выше нижней секции (для 1.18+ это -63, не 63).
                    let sea = dim.min_y + 1;
                    (
                        None, None, None, None, None, None, None, None, None, sea, true,
                    )
                }
                level::Kind::Noise(noise) => {
                    let state = |name: &str| blocks.default_state(name).ok().map(|s| s as u32);
                    let pipeline = load_noise_pipeline(
                        data_dir,
                        level.seed,
                        Some(data_version),
                        noise,
                        &state,
                        &biome_ids,
                        dim.min_y,
                        dim.height,
                        memory,
                        &palette,
                    )?;
                    let sea = pipeline.sea_level;
                    let fixed = noise.biome.is_some();
                    let climate = pipeline.has_biomes;
                    let overworld = pipeline.world;
                    // `NoiseSpawnFinder.findSpawnPosition` даёт точку `(x, 0, z)`;
                    // высоту берём по столбцу этой точки, как `ServerLevel`.
                    let generator = overworld.generator();
                    let stand = generator
                        .spawn_position()
                        .map(|p| {
                            let cx = p[0].div_euclid(16);
                            let cz = p[2].div_euclid(16);
                            let y = stand_on_solid(
                                &generator.fill(cx, cz),
                                generator.height,
                                dim.min_y,
                                p[0],
                                p[2],
                            );
                            [p[0] as f64 + 0.5, y, p[2] as f64 + 0.5]
                        })
                        .unwrap_or([8.5, 64.0, 8.5]);
                    if std::env::var_os("CHUNKWAKE_MEMSTATS").is_some() {
                        let wg = overworld.clone();
                        std::thread::spawn(move || {
                            loop {
                                std::thread::sleep(std::time::Duration::from_secs(10));
                                tracing::info!("memstats gen: {}", wg.mem_stats());
                            }
                        });
                    }
                    // Свет считает пролив при отправке: здесь только блоки.
                    // Тот же генератор отвечает `/locate biome`, не строя чанк.
                    let built = terrain_from_pipeline(
                        overworld.clone(),
                        block_bits,
                        biome_bits,
                        biome as u32,
                        dim.has_skylight,
                    );
                    let locate_world = overworld.clone();
                    let locate: Locate = std::sync::Arc::new(move |name, origin, _excluded| {
                        locate_world.locate_biome(name, origin)
                    });
                    let locate_struct_world = overworld.clone();
                    let locate_structure: Locate =
                        std::sync::Arc::new(move |name, origin, excluded| {
                            locate_struct_world.locate_structure(name, origin, excluded)
                        });
                    let structures_full_world = overworld.clone();
                    let structures_world = overworld.clone();
                    let structures_at: StructuresAtFn =
                        std::sync::Arc::new(move |pos| structures_world.structures_at(pos));
                    let structures_full_at: StructuresAtFn = std::sync::Arc::new(move |pos| {
                        structures_full_world.structures_full_at(pos)
                    });
                    let list_world = overworld.clone();
                    let structure_list: chunkwake_net::play::StructureListFn =
                        std::sync::Arc::new(move |x, z| list_world.structures_referenced(x, z));
                    let structure_start_world = overworld.clone();
                    let structure_start_at: chunkwake_net::play::StructureStartAtFn =
                        std::sync::Arc::new(move |name, pos| {
                            structure_start_world.structure_start_at(name, pos)
                        });
                    let trim_world = overworld;
                    let trim_idle: chunkwake_net::play::TerrainTrimFn =
                        std::sync::Arc::new(move || trim_world.trim_idle());
                    if !fixed && !climate {
                        tracing::warn!(
                            "reports/biomes.csv is missing: the noise world keeps a single biome. \
                             Delete the data cache or rebuild it to get real biomes"
                        );
                    }
                    (
                        Some(built),
                        Some(trim_idle),
                        Some(locate),
                        Some(locate_structure),
                        Some(structures_at),
                        Some(structures_full_at),
                        Some(structure_start_at),
                        Some(structure_list),
                        Some(stand),
                        sea,
                        false,
                    )
                }
            })
        })();
        let nether_dim = nether
            .join()
            .map_err(|_| "nether generator build panicked".to_owned())?;
        let end_dim = end
            .join()
            .map_err(|_| "end generator build panicked".to_owned())?;
        Ok::<_, String>((overworld?, nether_dim?, end_dim?))
    })?;
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("после генераторов измерений");
    let (
        terrain,
        trim_idle,
        locate_biome,
        locate_structure,
        structures_at,
        structures_full_at,
        structure_start_at,
        structure_list,
        spawn_noise,
        sea_level,
        is_flat,
    ) = overworld_parts;

    let dimension = format!("minecraft:{DIMENSION}");
    // Измерения, объявленные датапаком (`data/<ns>/dimension/<name>.json`),
    // кроме трёх встроенных. Они получают свои слоты после слотов `WorldCreator`
    // и попадают в список измерений входа и в план мира.
    let custom_dims = level::custom_dimensions(data_dir);

    let login = Login {
        entity_id: 0,
        hardcore: props.hardcore,
        dimensions: {
            let mut list = vec![dimension.clone()];
            if nether_dim.is_some() {
                list.push("minecraft:the_nether".to_owned());
            }
            if end_dim.is_some() {
                list.push("minecraft:the_end".to_owned());
            }
            for custom in &custom_dims {
                list.push(custom.key.clone());
            }
            list
        },
        max_players: props.max_players as i32,
        view_distance: props.view_distance as i32,
        // За пределами прорисовки чанков нет, поэтому симуляция не больше неё.
        simulation_distance: props.simulation_distance.min(props.view_distance) as i32,
        reduced_debug_info: false,
        show_death_screen: true,
        limited_crafting: false,
        spawn: SpawnInfo {
            dimension_type: registries
                .network_id("dimension_type", &dimension)
                .map_err(s)?,
            dimension,
            game_mode: props.game_mode,
            previous_game_mode: None,
            is_flat,
            last_death: None,
            portal_cooldown: 0,
            sea_level,
        },
        online_mode: props.online_mode,
        enforces_secure_chat: false,
    };
    // Плоский мир: центр блока над верхним слоем, пустой — у уровня моря.
    // Нормальный: точка `NoiseSpawnFinder` и высота её столбца.
    tracing::debug!("world: level and template {} ms", t.elapsed().as_millis());
    let void_platform = matches!(&level.kind, level::Kind::Flat(flat) if flat.void_platform());
    let spawn = if let Some(p) = spawn_noise {
        p
    } else if void_platform {
        // Ноги на блоке над булыжником `(8, minY+3, 8)`.
        [8.5, (dim.min_y + 4) as f64, 8.5]
    } else if let level::Kind::Flat(flat) = &level.kind
        && flat.layers.iter().any(|(b, _)| b != "minecraft:air")
    {
        [8.5, dim.min_y as f64 + top, 8.5]
    } else {
        [8.5, 64.0, 8.5]
    };
    let void_blocks = if void_platform {
        Some((
            blocks.default_state("minecraft:stone").map_err(s)? as u32,
            blocks.default_state("minecraft:cobblestone").map_err(s)? as u32,
        ))
    } else {
        None
    };
    let player_type =
        chunkwake_data::registries::builtin_id_of(&builtin, "entity_type", "minecraft:player")
            .map_err(s)?;
    // Предмет ставит блок с тем же именем (stone → stone), кроме пыли, семян и ягод.
    let items = chunkwake_data::registries::builtin_entries_of(&builtin, "item").map_err(s)?;
    let mut item_blocks = vec![None; items.values().max().map_or(0, |&m| m as usize + 1)];
    for (name, id) in &items {
        if name != "minecraft:air" {
            let block = block_name_for_item(name);
            item_blocks[*id as usize] = blocks.default_state(block).ok().map(|s| s as u32);
        }
    }
    // Имя состояния нужно и миру, и правилам инструментов — один общий список.
    let block_names = Arc::new(state_names(&blocks));
    let loaded = Loaded {
        hardness,
        sturdy,
        requires_tool,
        item_info,
        tools,
        recipes,
        enchanting,
        enchantment_names,
        enchantment_lines,
    };
    let nether_base = nether_dim.as_ref().map(|_| {
        DynamicBase::new(
            data_dir,
            &nether_key,
            nether_type,
            &nether_settings,
            "minecraft:netherrack",
            "minecraft:lava",
            "minecraft:nether_wastes",
            nether_over.as_ref().and_then(|o| o.biome_source.as_deref()),
            nether_over.as_ref().and_then(|o| o.biome.as_deref()),
        )
    });
    let end_base = end_dim.as_ref().map(|_| {
        DynamicBase::new(
            data_dir,
            &end_key,
            end_type,
            &end_settings,
            "minecraft:end_stone",
            "minecraft:air",
            "minecraft:the_end",
            end_over.as_ref().and_then(|o| o.biome_source.as_deref()),
            end_over.as_ref().and_then(|o| o.biome.as_deref()),
        )
    });
    // Фабрика есть и у плоского базового мира: `WorldCreator.type(NORMAL)`
    // должен получить шумовой генератор, а FLAT — свои слои.
    let presets = type_presets(data_dir, &registries);
    let type_dims: Vec<_> = presets
        .iter()
        .map(|(world_type, preset)| {
            let base = &preset.base;
            let sections = base.height.div_euclid(16).max(1) as usize;
            let template = ChunkColumn::flat(
                &[],
                sections,
                biome as u32,
                block_bits,
                biome_bits,
                base.sky,
            );
            (*world_type, base.dimension_type, template, base.min_y)
        })
        .collect();
    let dynamic_factory = Some(dynamic_world_factory(
        data_dir,
        data_version,
        match &level.kind {
            level::Kind::Noise(noise) => Some(noise),
            level::Kind::Flat(_) => None,
        },
        &blocks,
        &block_names,
        &biome_ids,
        biome as u32,
        dim,
        nether_base,
        end_base,
        presets,
        memory,
        palette.clone(),
    ));
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("перед WorldSpec");
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("trees готовы");
    let world = WorldSpec {
        template: chunk.clone(),
        dimensions: {
            let overworld = chunkwake_net::play::DimSpec {
                dimension_type: registries
                    .network_id("dimension_type", dimension_type)
                    .or_else(|_| registries.network_id("dimension_type", "minecraft:overworld"))
                    .map_err(s)?,
                template: chunk.clone(),
                terrain,
                trim_idle,
                locate_biome,
                locate_structure,
                structures_at,
                structures_full_at,
                structure_start_at,
                structure_list,
                void_platform: void_blocks,
                min_y: dim.min_y,
                seed: level.seed,
            };
            let mut list = vec![(chunkwake_net::play::Dimension::Overworld, overworld.clone())];
            if let Some(nether) = nether_dim.clone() {
                list.push((chunkwake_net::play::Dimension::Nether, nether));
            }
            if let Some(end) = end_dim.clone() {
                list.push((chunkwake_net::play::Dimension::End, end));
            }
            for custom in &custom_dims {
                let dim_type = match registries.network_id("dimension_type", &custom.dimension_type)
                {
                    Ok(id) => id,
                    Err(e) => {
                        tracing::warn!(
                            "datapack dimension {}: dimension_type {}: {e}; пропущено",
                            custom.key,
                            custom.dimension_type
                        );
                        continue;
                    }
                };
                let environment = match custom.dimension_type.as_str() {
                    "minecraft:the_nether" => chunkwake_net::play::DynamicEnvironment::Nether,
                    "minecraft:the_end" => chunkwake_net::play::DynamicEnvironment::End,
                    _ => chunkwake_net::play::DynamicEnvironment::Normal,
                };
                let Some(dim) =
                    chunkwake_net::play::register_pack_dimension(&custom.key, environment)
                else {
                    tracing::warn!("datapack dimension {}: слот недоступен", custom.key);
                    continue;
                };
                let spec = match &custom.generator {
                    level::CustomGenerator::Noise {
                        settings,
                        biome_source,
                        biome,
                    } => {
                        let (default_block, default_fluid, fallback_biome) =
                            level::noise_defaults(data_dir, settings);
                        build_dimension(
                            data_dir,
                            level.seed,
                            data_version,
                            &blocks,
                            &biome_ids,
                            dim_type,
                            &custom.dimension_type,
                            settings,
                            &default_block,
                            &default_fluid,
                            &fallback_biome,
                            biome_source.as_deref(),
                            biome.as_deref(),
                            memory,
                            palette.clone(),
                        )
                    }
                    level::CustomGenerator::Flat(flat) => {
                        let Some(dimension_info) = chunkwake_data::world::DimensionType::load(
                            data_dir,
                            &custom.dimension_type,
                        )
                        .ok() else {
                            tracing::warn!(
                                "datapack dimension {}: dimension_type {} не читается",
                                custom.key,
                                custom.dimension_type
                            );
                            continue;
                        };
                        let layers: Vec<(u32, usize)> = flat
                            .layers
                            .iter()
                            .filter_map(|(name, count)| {
                                blocks.default_state(name).ok().map(|s| (s as u32, *count))
                            })
                            .collect();
                        if layers.is_empty() {
                            tracing::warn!(
                                "datapack dimension {}: flat без известных слоёв",
                                custom.key
                            );
                            continue;
                        }
                        let flat_biome = biome_ids.get(&flat.biome).copied().unwrap_or_else(|| {
                            biome_ids
                                .get("minecraft:plains")
                                .copied()
                                .unwrap_or(biome as u32)
                        });
                        let sections = (dimension_info.height.div_euclid(16)).max(1) as usize;
                        let template = ChunkColumn::flat(
                            &layers,
                            sections,
                            flat_biome,
                            block_bits,
                            biome_bits,
                            dimension_info.has_skylight,
                        );
                        let terrain_column = template.clone();
                        let terrain: chunkwake_net::play::TerrainFn =
                            std::sync::Arc::new(move |_, _| Some(terrain_column.clone()));
                        Ok(Some(chunkwake_net::play::DimSpec {
                            dimension_type: dim_type,
                            template,
                            terrain: Some(terrain),
                            trim_idle: None,
                            locate_biome: None,
                            locate_structure: None,
                            structures_at: None,
                            structures_full_at: None,
                            structure_start_at: None,
                            structure_list: None,
                            void_platform: None,
                            min_y: dimension_info.min_y,
                            seed: level.seed,
                        }))
                    }
                };
                match spec {
                    Ok(Some(spec)) => list.push((dim, spec)),
                    Ok(None) => tracing::warn!(
                        "datapack dimension {}: генератор не собрался, измерение пропущено",
                        custom.key
                    ),
                    Err(e) => tracing::warn!(
                        "datapack dimension {}: {e}; измерение пропущено",
                        custom.key
                    ),
                }
            }
            // Слоты под `WorldCreator` сгруппированы по окружению: слот
            // нормального мира наследует шаблон/высоту оверворлда, адо­вый —
            // Ада, крайний — Края. Настоящий генератор со своим сидом ставится
            // лениво при создании мира; пока плагин его не создал, слот выключен.
            let custom_first = chunkwake_net::play::CUSTOM_FIRST;
            let nether_spec = nether_dim.unwrap_or_else(|| overworld.clone());
            let end_spec = end_dim.unwrap_or_else(|| overworld.clone());
            use chunkwake_net::play::DynamicEnvironment::{End, Nether, Normal};
            for (environment, base) in [
                (Normal, &overworld),
                (Nether, &nether_spec),
                (End, &end_spec),
            ] {
                list.extend(
                    chunkwake_net::play::custom_slots_of(environment).map(|slot| {
                        (
                            chunkwake_net::play::Dimension::Custom(custom_first + slot as u8),
                            base.clone(),
                        )
                    }),
                );
            }
            for (world_type, dimension_type, template, min_y) in type_dims {
                let spec = chunkwake_net::play::DimSpec {
                    dimension_type,
                    template,
                    min_y,
                    void_platform: None,
                    ..overworld.clone()
                };
                list.extend(
                    chunkwake_net::play::register_type_slots(world_type)
                        .into_iter()
                        .map(|dim| (dim, spec.clone())),
                );
            }
            list
        },
        trees: std::sync::Arc::new(
            chunkwake_worldgen::feature::RuntimeTrees::load_with_palette(
                data_dir, palette, dim.min_y, dim.height,
            )?,
        ),
        dynamic_factory,
        poi_tags,
        structure_names,
        light: light.clone(),
        item_blocks,
        spawn,
        player_type,
        block_names: block_names.clone(),
        parsers: chunkwake_protocol::text::CommandParsers::load(|registry, name| {
            chunkwake_data::registries::builtin_id_of(&builtin, registry, name).map_err(s)
        })?,
        survival: survival_data(
            data_dir,
            &blocks,
            &block_names,
            &items,
            &builtin,
            &registries,
            loaded,
            props.difficulty,
        )?,
    };
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("после survival_data и WorldSpec");
    let plan = PlayPlan::build(&packets, login, world, props.compression_threshold).map_err(s)?;
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("после PlayPlan::build");
    let mut plan = plan;
    // Командам нужны настройки сервера: правила, белый список и каталог `/reload`.
    // Каталог сервера — родитель каталога мира: там `ops.json` и `server.properties`.
    let server_dir = world_dir.parent().unwrap_or(world_dir);
    let version_protocol = crate::config::read_cached_version(data_dir).map_or(0, |v| v.protocol);
    plan.set_particle_types(
        chunkwake_data::registries::builtin_ids_of(&builtin, "particle_type").map_err(s)?,
    );
    plan.set_command_lang(command_language(data_dir));
    plan.configure(
        &chunkwake_net::play::commands::PlanConfig {
            level_name: &props.level_name,
            motd: &props.motd,
            seed: level.seed,
            version_name: MC_VERSION,
            version_protocol,
            server_dir,
            whitelist: props.white_list,
            pvp: props.pvp,
            allow_flight: props.allow_flight,
        },
        world_dir,
    );
    tracing::debug!("world: play plan {} ms", t.elapsed().as_millis());
    let storage = WorldStorage::new(
        world_dir,
        blocks,
        biomes,
        data_version,
        dim.min_y,
        chunk,
        light,
        items,
        chunkwake_data::registries::builtin_entries_of(&builtin, "mob_effect").map_err(s)?,
        props.region_compression,
    )
    .with_seed(level.seed);
    Ok((plan, storage))
}

/// Имя блока по каждому состоянию: пустая строка у пропущенных ID.
///
/// Строка одна на блок: состояния одного блока ссылаются на общий `Arc<str>`.
fn state_names(blocks: &Blocks) -> Vec<Arc<str>> {
    let mut shared: HashMap<&str, Arc<str>> = HashMap::new();
    (0..blocks.state_count() as u32)
        .map(|id| {
            blocks.state(id).map_or_else(
                || Arc::from(""),
                |(n, _)| {
                    if let Some(name) = shared.get(n) {
                        Arc::clone(name)
                    } else {
                        let name: Arc<str> = Arc::from(n);
                        shared.insert(n, Arc::clone(&name));
                        name
                    }
                },
            )
        })
        .collect()
}

/// Состояния сундуков: по состоянию свойства `facing`, `type` и `waterlogged`.
fn chest_states(
    blocks: &Blocks,
) -> std::collections::HashMap<u32, chunkwake_net::play::ChestState> {
    (0..blocks.state_count() as u32)
        .filter_map(|id| {
            let (name, props) = blocks.state(id)?;
            let (trapped, copper) = match name {
                "minecraft:chest" => (false, 0),
                "minecraft:trapped_chest" => (true, 0),
                "minecraft:copper_chest" => (false, 1),
                "minecraft:exposed_copper_chest" => (false, 2),
                "minecraft:weathered_copper_chest" => (false, 3),
                "minecraft:oxidized_copper_chest" => (false, 4),
                "minecraft:waxed_copper_chest" => (false, 5),
                "minecraft:waxed_exposed_copper_chest" => (false, 6),
                "minecraft:waxed_weathered_copper_chest" => (false, 7),
                "minecraft:waxed_oxidized_copper_chest" => (false, 8),
                _ => return None,
            };
            let get = |k: &str| props.iter().find(|(p, _)| *p == k).map(|&(_, v)| v);
            let facing = ["north", "east", "south", "west"]
                .iter()
                .position(|f| Some(*f) == get("facing"))? as u8;
            let kind = ["single", "left", "right"]
                .iter()
                .position(|t| Some(*t) == get("type"))? as u8;
            Some((
                id,
                chunkwake_net::play::ChestState {
                    trapped,
                    copper,
                    facing,
                    kind,
                    waterlogged: get("waterlogged") == Some("true"),
                },
            ))
        })
        .collect()
}

/// Состояние печи → то же с другим `lit`.
fn furnace_states(blocks: &Blocks) -> std::collections::HashMap<u32, u32> {
    type Key = chunkwake_data::world::BlockState;
    let mut by_props: std::collections::HashMap<Key, u32> = Default::default();
    for id in 0..blocks.state_count() as u32 {
        if let Some((name, props)) = blocks.state(id)
            && chunkwake_data::world::FURNACES.contains(&name)
        {
            by_props.insert((name, props), id);
        }
    }
    by_props
        .iter()
        .filter_map(|((name, props), &id)| {
            let flipped: Vec<_> = props
                .iter()
                .map(|&(k, v)| {
                    let v = if k == "lit" {
                        if v == "true" { "false" } else { "true" }
                    } else {
                        v
                    };
                    (k, v)
                })
                .collect();
            let flipped = chunkwake_data::world::intern_props(&flipped);
            Some((id, *by_props.get(&(*name, flipped))?))
        })
        .collect()
}

/// Ноги игрока на блоке над верхним камнем столбца 8,8. Нет камня — уровень моря.
fn stand_on_solid(
    fill: &[chunkwake_worldgen::Fill],
    height: i32,
    min_y: i32,
    x: i32,
    z: i32,
) -> f64 {
    let lx = (x & 15) as usize;
    let lz = (z & 15) as usize;
    for y in (0..height).rev() {
        let i = (y as usize * 16 + lz) * 16 + lx;
        if fill.get(i) == Some(&chunkwake_worldgen::Fill::Solid) {
            return (min_y + y + 1) as f64;
        }
    }
    64.0
}

/// Твёрдость и дроп блоков, размеры стопок, типы урона.
#[allow(clippy::too_many_arguments)]
fn survival_data(
    data_dir: &Path,
    blocks: &Blocks,
    block_names: &Arc<Vec<Arc<str>>>,
    items: &std::collections::HashMap<String, i32>,
    builtin: &Builtin,
    registries: &RegistryData,
    loaded: Loaded,
    difficulty: Difficulty,
) -> Result<SurvivalData, String> {
    let s = |e: chunkwake_data::DataError| e.to_string();
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("начало survival_data");
    // `LivingEntity.canBeAffected`/`ChargeAttack.dealKnockBack`: id эффектов
    // из реестра `mob_effect`.
    {
        let effects =
            chunkwake_data::registries::builtin_entries_of(builtin, "mob_effect").map_err(s)?;
        chunkwake_net::mobs::set_effect_names(effects.iter().map(|(n, &id)| (n.as_str(), id)));
        chunkwake_net::mobs::set_resistance_effect(effects.get("minecraft:resistance").copied());
        chunkwake_net::mobs::set_movement_effects(
            effects.get("minecraft:speed").copied(),
            effects.get("minecraft:slowness").copied(),
        );
    }
    // Таблицы лута разбираются в фоне: приём игроков их не ждёт.
    let loot = chunkwake_data::world::LootSource::lazy(data_dir);
    let damage = chunkwake_data::registries::builtin_id_of(
        builtin,
        "data_component_type",
        "minecraft:damage",
    )
    .map_err(s)?;
    chunkwake_protocol::inventory::DAMAGE_COMPONENT
        .store(damage, std::sync::atomic::Ordering::Relaxed);
    if let Ok(id) = chunkwake_data::registries::builtin_id_of(
        builtin,
        "data_component_type",
        "minecraft:dyed_color",
    ) {
        chunkwake_protocol::components::DYED_COLOR_COMPONENT
            .store(id, std::sync::atomic::Ordering::Relaxed);
    }
    // Чары, имя и описание предметов: номера компонентов и сетевые ID чар.
    {
        use chunkwake_protocol::components as c;
        let component = |name| {
            chunkwake_data::registries::builtin_id_of(builtin, "data_component_type", name)
                .map_err(s)
        };
        let order = std::sync::atomic::Ordering::Relaxed;
        c::ENCHANTMENTS_COMPONENT.store(component("minecraft:enchantments")?, order);
        c::MAX_STACK_SIZE_COMPONENT.store(component("minecraft:max_stack_size")?, order);
        c::MAX_DAMAGE_COMPONENT.store(component("minecraft:max_damage")?, order);
        c::ENCHANTABLE_COMPONENT.store(component("minecraft:enchantable")?, order);
        c::GLIDER_COMPONENT.store(component("minecraft:glider")?, order);
        c::DAMAGE_RESISTANT_COMPONENT.store(component("minecraft:damage_resistant")?, order);
        c::JUKEBOX_PLAYABLE_COMPONENT.store(component("minecraft:jukebox_playable")?, order);
        c::LODESTONE_TRACKER_COMPONENT.store(component("minecraft:lodestone_tracker")?, order);
        for reg in &registries.synchronized {
            match reg.name.as_str() {
                "damage_type" => c::set_damage_types(reg.entries.clone()),
                "jukebox_song" => c::set_jukebox_songs(reg.entries.clone()),
                _ => {}
            }
        }
        c::CUSTOM_NAME_COMPONENT.store(component("minecraft:custom_name")?, order);
        c::LORE_COMPONENT.store(component("minecraft:lore")?, order);
        c::STORED_ENCHANTMENTS_COMPONENT.store(component("minecraft:stored_enchantments")?, order);
        c::CUSTOM_DATA_COMPONENT.store(component("minecraft:custom_data")?, order);
        c::CHARGED_PROJECTILES_COMPONENT.store(component("minecraft:charged_projectiles")?, order);
        c::CONTAINER_COMPONENT.store(component("minecraft:container")?, order);
        c::POT_DECORATIONS_COMPONENT.store(component("minecraft:pot_decorations")?, order);
        c::REPAIR_COST_COMPONENT.store(component("minecraft:repair_cost")?, order);
        c::TRIM_COMPONENT.store(component("minecraft:trim")?, order);
        c::BANNER_PATTERNS_COMPONENT.store(component("minecraft:banner_patterns")?, order);
        c::BASE_COLOR_COMPONENT.store(component("minecraft:base_color")?, order);
        c::WRITTEN_BOOK_CONTENT_COMPONENT
            .store(component("minecraft:written_book_content")?, order);
        c::WRITABLE_BOOK_CONTENT_COMPONENT
            .store(component("minecraft:writable_book_content")?, order);
        c::FIREWORKS_COMPONENT.store(component("minecraft:fireworks")?, order);
        c::FIREWORK_EXPLOSION_COMPONENT.store(component("minecraft:firework_explosion")?, order);
        c::SIGN_TEXT_FRONT_COMPONENT.store(component("minecraft:sign_text_front")?, order);
        c::SIGN_TEXT_BACK_COMPONENT.store(component("minecraft:sign_text_back")?, order);
        c::BUNDLE_CONTENTS_COMPONENT.store(component("minecraft:bundle_contents")?, order);
        c::RECIPES_COMPONENT.store(component("minecraft:recipes")?, order);
        c::PROFILE_COMPONENT.store(component("minecraft:profile")?, order);
        c::CAN_PLACE_ON_COMPONENT.store(component("minecraft:can_place_on")?, order);
        c::CAN_BREAK_COMPONENT.store(component("minecraft:can_break")?, order);
        c::USE_REMAINDER_COMPONENT.store(component("minecraft:use_remainder")?, order);
        c::FOOD_COMPONENT.store(component("minecraft:food")?, order);
        c::CONSUMABLE_COMPONENT.store(component("minecraft:consumable")?, order);
        c::USE_COOLDOWN_COMPONENT.store(component("minecraft:use_cooldown")?, order);
        c::DEATH_PROTECTION_COMPONENT.store(component("minecraft:death_protection")?, order);
        c::TOOL_COMPONENT.store(component("minecraft:tool")?, order);
        c::EQUIPABLE_COMPONENT.store(component("minecraft:equippable")?, order);
        c::SULFUR_CUBE_CONTENT_COMPONENT.store(component("minecraft:sulfur_cube_content")?, order);
        c::BUCKET_ENTITY_DATA_COMPONENT.store(component("minecraft:bucket_entity_data")?, order);
        c::MAP_ID_COMPONENT.store(component("minecraft:map_id")?, order);
        c::MAP_POST_PROCESSING_COMPONENT.store(component("minecraft:map_post_processing")?, order);
        c::ITEM_NAME_COMPONENT.store(component("minecraft:item_name")?, order);
        c::ITEM_MODEL_COMPONENT.store(component("minecraft:item_model")?, order);
        c::TOOLTIP_STYLE_COMPONENT.store(component("minecraft:tooltip_style")?, order);
        c::NOTE_BLOCK_SOUND_COMPONENT.store(component("minecraft:note_block_sound")?, order);
        c::RARITY_COMPONENT.store(component("minecraft:rarity")?, order);
        c::BLOCK_ENTITY_DATA_COMPONENT.store(component("minecraft:block_entity_data")?, order);
        c::ENTITY_DATA_COMPONENT.store(component("minecraft:entity_data")?, order);
        c::TOOLTIP_DISPLAY_COMPONENT.store(component("minecraft:tooltip_display")?, order);
        c::GLINT_OVERRIDE_COMPONENT
            .store(component("minecraft:enchantment_glint_override")?, order);
        c::CUSTOM_MODEL_DATA_COMPONENT.store(component("minecraft:custom_model_data")?, order);
        c::UNBREAKABLE_COMPONENT.store(component("minecraft:unbreakable")?, order);
        c::POTION_CONTENTS_COMPONENT.store(component("minecraft:potion_contents")?, order);
        c::SUSPICIOUS_STEW_EFFECTS_COMPONENT
            .store(component("minecraft:suspicious_stew_effects")?, order);
        c::INSTRUMENT_COMPONENT.store(component("minecraft:instrument")?, order);
        c::ATTRIBUTE_MODIFIERS_COMPONENT.store(component("minecraft:attribute_modifiers")?, order);
        c::CONTAINER_LOOT_COMPONENT.store(component("minecraft:container_loot")?, order);
        c::OMINOUS_BOTTLE_AMPLIFIER_COMPONENT
            .store(component("minecraft:ominous_bottle_amplifier")?, order);
        c::BLOCK_STATE_COMPONENT.store(component("minecraft:block_state")?, order);
        c::BEES_COMPONENT.store(component("minecraft:bees")?, order);
        c::set_attribute_names(
            chunkwake_data::registries::builtin_entries_of(builtin, "attribute").map_err(s)?,
        );
        c::set_banner_pattern_names(
            registries
                .synchronized
                .iter()
                .find(|r| r.name == "banner_pattern")
                .map_or(Vec::new(), |r| r.entries.clone()),
        );
        c::set_trim_names(
            registries
                .synchronized
                .iter()
                .find(|r| r.name == "trim_material")
                .map_or(Vec::new(), |r| r.entries.clone()),
            registries
                .synchronized
                .iter()
                .find(|r| r.name == "trim_pattern")
                .map_or(Vec::new(), |r| r.entries.clone()),
        );
        c::set_enchantments(loaded.enchantment_names.clone());
    }
    let block_entity_types =
        chunkwake_data::registries::builtin_ids_of(builtin, "block_entity_type").map_err(s)?;
    let mut block_entity_names = vec![
        String::new();
        block_entity_types
            .values()
            .copied()
            .max()
            .map_or(0, |id| id.max(0) as usize + 1)
    ];
    for (name, &id) in &block_entity_types {
        if let Some(slot) = block_entity_names.get_mut(id as usize) {
            *slot = name.clone();
        }
    }
    chunkwake_protocol::components::set_block_entity_types(block_entity_names);
    let _ = chunkwake_world::BLOCK_ENTITY_TYPES.set(block_entity_types);
    let entity_types_for_components =
        chunkwake_data::registries::builtin_ids_of(builtin, "entity_type").map_err(s)?;
    let mut entity_type_names = vec![
        String::new();
        entity_types_for_components
            .values()
            .copied()
            .max()
            .map_or(0, |id| id.max(0) as usize + 1)
    ];
    for (name, &id) in &entity_types_for_components {
        if let Some(slot) = entity_type_names.get_mut(id as usize) {
            *slot = name.clone();
        }
    }
    chunkwake_protocol::components::set_entity_types(entity_type_names);
    // Сундуки: свойства `facing`/`type`/`waterlogged` каждого состояния.
    let chests = chest_states(blocks);
    let furnace_lit = furnace_states(blocks);
    let recipes = loaded.recipes;
    tracing::info!(
        "enchanting: {} enchantments ({} on the table), {} enchantable items",
        loaded.enchanting.defs.len(),
        loaded.enchanting.defs.iter().filter(|d| d.in_table).count(),
        loaded.enchanting.enchantable.len()
    );
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: реестры и компоненты");
    let menu = |name| chunkwake_data::registries::builtin_id_of(builtin, "menu", name).map_err(s);
    let banner_tags = registries
        .tags
        .iter()
        .find(|t| t.registry == "banner_pattern");
    let banner_tag = |name: &str| {
        banner_tags
            .and_then(|t| {
                t.tags
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, ids)| ids.clone())
            })
            .unwrap_or_default()
    };
    let banner_patterns: HashMap<String, i32> = registries
        .synchronized
        .iter()
        .find(|r| r.name == "banner_pattern")
        .map(|r| {
            r.entries
                .iter()
                .enumerate()
                .map(|(i, name)| (name.clone(), i as i32))
                .collect()
        })
        .unwrap_or_default();
    let loom_basic = banner_tag("minecraft:no_item_required");
    let mut loom_special = HashMap::new();
    for (name, &id) in items
        .iter()
        .filter(|(name, _)| name.ends_with("_banner_pattern"))
    {
        let path = data_dir
            .join("reports/minecraft/components/item")
            .join(format!("{}.json", name.trim_start_matches("minecraft:")));
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(report) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let Some(tag) = report
            .pointer("/components/minecraft:provides_banner_patterns")
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        if let Some(tag) = tag.strip_prefix('#') {
            let ids = banner_tag(tag);
            if !ids.is_empty() {
                loom_special.insert(id, ids);
            }
        }
    }
    // Типы сущностей из `server.jar`: дальность слежения и данные видов мобов.
    let entity_types_info = chunkwake_data::world::load_entity_types(data_dir).map_err(s)?;
    chunkwake_net::mobs::install_species_data(&entity_types_info);
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: типы сущностей");
    // Жители и торговля уже загружены; достижения читаются лениво при первом обращении.
    let advancements = chunkwake_net::play::Advancements::new(data_dir);
    advancements.warm();
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: достижения");
    let registry_keys =
        chunkwake_data::registries::all_keys(data_dir, builtin, registries).map_err(s)?;
    let mut registry_tags = registries.tags.clone();
    if let Some(keys) = registry_keys.get("worldgen/structure") {
        registry_tags.push(chunkwake_data::registries::structure_tags(data_dir, keys).map_err(s)?);
    }
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: registry_keys");
    let item_tags = chunkwake_net::play::load_registry_tags(data_dir, "item");
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: теги предметов");
    let recipe_book_categories =
        chunkwake_data::registries::builtin_entries_of(builtin, "recipe_book_category")
            .map_err(s)?;
    let trim_patterns: HashMap<String, i32> = registries
        .synchronized
        .iter()
        .find(|r| r.name == "trim_pattern")
        .map(|r| {
            r.entries
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), i as i32))
                .collect()
        })
        .unwrap_or_default();
    let data_components =
        chunkwake_data::registries::builtin_entries_of(builtin, "data_component_type")
            .map_err(s)?;
    chunkwake_protocol::components::install_component_types(&data_components);
    chunkwake_net::component_wire::install_registries(
        chunkwake_net::component_wire::REGISTRY_NAMES
            .iter()
            .map(|&name| {
                let synchronized = registries.synchronized.iter().find(|r| r.name == name);
                let ids = match synchronized {
                    Some(r) => r.entries.iter().cloned().zip(0..).collect(),
                    None => builtin.get(name).cloned().unwrap_or_default(),
                };
                (name.to_owned(), ids)
            })
            .collect(),
    );
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: достижения, теги, сущности");
    let block_tags = chunkwake_net::play::load_registry_tags(data_dir, "block");
    let recipe_book = chunkwake_net::play::load_recipe_book(
        data_dir,
        items,
        &item_tags,
        &recipe_book_categories,
        &trim_patterns,
        &data_components,
    );
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: книга рецептов");
    let mut dispense = chunkwake_net::dispense::Dispense::load(data_dir);
    let mut survival = SurvivalData {
        enchantments: loaded.enchantment_lines,
        recipes,
        menu_chest: menu("minecraft:generic_9x3")?,
        menu_double_chest: menu("minecraft:generic_9x6")?,
        menu_hopper: menu("minecraft:hopper")?,
        menu_3x3: menu("minecraft:generic_3x3")?,
        menu_crafter: menu("minecraft:crafter_3x3")?,
        menu_merchant: menu("minecraft:merchant")?,
        villager_professions: chunkwake_data::registries::builtin_entries_of(
            builtin,
            "villager_profession",
        )
        .map_err(s)?,
        villager_types: chunkwake_data::registries::builtin_entries_of(builtin, "villager_type")
            .map_err(s)?,
        stat_types: chunkwake_data::registries::builtin_entries_of(builtin, "stat_type")
            .map_err(s)?,
        custom_stats: chunkwake_data::registries::builtin_entries_of(builtin, "custom_stat")
            .map_err(s)?,
        advancements,
        recipe_book_categories,
        recipe_book,
        plugin_recipes: Default::default(),
        menu_rows: [
            menu("minecraft:generic_9x1")?,
            menu("minecraft:generic_9x2")?,
            menu("minecraft:generic_9x3")?,
            menu("minecraft:generic_9x4")?,
            menu("minecraft:generic_9x5")?,
            menu("minecraft:generic_9x6")?,
        ],
        chests: chests.clone(),
        chest_states: chests.iter().map(|(&id, &c)| (c, id)).collect(),
        menu_crafting: menu("minecraft:crafting")?,
        menu_enchantment: menu("minecraft:enchantment")?,
        menu_grindstone: menu("minecraft:grindstone")?,
        menu_anvil: menu("minecraft:anvil")?,
        menu_smithing: menu("minecraft:smithing")?,
        menu_stonecutter: menu("minecraft:stonecutter")?,
        menu_loom: menu("minecraft:loom")?,
        menu_cartography: menu("minecraft:cartography_table")?,
        menu_lectern: menu("minecraft:lectern")?,
        menu_jukebox: menu("minecraft:jukebox")?,
        menu_brewing: menu("minecraft:brewing_stand")?,
        menu_beacon: menu("minecraft:beacon")?,
        loom_basic,
        loom_special,
        banner_patterns,
        trades: {
            let v = chunkwake_data::trades::load(data_dir).map_err(s)?;
            #[cfg(feature = "alloc-count")]
            chunkwake_server::alloc_count::log_phase("survival_data: trades");
            v
        },
        map_decorations: chunkwake_data::registries::builtin_ids_of(builtin, "map_decoration_type")
            .map_err(s)?,
        anvil_repair: chunkwake_data::enchanting::repair_materials(data_dir, items),
        smithing: {
            let v =
                chunkwake_data::recipes::load_smithing(data_dir, items, registries).map_err(s)?;
            #[cfg(feature = "alloc-count")]
            chunkwake_server::alloc_count::log_phase("survival_data: smithing");
            v
        },
        brewing: {
            let v = chunkwake_data::recipes::load_brewing(
                data_dir,
                items,
                &chunkwake_data::registries::builtin_entries_of(builtin, "potion").map_err(s)?,
            )
            .map_err(s)?;
            #[cfg(feature = "alloc-count")]
            chunkwake_server::alloc_count::log_phase("survival_data: brewing");
            v
        },
        enchanting: Arc::new(loaded.enchanting),
        menu_furnace: [
            menu("minecraft:furnace")?,
            menu("minecraft:blast_furnace")?,
            menu("minecraft:smoker")?,
        ],
        furnace_lit,
        registry_tags,
        registry_keys,
        effects: chunkwake_data::registries::builtin_entries_of(builtin, "mob_effect")
            .map_err(s)?,
        attributes: chunkwake_data::registries::builtin_entries_of(builtin, "attribute")
            .map_err(s)?,
        sounds: chunkwake_data::registries::builtin_entries_of(builtin, "sound_event")
            .map_err(s)?,
        game_rules: {
            let ids =
                chunkwake_data::registries::builtin_entries_of(builtin, "game_rule").map_err(s)?;
            let mut rules: Vec<_> = ids.into_iter().collect();
            rules.sort_unstable_by_key(|(_, id)| *id);
            rules.into_iter().map(|(name, _)| name).collect()
        },
        attribute_speed: chunkwake_data::registries::builtin_id_of(
            builtin,
            "attribute",
            "minecraft:movement_speed",
        )
        .map_err(s)?,
        attribute_jump: chunkwake_data::registries::builtin_id_of(
            builtin,
            "attribute",
            "minecraft:jump_strength",
        )
        .map_err(s)?,
        placement: chunkwake_net::placement::Placement::with_states(
            blocks.states(),
            loaded.sturdy,
            chunkwake_data::world::read_json(
                &data_dir.join("data/minecraft/tags/block/walls.json"),
            )
            .ok()
            .and_then(|j| j["values"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        )
        .with_defaults(blocks.defaults()),
        hardness: loaded.hardness,
        requires_tool: loaded.requires_tool,
        tools: loaded.tools,
        instruments: chunkwake_data::world::load_instruments(data_dir).map_err(s)?,
        jukebox_songs: chunkwake_data::world::load_jukebox_songs(data_dir, items, registries)
            .map_err(s)?,
        map_colors: std::sync::Arc::new(
            chunkwake_data::world::load_map_colors(data_dir, blocks).map_err(s)?,
        ),
        block_names: block_names.clone(),
        block_types: {
            let ids = chunkwake_data::registries::builtin_ids_of(builtin, "block").map_err(s)?;
            chunkwake_protocol::components::set_block_protocol_ids(ids.clone());
            ids
        },
        block_defaults: blocks.defaults(),
        loot,
        items: loaded.item_info,
        damage_fall: registries
            .network_id("damage_type", "minecraft:fall")
            .map_err(s)?,
        damage_void: registries
            .network_id("damage_type", "minecraft:out_of_world")
            .map_err(s)?,
        damage_starve: registries
            .network_id("damage_type", "minecraft:starve")
            .map_err(s)?,
        damage_magic: registries
            .network_id("damage_type", "minecraft:magic")
            .map_err(s)?,
        damage_sonic_boom: registries
            .network_id("damage_type", "minecraft:sonic_boom")
            .map_err(s)?,
        damage_arrow: registries
            .network_id("damage_type", "minecraft:arrow")
            .map_err(s)?,
        damage_player_attack: registries
            .network_id("damage_type", "minecraft:player_attack")
            .map_err(s)?,
        damage_explosion: registries
            .network_id("damage_type", "minecraft:explosion")
            .map_err(s)?,
        damage_bad_respawn: registries
            .network_id("damage_type", "minecraft:bad_respawn_point")
            .map_err(s)?,
        damage_fire: registries
            .network_id("damage_type", "minecraft:on_fire")
            .map_err(s)?,
        damage_lava: registries
            .network_id("damage_type", "minecraft:lava")
            .map_err(s)?,
        damage_drown: registries
            .network_id("damage_type", "minecraft:drown")
            .map_err(s)?,
        damage_ids: registries
            .synchronized
            .iter()
            .find(|r| r.name == "damage_type")
            .map(|r| (0..).zip(&r.entries).map(|(i, n)| (n.clone(), i)).collect())
            .unwrap_or_default(),
        damage_cactus: registries
            .network_id("damage_type", "minecraft:cactus")
            .map_err(s)?,
        damage_berry: registries
            .network_id("damage_type", "minecraft:sweet_berry_bush")
            .map_err(s)?,
        damage_freeze: registries
            .network_id("damage_type", "minecraft:freeze")
            .map_err(s)?,
        damage_magma: registries
            .network_id("damage_type", "minecraft:hot_floor")
            .map_err(s)?,
        damage_campfire: registries
            .network_id("damage_type", "minecraft:campfire")
            .map_err(s)?,
        damage_mob: registries
            .network_id("damage_type", "minecraft:mob_attack")
            .map_err(s)?,
        snowball_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:snowball",
        )
        .map_err(s)?,
        egg_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:egg",
        )
        .map_err(s)?,
        pearl_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:ender_pearl",
        )
        .map_err(s)?,
        eye_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:eye_of_ender",
        )
        .map_err(s)?,
        potion_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            // В ванили отдельного `minecraft:potion` нет: брошенное зелье —
            // это `minecraft:splash_potion` (устойчивое — `lingering_potion`).
            "minecraft:splash_potion",
        )
        .map_err(s)?,
        lingering_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:lingering_potion",
        )
        .map_err(s)?,
        area_cloud_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:area_effect_cloud",
        )
        .map_err(s)?,
        lightning_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:lightning_bolt",
        )
        .map_err(s)?,
        arrow_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:arrow",
        )
        .map_err(s)?,
        tnt_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:tnt",
        )
        .map_err(s)?,
        firework_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:firework_rocket",
        )
        .map_err(s)?,
        damage_wither: registries
            .network_id("damage_type", "minecraft:wither")
            .map_err(s)?,
        difficulty: std::sync::atomic::AtomicU8::new(difficulty.id()),
        difficulty_locked: std::sync::atomic::AtomicBool::new(false),
        item_ids: items.clone(),
        potions: {
            let map =
                chunkwake_data::registries::builtin_entries_of(builtin, "potion").map_err(s)?;
            let len = map
                .values()
                .copied()
                .max()
                .map_or(0, |id| (id.max(0) as usize) + 1);
            let mut names = vec![String::new(); len];
            for (name, id) in map {
                if let Some(slot) = names.get_mut(id as usize) {
                    *slot = name;
                }
            }
            chunkwake_protocol::components::set_potions(names.clone());
            // `mob_effect` — встроенный реестр, не синхронизируемый: id — protocol_id.
            let effects =
                chunkwake_data::registries::builtin_entries_of(builtin, "mob_effect").map_err(s)?;
            let effect_len = effects
                .values()
                .copied()
                .max()
                .map_or(0, |id| (id.max(0) as usize) + 1);
            let mut effect_names = vec![String::new(); effect_len];
            for (name, id) in effects {
                if let Some(slot) = effect_names.get_mut(id as usize) {
                    *slot = name;
                }
            }
            chunkwake_protocol::components::set_effects(effect_names);
            let sounds = chunkwake_data::registries::builtin_entries_of(builtin, "sound_event")
                .map_err(s)?;
            let sound_len = sounds
                .values()
                .copied()
                .max()
                .map_or(0, |id| (id.max(0) as usize) + 1);
            let mut sound_names = vec![String::new(); sound_len];
            for (name, id) in sounds {
                if let Some(slot) = sound_names.get_mut(id as usize) {
                    *slot = name;
                }
            }
            chunkwake_protocol::components::set_sounds(sound_names);
            if let Some(reg) = registries
                .synchronized
                .iter()
                .find(|r| r.name == "instrument")
            {
                chunkwake_protocol::components::set_instruments(reg.entries.clone());
            }
            names
        },
        potion_component: chunkwake_data::registries::builtin_id_of(
            builtin,
            "data_component_type",
            "minecraft:potion_contents",
        )
        .map_err(s)?,
        item_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:item",
        )
        .map_err(s)?,
        orb_entity_type: chunkwake_data::registries::builtin_id_of(
            builtin,
            "entity_type",
            "minecraft:experience_orb",
        )
        .map_err(s)?,
        entity_types: chunkwake_data::registries::builtin_ids_of(builtin, "entity_type")
            .map_err(s)?,
        tracking_ranges: {
            let ids =
                chunkwake_data::registries::builtin_ids_of(builtin, "entity_type").map_err(s)?;
            entity_types_info
                .iter()
                .filter_map(|t| Some((*ids.get(&t.name)?, t.tracking_range * 16)))
                .collect()
        },
        mob_entity_types: chunkwake_net::mobs::Species::ALL
            .iter()
            .map(|sp| {
                chunkwake_data::registries::builtin_id_of(builtin, "entity_type", sp.name())
                    .map_err(s)
            })
            .collect::<Result<_, _>>()?,
        creature_spawns: biome_spawns(data_dir, registries, "creature"),
        monster_spawns: biome_spawns(data_dir, registries, "monster"),
        ambient_spawns: biome_spawns(data_dir, registries, "ambient"),
        axolotl_spawns: biome_spawns(data_dir, registries, "axolotls"),
        underground_water_spawns: biome_spawns(data_dir, registries, "underground_water_creature"),
        water_creature_spawns: biome_spawns(data_dir, registries, "water_creature"),
        water_ambient_spawns: biome_spawns(data_dir, registries, "water_ambient"),
        structure_spawns: structure_spawns(data_dir),
        physics: {
            let v = chunkwake_data::world::load_physics(data_dir)
                .ok()
                .map(std::sync::Arc::new);
            #[cfg(feature = "alloc-count")]
            chunkwake_server::alloc_count::log_phase("survival_data: physics");
            v
        },
        path_cells: None,
        item_tags,
        effect_tags: chunkwake_net::play::load_registry_tags(data_dir, "mob_effect"),
        block_tags: block_tags.clone(),
        damage_tags: chunkwake_net::play::load_registry_tags(data_dir, "damage_type"),
        entity_type_tags: chunkwake_net::play::load_registry_tags(data_dir, "entity_type"),
        biome_names: registries
            .synchronized
            .iter()
            .find(|r| r.name == "worldgen/biome")
            .map(|r| r.entries.clone())
            .unwrap_or_default(),
        weather_biomes: chunkwake_net::weather::load_biomes(
            data_dir,
            &registries
                .synchronized
                .iter()
                .find(|r| r.name == "worldgen/biome")
                .map(|r| r.entries.clone())
                .unwrap_or_default(),
        ),
        biome_tags: chunkwake_net::play::load_registry_tags(data_dir, "worldgen/biome"),
        data_dir: data_dir.to_owned(),
        block_states: blocks.states(),
        transforms: {
            let v = chunkwake_net::transform::load(
                data_dir,
                &block_tags,
                &blocks.defaults(),
                &mut |item, text| dispense.learn(item, text),
            )?;
            #[cfg(feature = "alloc-count")]
            chunkwake_server::alloc_count::log_phase("survival_data: transforms");
            v
        },
        dispense,
    };
    // Правила опор читают теги и формы, поэтому собираются последними.
    survival.placement.support = chunkwake_net::support::Support::build(
        &survival.placement,
        &survival.block_tags,
        survival.physics.as_deref(),
    );
    // Клетки поиска пути: теги, которых нет в выгрузке, — по состояниям мира.
    survival.path_cells =
        chunkwake_net::mobs::path::load_cells(data_dir, &survival.placement, &survival.block_tags)
            .map(std::sync::Arc::new);
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase("survival_data: конец");
    Ok(survival)
}

/// `spawn_costs` из `minecraft:gameplay/natural_mob_spawns.argument`.
fn biome_spawn_costs(attrs: &serde_json::Value) -> Vec<(String, f64, f64)> {
    attrs["minecraft:gameplay/natural_mob_spawns"]["argument"]["spawn_costs"]
        .as_object()
        .map(|costs| {
            costs
                .iter()
                .filter_map(|(name, cost)| {
                    Some((
                        name.clone(),
                        cost["energy_budget"].as_f64()?,
                        cost["charge"].as_f64()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Мобы биомов категории `category` (`creature`, `monster`): заселение новых
/// чанков и естественный спавн по тику.
fn biome_spawns(
    data_dir: &Path,
    registries: &RegistryData,
    category: &str,
) -> Vec<chunkwake_net::play::CreatureSpawns> {
    let names = registries
        .synchronized
        .iter()
        .find(|r| r.name == "worldgen/biome")
        .map(|r| r.entries.clone())
        .unwrap_or_default();
    names
        .iter()
        .map(|name| {
            let (ns, path) = name.split_once(':').unwrap_or(("minecraft", name));
            let file = data_dir.join("data").join(ns).join("worldgen/biome").join(format!("{path}.json"));
            let Some(v) = std::fs::read(&file)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            else {
                return Default::default();
            };
            let attrs = &v["attributes"];
            let chance = attrs["minecraft:gameplay/creature_world_gen_spawn_probability"]
                .as_f64()
                .unwrap_or(0.1) as f32;
            let list = &attrs["minecraft:gameplay/natural_mob_spawns"]["argument"]["spawns_by_category"][category];
            let entries = list
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    let kind = e["type"].as_str()?.to_string();
                    let weight = e["weight"].as_u64()? as u32;
                    let c = &e["count"];
                    let (lo, hi) = match c.as_u64() {
                        Some(n) => (n as u32, n as u32),
                        None => (c["min_inclusive"].as_u64()? as u32, c["max_inclusive"].as_u64()? as u32),
                    };
                    Some((kind, weight, lo, hi))
                })
                .collect();
            let costs = biome_spawn_costs(attrs);
            chunkwake_net::play::CreatureSpawns {
                chance,
                entries,
                costs,
            }
        })
        .collect()
}

/// `Structure.spawnOverrides` из `data/<ns>/worldgen/structure/*.json`:
/// структура -> категория -> список мобов и тип рамки (`piece`/`full`).
fn structure_spawns(
    data_dir: &Path,
) -> HashMap<String, HashMap<String, chunkwake_net::mobs::StructureSpawn>> {
    let mut out = HashMap::new();
    let root = data_dir.join("data");
    let Ok(namespaces) = std::fs::read_dir(&root) else {
        return out;
    };
    for ns in namespaces.flatten() {
        if !ns.path().is_dir() {
            continue;
        }
        let namespace = ns.file_name().to_string_lossy().into_owned();
        let dir = ns.path().join("worldgen/structure");
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                continue;
            };
            let overrides = parse_structure_spawns(&value);
            if !overrides.is_empty() {
                out.insert(format!("{namespace}:{stem}"), overrides);
            }
        }
    }
    out
}

fn parse_structure_spawns(
    value: &serde_json::Value,
) -> HashMap<String, chunkwake_net::mobs::StructureSpawn> {
    let mut out = HashMap::new();
    let Some(overrides) = value.get("spawn_overrides").and_then(|v| v.as_object()) else {
        return out;
    };
    for (category, override_value) in overrides {
        let full_box = override_value
            .get("bounding_box")
            .and_then(|v| v.as_str())
            .is_some_and(|b| b == "full");
        let entries = override_value
            .get("spawns")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let kind = e.get("type").and_then(|v| v.as_str())?;
                let weight = e.get("weight").and_then(|v| v.as_u64())? as u32;
                let count = &e["count"];
                let (lo, hi) = match count.as_u64() {
                    Some(n) => (n as u32, n as u32),
                    None => (
                        count.get("min_inclusive").and_then(|v| v.as_u64())? as u32,
                        count.get("max_inclusive").and_then(|v| v.as_u64())? as u32,
                    ),
                };
                Some(chunkwake_net::mobs::SpawnEntry {
                    species: chunkwake_net::mobs::Species::from_name(kind),
                    weight,
                    min: lo,
                    max: hi,
                })
            })
            .collect();
        out.insert(
            category.clone(),
            chunkwake_net::mobs::StructureSpawn { full_box, entries },
        );
    }
    out
}

/// Предмет, который ставит блок с другим именем (`ItemNameBlockItem`).
fn block_name_for_item(item: &str) -> &str {
    match item {
        "minecraft:redstone" => "minecraft:redstone_wire",
        "minecraft:string" => "minecraft:tripwire",
        "minecraft:wheat_seeds" => "minecraft:wheat",
        "minecraft:carrot" => "minecraft:carrots",
        "minecraft:potato" => "minecraft:potatoes",
        "minecraft:beetroot_seeds" => "minecraft:beetroots",
        "minecraft:melon_seeds" => "minecraft:melon_stem",
        "minecraft:pumpkin_seeds" => "minecraft:pumpkin_stem",
        "minecraft:torchflower_seeds" => "minecraft:torchflower_crop",
        "minecraft:pitcher_pod" => "minecraft:pitcher_crop",
        "minecraft:cocoa_beans" => "minecraft:cocoa",
        "minecraft:sweet_berries" => "minecraft:sweet_berry_bush",
        "minecraft:glow_berries" => "minecraft:cave_vines",
        "minecraft:powder_snow_bucket" => "minecraft:powder_snow",
        other => other,
    }
}

/// Биты карт высот: 1 поверхность, 2 движение, 4 движение без листвы,
/// 8 океанское дно (без воды и листвы — нужно только в файле, не клиенту).
/// Листва не поднимает карты движения — иначе миникарта считает игрока в пещере.
fn height_classes(
    data_dir: &Path,
    states: &[Option<chunkwake_data::world::BlockState>],
) -> Result<Vec<u8>, String> {
    let motion = block_tag(data_dir, "#minecraft:blocks_motion_in_heightmap")?;
    let bare = block_tag(data_dir, "#minecraft:blocks_motion_in_heightmap_no_leaves")?;
    let leaves = block_tag(data_dir, "#minecraft:leaves")?;
    const ALWAYS: &[&str] = &[
        "minecraft:water",
        "minecraft:lava",
        "minecraft:bubble_column",
        "minecraft:kelp",
        "minecraft:kelp_plant",
        "minecraft:seagrass",
        "minecraft:tall_seagrass",
    ];
    Ok(states
        .iter()
        .map(|s| {
            let Some((name, props)) = s else {
                return 0;
            };
            let fluid = ALWAYS.contains(name)
                || props
                    .iter()
                    .any(|&(k, v)| k == "waterlogged" && v == "true");
            let mut bits = 0u8;
            let air = matches!(
                *name,
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
            );
            if !air {
                bits |= 1;
            }
            if motion.contains(*name) || fluid {
                bits |= 2;
            }
            if bare.contains(*name) || fluid {
                bits |= 4;
            }
            // `OCEAN_FLOOR`: всё, что не вода и не листва. Листва берётся из
            // тега `#minecraft:leaves`, потому что таблицу классов собирают
            // здесь же, а `props` про листву ничего не знает.
            if !air && !fluid && !leaves.contains(*name) {
                bits |= chunkwake_world::OCEAN_FLOOR;
            }
            bits
        })
        .collect())
}

/// Тег блоков `data/<ns>/tags/block`, вместе с вложенными `#тегами`.
fn block_tag(root: &Path, spec: &str) -> Result<HashSet<String>, String> {
    fn resolve(
        root: &Path,
        spec: &str,
        memo: &mut HashMap<String, HashSet<String>>,
        visiting: &mut HashSet<String>,
    ) -> Result<HashSet<String>, String> {
        if let Some(hit) = memo.get(spec) {
            return Ok(hit.clone());
        }
        if !visiting.insert(spec.to_owned()) {
            return Ok(HashSet::new());
        }
        let mut out = HashSet::new();
        if let Some(tag) = spec.strip_prefix('#') {
            let tag = ns(tag);
            let (namespace, path) = tag.split_once(':').unwrap_or(("minecraft", tag.as_str()));
            let file = root.join(format!("data/{namespace}/tags/block/{path}.json"));
            let text = std::fs::read_to_string(&file).map_err(|e| format!("{file:?}: {e}"))?;
            let json: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("{file:?}: {e}"))?;
            for v in json["values"].as_array().into_iter().flatten() {
                let id = v.as_str().or_else(|| v["id"].as_str()).unwrap_or("");
                if id.is_empty() {
                    continue;
                }
                if id.starts_with('#') {
                    out.extend(resolve(root, id, memo, visiting)?);
                } else {
                    out.insert(ns(id));
                }
            }
        } else {
            out.insert(ns(spec));
        }
        visiting.remove(spec);
        memo.insert(spec.to_owned(), out.clone());
        Ok(out)
    }
    resolve(root, spec, &mut HashMap::new(), &mut HashSet::new())
}

fn ns(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Состояния с жидкостью: вода, лава, пузырьки, водоросли и всё затопленное.
fn fluid_states(states: &[Option<chunkwake_data::world::BlockState>]) -> Vec<bool> {
    const ALWAYS: &[&str] = &[
        "minecraft:water",
        "minecraft:lava",
        "minecraft:bubble_column",
        "minecraft:kelp",
        "minecraft:kelp_plant",
        "minecraft:seagrass",
        "minecraft:tall_seagrass",
    ];
    states
        .iter()
        .map(|s| {
            s.as_ref().is_some_and(|(name, props)| {
                ALWAYS.contains(name)
                    || props
                        .iter()
                        .any(|&(k, v)| k == "waterlogged" && v == "true")
            })
        })
        .collect()
}

/// Второй байт флагов состояния: плиты и воронка.
///
/// Отдельно от [`state_flags`], потому что первый байт читается в коллизиях
/// мобов и свете, и расширять его ради редких проверок не нужно.
fn extra_flags(states: &[Option<chunkwake_data::world::BlockState>]) -> Vec<u8> {
    use chunkwake_world::extra as xf;
    states
        .iter()
        .map(|s| {
            let Some((name, _)) = s else { return 0 };
            let path = name.strip_prefix("minecraft:").unwrap_or(name);
            let mut bits = 0u8;
            if path.ends_with("_pressure_plate") {
                bits |= xf::PLATE;
                if matches!(
                    path,
                    "light_weighted_pressure_plate" | "heavy_weighted_pressure_plate"
                ) {
                    bits |= xf::WEIGHTED_PLATE;
                } else if path.contains("stone") {
                    bits |= xf::LIVING_PLATE;
                }
            }
            if path == "hopper" {
                bits |= xf::HOPPER;
            }
            bits
        })
        .collect()
}

/// Третий байт флагов: то, чего не влезло во второй.
fn rare_flags(states: &[Option<chunkwake_data::world::BlockState>]) -> Vec<u8> {
    use chunkwake_world::rare as rf;
    states
        .iter()
        .map(|s| {
            let Some((name, _)) = s else { return 0 };
            let path = name.strip_prefix("minecraft:").unwrap_or(name);
            let mut bits = 0u8;
            if path == "tripwire" {
                bits |= rf::TRIPWIRE;
            }
            if path == "tripwire_hook" {
                bits |= rf::TRIPWIRE_HOOK;
            }
            if matches!(
                path,
                "sculk_sensor" | "calibrated_sculk_sensor" | "sculk_shrieker"
            ) {
                bits |= rf::SCULK_SENSOR;
            }
            bits
        })
        .collect()
}

/// Биты «состояние — точка интереса» по именам состояний.
///
/// Те же имена, что в `poi::of_block`, но считается один раз за старт:
/// скан нового чанка иначе сравнивал бы строки на каждом из 98 тыс. блоков.
fn poi_bits(states: &[Option<chunkwake_data::world::BlockState>]) -> Vec<u16> {
    use chunkwake_net::play::poi_group;
    states
        .iter()
        .map(|s| {
            s.as_ref().map_or(0, |(name, props)| {
                // `PoiTypes.HOME` — только изголовья.
                if props
                    .iter()
                    .any(|&(key, value)| key == "part" && value == "foot")
                {
                    return 0;
                }
                poi_group(name)
            })
        })
        .collect()
}

/// Флаги состояний для горячих проверок: воздух, твёрдость, наблюдатель,
/// трава, смываемое, пыль, факел, открываемое.
///
/// Считается один раз при сборке мира. Всё это тик спрашивает у блоков
/// миллионы раз за сессию (коллизии мобов, свет, наблюдатели, жидкости), и
/// сравнение имён там стоило дороже самого поиска блока.
fn state_flags(states: &[Option<chunkwake_data::world::BlockState>]) -> Vec<u8> {
    use chunkwake_world::flags as f;
    states
        .iter()
        .map(|s| {
            let Some((name, _props)) = s else { return 0 };
            let path = name.strip_prefix("minecraft:").unwrap_or(name);
            let mut bits = 0u8;
            let air = matches!(path, "air" | "cave_air" | "void_air");
            if air {
                bits |= f::AIR;
            }
            if matches!(
                path,
                "short_grass"
                    | "tall_grass"
                    | "fern"
                    | "large_fern"
                    | "dead_bush"
                    | "redstone_wire"
                    | "torch"
                    | "wall_torch"
                    | "redstone_torch"
                    | "redstone_wall_torch"
                    | "lever"
                    | "rail"
                    | "tripwire"
                    | "fire"
                    | "vine"
                    | "seagrass"
                    | "snow"
                    | "dandelion"
                    | "poppy"
                    | "wheat"
                    | "carrots"
                    | "potatoes"
                    | "beetroots"
            ) || path.ends_with("_sapling")
                || path.ends_with("_tulip")
                || path.ends_with("_button")
            {
                bits |= f::REPLACEABLE;
            }
            // Твёрдое для коллизий: не воздух, не жидкость и не смываемое.
            // Затопленный блок (ступени, забор) по-прежнему твёрдый — так же,
            // как в старой проверке по имени, где `fluid_of(name, None)` у
            // такого блока `None`.
            let fluid = matches!(path, "water" | "lava" | "bubble_column");
            if !air && !fluid && bits & f::REPLACEABLE == 0 {
                bits |= f::SOLID;
            }
            if path == "observer" {
                bits |= f::OBSERVER;
            }
            if path == "grass_block" {
                bits |= f::GRASS;
            }
            if path == "redstone_wire" {
                bits |= f::WIRE;
            }
            if matches!(path, "redstone_torch" | "redstone_wall_torch") {
                bits |= f::TORCH;
            }
            if path.ends_with("_door")
                || path.ends_with("_trapdoor")
                || path.ends_with("_fence_gate")
            {
                bits |= f::OPENABLE;
            }
            bits
        })
        .collect()
}

/// `en_us.json` для сообщений консоли: `assets/minecraft/lang` из каталога
/// данных (он же лежит во встроенном архиве). Нет файла — консоль оставляет
/// ключ, но пишет почему.
fn command_language(data_dir: &Path) -> HashMap<String, String> {
    let file = data_dir.join("assets/minecraft/lang/en_us.json");
    match std::fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(lang) => lang,
            Err(error) => {
                tracing::warn!(
                    "console command errors stay as translation keys: {}: {error}",
                    file.display()
                );
                HashMap::new()
            }
        },
        Err(error) => {
            tracing::warn!(
                "console command errors stay as translation keys: {}: {error}",
                file.display()
            );
            HashMap::new()
        }
    }
}

/// Ад или Край: свой `noise_settings` и свой генератор с фичами и структурами.
///
/// Ключевое отличие от оверворлда — `new_for` со своим `default_block`
/// (`netherrack`, `end_stone`): карверы там не ставят траву с берёзой. Биомы —
/// свой источник измерения, `biomes.csv` оверворлда не используется.
#[allow(clippy::too_many_arguments)]
/// `dimension_type/<имя>.json`: полная высота измерения.
fn dimension_height(data_dir: &Path, key: &str) -> Option<i32> {
    chunkwake_data::world::DimensionType::load(data_dir, key)
        .ok()
        .map(|kind| kind.height)
}

#[allow(clippy::too_many_arguments)]
fn build_dimension(
    data_dir: &Path,
    seed: i64,
    data_version: i32,
    blocks: &Blocks,
    biome_ids: &HashMap<String, u32>,
    dimension_type: i32,
    dimension_key: &str,
    settings: &str,
    default_block: &str,
    default_fluid: &str,
    fallback_biome: &str,
    biome_source: Option<&str>,
    fixed_biome: Option<&str>,
    memory: crate::config::MemoryBudget,
    palette: chunkwake_worldgen::feature::Palette,
) -> Result<Option<chunkwake_net::play::DimSpec>, String> {
    let state = |name: &str| blocks.default_state(name).ok().map(|s| s as u32);
    build_dimension_with_state(
        data_dir,
        seed,
        data_version,
        &state,
        bits_for(blocks.state_count()),
        biome_ids,
        dimension_type,
        dimension_key,
        settings,
        default_block,
        default_fluid,
        fallback_biome,
        biome_source,
        fixed_biome,
        memory,
        palette,
    )
    .map(|built| built.map(|(spec, _)| spec))
}

/// [`build_dimension`] без `Blocks`: фабрике динамических миров нужна только
/// таблица состояний по умолчанию, а `Blocks` живёт в сборке сервера.
#[allow(clippy::too_many_arguments)]
fn build_dimension_with_state(
    data_dir: &Path,
    seed: i64,
    data_version: i32,
    state: &dyn Fn(&str) -> Option<u32>,
    block_bits: u32,
    biome_ids: &HashMap<String, u32>,
    dimension_type: i32,
    dimension_key: &str,
    settings: &str,
    default_block: &str,
    default_fluid: &str,
    fallback_biome: &str,
    biome_source: Option<&str>,
    fixed_biome: Option<&str>,
    memory: crate::config::MemoryBudget,
    palette: chunkwake_worldgen::feature::Palette,
) -> Result<
    Option<(
        chunkwake_net::play::DimSpec,
        Arc<chunkwake_worldgen::pipeline::Overworld>,
    )>,
    String,
> {
    let mut noise = match chunkwake_worldgen::Generator::load_settings(
        data_dir,
        seed,
        Some(data_version),
        settings,
    ) {
        Ok(noise) => noise,
        Err(e) => {
            tracing::warn!("{settings}: noise settings не собрались ({e}); измерение выключено");
            return Ok(None);
        }
    };
    if let Some(text) = biome_source {
        noise.set_biome_text(text)?;
    }
    noise.bind_biomes(biome_ids.clone());
    if let Some(name) = fixed_biome {
        noise.set_fixed_biome(name, biome_ids)?;
    }
    let sea_level = noise.sea_level;
    let min_y = noise.min_y;
    let height = noise.height;
    // Клиент ждёт секции на всю высоту `dimension_type` (у Ада и Края 256),
    // а шум заполняет только свои 128: выше — воздух, как у `ProtoChunk`.
    let dim_height = dimension_height(data_dir, dimension_key)
        .unwrap_or(height)
        .max(height);
    let air = state("minecraft:air").unwrap_or(0);
    let built = chunkwake_worldgen::pipeline::Overworld::new_for(
        std::sync::Arc::new(noise),
        &state,
        biome_ids,
        default_block,
        default_fluid,
    )
    .and_then(|w| {
        w.with_memory_limits(memory.proto_limit, memory.base_column_limit)
            .with_features_palette(data_dir, palette, biome_ids)
    })
    .map_err(|e| format!("{settings} generator: {e}"))?;
    if let Some((done, all)) = built.feature_coverage() {
        tracing::info!("{settings}: фичи {done} из {all}");
        for (name, why) in built.feature_failures().iter().take(5) {
            tracing::warn!("{settings}: {name}: {why}");
        }
    }
    let built = std::sync::Arc::new(built);
    let biome_bits = bits_for(biome_ids.len());
    let fallback = *biome_ids.get(fallback_biome).unwrap_or(&0);
    // Шаблон: основной блок измерения, без неба.
    let template = ChunkColumn::flat(
        &[(state(default_block).unwrap_or(0), height as usize)],
        (dim_height / 16) as usize,
        fallback,
        block_bits,
        biome_bits,
        false,
    );
    let world = built.clone();
    let trim_world = built.clone();
    let trim_idle: chunkwake_net::play::TerrainTrimFn =
        std::sync::Arc::new(move || trim_world.trim_idle());
    let terrain: chunkwake_net::play::TerrainFn = std::sync::Arc::new(move |cx, cz| {
        let mut chunk = world.chunk(cx, cz)?;
        if dim_height > height {
            chunk.states.resize(dim_height as usize * 256, air);
            if let Some(biomes) = &mut chunk.biomes {
                // Биомы над шумом берутся у того же источника.
                let generator = world.generator();
                for qy in height / 4..dim_height / 4 {
                    for qz in 0..4 {
                        for qx in 0..4 {
                            let id = generator
                                .biome_at(cx * 4 + qx, min_y / 4 + qy, cz * 4 + qz)
                                .unwrap_or(fallback);
                            biomes.push(id);
                        }
                    }
                }
            }
        }
        let mut column = match chunk.biomes {
            Some(biomes) => ChunkColumn::from_blocks_with_biomes(
                &chunk.states,
                world.generator().block_biomes(cx, cz, &biomes),
                block_bits,
                biome_bits,
                false,
            ),
            None => {
                ChunkColumn::from_blocks(&chunk.states, fallback, block_bits, biome_bits, false)
            }
        };
        column.fluid_posts = chunk.fluid_posts.clone();
        column.block_ticks = chunk.block_ticks.clone();
        for ([x, y, z], id, nbt) in &chunk.block_entities {
            column.block_entities.insert(
                [*x, *y, *z],
                chunkwake_world::BlockEntity {
                    id: id.clone(),
                    nbt: nbt.clone(),
                },
            );
        }
        column.entities = chunk.entities;
        Some(column)
    });
    let locate_world = built.clone();
    let locate_biome: Locate =
        std::sync::Arc::new(move |name, origin, _excluded| locate_world.locate_biome(name, origin));
    let structures_full_world = built.clone();
    let structures_world = built.clone();
    let structures_at: StructuresAtFn =
        std::sync::Arc::new(move |pos| structures_world.structures_at(pos));
    let structures_full_at: StructuresAtFn =
        std::sync::Arc::new(move |pos| structures_full_world.structures_full_at(pos));
    let list_world = built.clone();
    let structure_list: chunkwake_net::play::StructureListFn =
        std::sync::Arc::new(move |x, z| list_world.structures_referenced(x, z));
    let structure_start_world = built.clone();
    let structure_start_at: chunkwake_net::play::StructureStartAtFn =
        std::sync::Arc::new(move |name, pos| structure_start_world.structure_start_at(name, pos));
    let overlay_world = built.clone();
    let locate_struct_world = built;
    let locate_structure: Locate = std::sync::Arc::new(move |name, origin, excluded| {
        locate_struct_world.locate_structure(name, origin, excluded)
    });
    #[cfg(feature = "alloc-count")]
    chunkwake_server::alloc_count::log_phase(&format!("генератор {settings} готов"));
    tracing::info!(
        "{settings}: генератор готов (min_y {min_y}, высота {height}, море {sea_level})"
    );
    Ok(Some((
        chunkwake_net::play::DimSpec {
            dimension_type,
            template,
            terrain: Some(terrain),
            trim_idle: Some(trim_idle),
            locate_biome: Some(locate_biome),
            locate_structure: Some(locate_structure),
            structures_at: Some(structures_at),
            structures_full_at: Some(structures_full_at),
            structure_start_at: Some(structure_start_at),
            structure_list: Some(structure_list),
            void_platform: None,
            min_y,
            seed,
        },
        overlay_world,
    )))
}

#[cfg(test)]
mod tests {
    use super::{block_name_for_item, chest_states};
    use chunkwake_world::nbt::Tag;
    use std::sync::Arc;

    #[test]
    fn all_copper_chest_variants_have_container_states() {
        let names = [
            "copper_chest",
            "exposed_copper_chest",
            "weathered_copper_chest",
            "oxidized_copper_chest",
            "waxed_copper_chest",
            "waxed_exposed_copper_chest",
            "waxed_weathered_copper_chest",
            "waxed_oxidized_copper_chest",
        ];
        let mut json = serde_json::Map::new();
        for (index, name) in names.iter().enumerate() {
            json.insert(
                format!("minecraft:{name}"),
                serde_json::json!({
                    "states": [{"id": index, "default": true, "properties": {
                        "facing": "north", "type": "single", "waterlogged": "false"
                    }}]
                }),
            );
        }
        let blocks =
            chunkwake_data::world::Blocks::parse(&serde_json::Value::Object(json)).unwrap();
        let states = chest_states(&blocks);
        for index in 0..8 {
            assert_eq!(states.get(&(index as u32)).unwrap().copper, index as u8 + 1);
        }
    }

    #[test]
    fn biome_spawn_costs_are_read_from_natural_mob_spawns() {
        let attrs = serde_json::json!({
            "minecraft:gameplay/natural_mob_spawns": {
                "argument": {
                    "spawn_costs": {
                        "minecraft:ghast": {"charge": 0.7, "energy_budget": 0.15}
                    }
                }
            }
        });
        assert_eq!(
            super::biome_spawn_costs(&attrs),
            vec![("minecraft:ghast".to_owned(), 0.15, 0.7)]
        );
        assert!(super::biome_spawn_costs(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn plugin_chunk_bytes_decode_states_and_biomes() {
        let height = 16;
        let states = height * 256;
        let biomes = (height / 16) * 64;
        let mut raw = vec![0u8; 1 + states * 2 + biomes * 2];
        raw[0] = 1;
        // Состояние 42 в (x=2, y=5, z=3): индекс `((y*16+z)*16+x)`.
        let at = 1 + ((5 * 16 + 3) * 16 + 2) * 2;
        raw[at..at + 2].copy_from_slice(&42u16.to_be_bytes());
        for i in 0..biomes {
            let o = 1 + states * 2 + i * 2;
            raw[o..o + 2].copy_from_slice(&9u16.to_be_bytes());
        }
        let column = super::decode_plugin_chunk(&raw, 16, 8, 7, height, true).unwrap();
        assert_eq!(column.block(2, 5, 3), 42);
        assert_eq!(column.block(0, 0, 0), 0);
        raw[0] = chunkwake_bridge::CHUNK_FLAG_BIOMES
            | chunkwake_bridge::CHUNK_FLAG_DECORATIONS
            | chunkwake_bridge::CHUNK_FLAG_MOBS
            | chunkwake_bridge::CHUNK_FLAG_STRUCTURES;
        let decoded = super::decode_plugin_chunk_parts(&raw, height).unwrap();
        assert_eq!(
            decoded.flags,
            super::PluginChunkFlags {
                decorations: true,
                mobs: true,
                structures: true,
            }
        );
        // Битый размер и неизвестные флаги отбрасываются.
        assert!(
            super::decode_plugin_chunk(&raw[..raw.len() - 1], 16, 8, 7, height, true).is_none()
        );
        raw[0] = 0x80;
        assert!(super::decode_plugin_chunk(&raw, 16, 8, 7, height, true).is_none());
    }

    #[test]
    fn plugin_generator_creates_default_block_entities() {
        let height = 16;
        let states = height * 256;
        let mut raw = vec![0u8; 1 + states * 2];
        let mut put = |x: usize, y: usize, z: usize, state: u16| {
            let at = 1 + ((y * 16 + z) * 16 + x) * 2;
            raw[at..at + 2].copy_from_slice(&state.to_be_bytes());
        };
        put(2, 5, 3, 42); // сундук
        put(1, 4, 2, 43); // табличка
        put(4, 6, 5, 45); // костёр
        put(7, 1, 15, 46); // висячая табличка
        put(0, 0, 0, 44); // камень — без сущности
        put(6, 2, 4, 47); // спавнер

        let mut names: Vec<Arc<str>> = vec![Arc::from(""); 48];
        names[0] = Arc::from("minecraft:air");
        names[42] = Arc::from("minecraft:chest");
        names[43] = Arc::from("minecraft:oak_wall_sign");
        names[44] = Arc::from("minecraft:stone");
        names[45] = Arc::from("minecraft:campfire");
        names[46] = Arc::from("minecraft:oak_hanging_sign");
        names[47] = Arc::from("minecraft:spawner");

        let mut column = super::decode_plugin_chunk(&raw, 16, 8, 7, height, true).unwrap();
        let added = super::attach_plugin_block_entities(&mut column, -2, 3, -64, &names);
        assert_eq!(added, 5);
        assert_eq!(column.block_entities.len(), 5);
        assert!(!column.block_entities.contains_key(&[-32, -64, 48]));

        let chest = column
            .block_entities
            .get(&[-32 + 2, -64 + 5, 48 + 3])
            .expect("сундук");
        assert_eq!(chest.id, "minecraft:chest");
        assert_eq!(chest.nbt.get("Items"), Some(&Tag::List(Vec::new())));

        let spawner = column
            .block_entities
            .get(&[-32 + 6, -64 + 2, 48 + 4])
            .expect("спавнер");
        assert_eq!(spawner.id, "minecraft:mob_spawner");
        assert_eq!(spawner.nbt.get("Delay"), Some(&Tag::Short(20)));
        assert_eq!(
            spawner.nbt.get("SpawnPotentials"),
            Some(&Tag::List(Vec::new()))
        );
        assert!(!spawner.nbt.contains_key("SpawnData"));

        let sign = column
            .block_entities
            .get(&[-32 + 1, -64 + 4, 48 + 2])
            .expect("табличка");
        assert_eq!(sign.id, "minecraft:sign");
        assert!(sign.nbt.contains_key("front_text"));
        assert!(sign.nbt.contains_key("back_text"));
        assert_eq!(sign.nbt.get("is_waxed").and_then(Tag::as_i64), Some(0));

        let campfire = column
            .block_entities
            .get(&[-32 + 4, -64 + 6, 48 + 5])
            .expect("костёр");
        assert_eq!(campfire.id, "minecraft:campfire");
        assert_eq!(campfire.nbt.get("Items"), Some(&Tag::List(Vec::new())));

        let hanging = column
            .block_entities
            .get(&[-32 + 7, -64 + 1, 48 + 15])
            .expect("висячая табличка");
        assert_eq!(hanging.id, "minecraft:hanging_sign");
    }

    /// Популятор плагина записал сундуку таблицу добычи: она ложится на
    /// блок-сущность по умолчанию.
    #[test]
    fn plugin_tiles_reach_the_block_entity() {
        let height = 16;
        let index = (5 * 16 + 3) * 16 + 2;
        let mut raw = vec![0u8; 1 + height * 256 * 2];
        raw[0] = chunkwake_bridge::CHUNK_FLAG_TILES;
        raw[1 + index * 2 + 1] = 1;
        raw.extend(
            format!("{index} {{\"LootTable\":{{\"str\":\"minecraft:chests/igloo_chest\"}}}}\n")
                .bytes(),
        );
        let decoded = super::decode_plugin_chunk_parts(&raw, height).unwrap();
        assert_eq!(decoded.tiles.len(), 1);
        let names: Vec<Arc<str>> = vec![Arc::from("minecraft:air"), Arc::from("minecraft:chest")];
        let mut column = super::decode_plugin_chunk(&raw, 16, 8, 7, height, true).unwrap();
        super::attach_plugin_block_entities(&mut column, -2, 3, -64, &names);
        super::merge_plugin_tiles(&mut column, -2, 3, -64, decoded.tiles);
        let chest = &column.block_entities[&[-30, -59, 51]];
        assert_eq!(
            chest.nbt.get("LootTable"),
            Some(&Tag::String("minecraft:chests/igloo_chest".into()))
        );
        assert!(chest.nbt.contains_key("Items"));
        // Без флага лишние байты — битый ответ.
        raw[0] = 0;
        assert!(super::decode_plugin_chunk_parts(&raw, height).is_none());
    }

    #[test]
    fn plugin_block_entities_preserve_structure_nbt() {
        let height = 16;
        let states = height * 256;
        let mut raw = vec![0u8; 1 + states * 2];
        let at = 1 + ((5 * 16 + 3) * 16 + 2) * 2;
        raw[at..at + 2].copy_from_slice(&42u16.to_be_bytes());
        let spawner_at = 1 + ((2 * 16 + 6) * 16 + 4) * 2;
        raw[spawner_at..spawner_at + 2].copy_from_slice(&43u16.to_be_bytes());
        let mut names: Vec<Arc<str>> = vec![Arc::from(""); 44];
        names[0] = Arc::from("minecraft:air");
        names[42] = Arc::from("minecraft:chest");
        names[43] = Arc::from("minecraft:spawner");
        let mut column = super::decode_plugin_chunk(&raw, 16, 8, 7, height, true).unwrap();
        let pos = [-32 + 2, -64 + 5, 48 + 3];
        let mut nbt = chunkwake_world::nbt::Compound::new();
        nbt.insert(
            "LootTable".into(),
            Tag::String("minecraft:chests/simple_dungeon".into()),
        );
        nbt.insert(
            "Items".into(),
            Tag::List(vec![Tag::Compound(chunkwake_world::nbt::Compound::new())]),
        );
        column.block_entities.insert(
            pos,
            chunkwake_world::BlockEntity {
                id: "minecraft:chest".into(),
                nbt,
            },
        );
        let spawner_pos = [-32 + 4, -64 + 2, 48 + 6];
        let mut spawner_nbt = chunkwake_world::nbt::Compound::new();
        let mut entity = chunkwake_world::nbt::Compound::new();
        entity.insert("id".into(), Tag::String("minecraft:silverfish".into()));
        let mut spawn_data = chunkwake_world::nbt::Compound::new();
        spawn_data.insert("entity".into(), Tag::Compound(entity));
        spawner_nbt.insert("SpawnData".into(), Tag::Compound(spawn_data));
        column.block_entities.insert(
            spawner_pos,
            chunkwake_world::BlockEntity {
                id: "minecraft:mob_spawner".into(),
                nbt: spawner_nbt,
            },
        );
        let added = super::attach_plugin_block_entities(&mut column, -2, 3, -64, &names);
        assert_eq!(added, 0);
        let chest = column.block_entities.get(&pos).expect("сундук структуры");
        assert!(chest.nbt.contains_key("LootTable"));
        assert!(chest.nbt.contains_key("Items"));
        let spawner = column
            .block_entities
            .get(&spawner_pos)
            .expect("спавнер структуры");
        assert_eq!(spawner.id, "minecraft:mob_spawner");
        assert!(
            spawner
                .nbt
                .get("SpawnData")
                .and_then(Tag::as_compound)
                .and_then(|data| data.get("entity"))
                .and_then(Tag::as_compound)
                .and_then(|entity| entity.get("id"))
                .and_then(Tag::as_str)
                == Some("minecraft:silverfish")
        );
    }

    #[test]
    fn structure_spawn_overrides_are_parsed() {
        let value = serde_json::json!({
            "spawn_overrides": {
                "monster": {
                    "bounding_box": "piece",
                    "spawns": [
                        {"type": "minecraft:witch", "count": 1, "weight": 3},
                        {"type": "minecraft:blaze", "weight": 1,
                         "count": {"min_inclusive": 2, "max_inclusive": 3}}
                    ]
                },
                "creature": {
                    "bounding_box": "full",
                    "spawns": [{"type": "minecraft:cat", "count": 1, "weight": 1}]
                }
            }
        });
        let parsed = super::parse_structure_spawns(&value);
        let monster = &parsed["monster"];
        assert!(!monster.full_box);
        assert_eq!(monster.entries.len(), 2);
        assert_eq!(
            monster.entries[0].species,
            Some(chunkwake_net::mobs::Species::Witch)
        );
        assert_eq!((monster.entries[0].min, monster.entries[0].max), (1, 1));
        assert_eq!(
            monster.entries[1].species,
            Some(chunkwake_net::mobs::Species::Blaze)
        );
        assert_eq!((monster.entries[1].min, monster.entries[1].max), (2, 3));
        let creature = &parsed["creature"];
        assert!(creature.full_box);
        assert_eq!(
            creature.entries[0].species,
            Some(chunkwake_net::mobs::Species::Cat)
        );
        assert!(super::parse_structure_spawns(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn redstone_item_places_wire() {
        // `default_state` вызывается уже с именем блока, поэтому id пыли хранит состояние провода.
        let cases = [
            ("minecraft:redstone", "minecraft:redstone_wire"),
            ("minecraft:string", "minecraft:tripwire"),
            ("minecraft:wheat_seeds", "minecraft:wheat"),
            ("minecraft:carrot", "minecraft:carrots"),
            ("minecraft:potato", "minecraft:potatoes"),
            ("minecraft:beetroot_seeds", "minecraft:beetroots"),
            ("minecraft:melon_seeds", "minecraft:melon_stem"),
            ("minecraft:pumpkin_seeds", "minecraft:pumpkin_stem"),
            ("minecraft:torchflower_seeds", "minecraft:torchflower_crop"),
            ("minecraft:pitcher_pod", "minecraft:pitcher_crop"),
            ("minecraft:cocoa_beans", "minecraft:cocoa"),
            ("minecraft:sweet_berries", "minecraft:sweet_berry_bush"),
            ("minecraft:glow_berries", "minecraft:cave_vines"),
            ("minecraft:powder_snow_bucket", "minecraft:powder_snow"),
            ("minecraft:stone", "minecraft:stone"),
            ("minecraft:repeater", "minecraft:repeater"),
            ("minecraft:stick", "minecraft:stick"),
        ];
        for (item, block) in cases {
            assert_eq!(block_name_for_item(item), block);
        }
    }

    /// Клетки пути берут теги `pathfinding/*`: мобы обходят кактус и ягоды,
    /// не ломятся сквозь листву и рыхлый снег, а кувшинка — опора лягушки.
    #[test]
    fn path_cells_follow_the_block_tags() {
        use chunkwake_net::mobs::path::{Cell, PathType, load_cells};
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = chunkwake_data::world::Blocks::load(&data).expect("blocks.json");
        let tags = chunkwake_net::play::load_registry_tags(&data, "block");
        let placement = chunkwake_net::placement::Placement::with_states(
            blocks.states(),
            Vec::new(),
            Default::default(),
        );
        let cells = load_cells(&data, &placement, &tags).expect("path_types.csv");
        let cell = |name: &str| cells[blocks.default_state(name).unwrap() as usize];
        for (name, kind) in [
            ("minecraft:air", PathType::Open),
            ("minecraft:stone", PathType::Blocked),
            ("minecraft:cactus", PathType::Damaging),
            ("minecraft:sweet_berry_bush", PathType::Damaging),
            ("minecraft:powder_snow", PathType::PowderSnow),
            ("minecraft:honey_block", PathType::StickyHoney),
            ("minecraft:oak_leaves", PathType::Leaves),
            ("minecraft:rail", PathType::Rail),
            ("minecraft:cocoa", PathType::Cocoa),
            ("minecraft:wither_rose", PathType::DamageCautious),
            ("minecraft:lily_pad", PathType::Trapdoor),
            ("minecraft:oak_trapdoor", PathType::Trapdoor),
            ("minecraft:oak_fence", PathType::Fence),
            ("minecraft:cobblestone_wall", PathType::Fence),
            ("minecraft:oak_door", PathType::DoorWoodClosed),
            ("minecraft:iron_door", PathType::DoorIronClosed),
            ("minecraft:fire", PathType::Fire),
            ("minecraft:lava", PathType::Lava),
            ("minecraft:water", PathType::Water),
            ("minecraft:short_grass", PathType::Open),
        ] {
            assert_eq!(cell(name).kind, kind, "{name}");
        }
        assert!(cell("minecraft:lily_pad").has(Cell::FROG_PERCH));
        assert!(cell("minecraft:big_dripleaf").has(Cell::FROG_PERCH));
        assert!(!cell("minecraft:oak_trapdoor").has(Cell::FROG_PERCH));
    }

    /// Динамические миры: тот же генератор/настройки, но свой сид. Два разных
    /// сида дают разный рельеф в одних координатах, один сид — одинаковый.
    /// Без `CHUNKWAKE_DATA` тест пропускается, как в `chunkwake-worldgen`.
    #[test]
    fn dynamic_world_factory_seeds_terrain() {
        use chunkwake_data::registries::RegistryData;
        use chunkwake_data::world::{Blocks, DimensionType};
        use std::collections::HashMap;
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = Blocks::load(&data).expect("blocks.json");
        let registries = RegistryData::load(&data).expect("registries");
        let biome_ids: HashMap<String, u32> = registries
            .synchronized
            .iter()
            .find(|r| r.name == "worldgen/biome")
            .map(|r| {
                r.entries
                    .iter()
                    .enumerate()
                    .map(|(i, name)| (name.clone(), i as u32))
                    .collect()
            })
            .unwrap_or_default();
        let state = |name: &str| blocks.default_state(name).ok().map(|s| s as u32);
        let palette = chunkwake_worldgen::feature::Palette::new(&data, &blocks.states(), &state);
        let dim = DimensionType::load(&data, "overworld").expect("dimension_type");
        let nether_base = super::DynamicBase::new(
            &data,
            "minecraft:the_nether",
            0,
            "minecraft:nether",
            "minecraft:netherrack",
            "minecraft:lava",
            "minecraft:nether_wastes",
            None,
            None,
        );
        let block_names = std::sync::Arc::new(super::state_names(&blocks));
        let factory = super::dynamic_world_factory(
            &data,
            0,
            Some(&super::level::Noise::overworld()),
            &blocks,
            &block_names,
            &biome_ids,
            1,
            dim,
            Some(nether_base),
            None,
            Vec::new(),
            crate::config::MemoryBudget::resolve(crate::config::MemoryProfile::Normal, 10),
            palette,
        );
        let terrain = |seed: i64| {
            let spec = chunkwake_net::play::DynamicSpec {
                seed,
                ..chunkwake_net::play::DynamicSpec::default()
            };
            let generator = factory(&spec).expect("генератор динамического мира");
            generator.terrain.expect("terrain").clone()(0, 0)
                .expect("новый чанк")
                .encode_body()
        };
        let first = terrain(1);
        let same = terrain(1);
        let other = terrain(2);
        assert_eq!(first, same, "тот же сид — тот же столбец");
        assert_ne!(first, other, "разные сиды — разный рельеф");

        // `WorldCreator.type(FLAT)` + generatorSettings: слои из JSON.
        let flat = factory(&chunkwake_net::play::DynamicSpec {
            seed: 1,
            world_type: chunkwake_net::play::DynamicWorldType::Flat,
            generator_settings: Some(
                r#"{"layers":[{"block":"bedrock","height":1},{"block":"stone","height":3}],"biome":"minecraft:plains"}"#
                    .into(),
            ),
            ..chunkwake_net::play::DynamicSpec::default()
        })
        .expect("плоский генератор");
        let column = flat.terrain.expect("flat terrain")(0, 0).expect("чанк");
        assert_eq!(
            column.block(0, 0, 0),
            blocks.default_state("minecraft:bedrock").unwrap() as u32
        );
        assert_eq!(
            column.block(0, 1, 0),
            blocks.default_state("minecraft:stone").unwrap() as u32
        );
        assert_eq!(
            column.block(0, 3, 0),
            blocks.default_state("minecraft:stone").unwrap() as u32
        );

        // DEBUG_ALL_BLOCK_STATES: барьерный пол и сетка состояний.
        let debug = factory(&chunkwake_net::play::DynamicSpec {
            seed: 1,
            world_type: chunkwake_net::play::DynamicWorldType::DebugAllBlockStates,
            ..chunkwake_net::play::DynamicSpec::default()
        })
        .expect("debug-генератор");
        let column = debug.terrain.expect("debug terrain")(0, 0).expect("чанк");
        assert_eq!(
            column.block(0, (60 - (-64)) as usize, 0),
            blocks.default_state("minecraft:barrier").unwrap() as u32
        );
        let air = blocks.default_state("minecraft:air").unwrap() as u32;
        assert_ne!(column.block(1, (70 - (-64)) as usize, 3), air);

        // `environment(NETHER)`: свой генератор и блок измерения.
        let nether = factory(&chunkwake_net::play::DynamicSpec {
            seed: 7,
            environment: chunkwake_net::play::DynamicEnvironment::Nether,
            ..chunkwake_net::play::DynamicSpec::default()
        })
        .expect("адский генератор");
        let column = nether.terrain.expect("nether terrain")(0, 0).expect("чанк");
        let netherrack = blocks.default_state("minecraft:netherrack").unwrap() as u32;
        let mut found = false;
        'scan: for y in 0..256 {
            for z in 0..16 {
                for x in 0..16 {
                    if column.block(x, y, z) == netherrack {
                        found = true;
                        break 'scan;
                    }
                }
            }
        }
        assert!(found, "адский мир заполнен netherrack");
    }
}
