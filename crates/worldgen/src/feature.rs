//! Фичи декорации (`ChunkGenerator.applyBiomeDecoration`): размещённые фичи
//! `worldgen/placed_feature` с модификаторами размещения, порядок шагов
//! `FeatureSorter` и сиды `WorldgenRandom` бит в бит. Перенесены руды
//! (`ore`, `scattered_ore`); фичи других типов пока пропускаются целиком —
//! каждая фича пересевает генератор, так что пропуск не сдвигает остальные.

use crate::carver::{HeightP, IntP};
use crate::noise::{NormalNoise, Simplex};
use crate::random::{Bits, Legacy, Worldgen};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

/// По ID состояния блока его имя и свойства, как в реестре сервера.
pub type States = [Option<(&'static str, &'static [(&'static str, &'static str)])>];

/// Мир глазами фичи (`WorldGenLevel` региона 3×3 чанка). Координаты мировые.
pub trait Level {
    fn min_y(&self) -> i32;
    fn height(&self) -> i32;
    /// `ChunkGenerator.getGenDepth`: высота шума, у Ада и Края меньше мира.
    fn gen_height(&self) -> i32 {
        self.height()
    }
    /// Блок; вне региона и высоты мира — воздух.
    fn get(&self, x: i32, y: i32, z: i32) -> u32;
    fn set(&mut self, x: i32, y: i32, z: i32, state: u32);
    /// `ensureCanWrite`: чанк в радиусе записи от центра.
    fn can_write(&self, x: i32, z: i32) -> bool;
    /// `PlaceCommand.checkLoaded`: загружены ли все чанки коробки. Генерация
    /// пишет в свой регион, вопрос есть только у команд.
    fn resident(&self, _min: [i32; 3], _max: [i32; 3]) -> bool {
        true
    }
    /// `getHeight(type, x, z)`: первый свободный y над столбцом.
    fn surface(&self, kind: Heightmap, x: i32, z: i32) -> i32;
    /// `getSeaLevel`.
    fn sea_level(&self) -> i32;
    /// Есть ли в измерении небесный свет (`has_skylight`).
    fn has_skylight(&self) -> bool {
        true
    }
    /// `getBiome(pos)` с «дрожанием» границ.
    fn biome(&self, x: i32, y: i32, z: i32) -> u32;
    /// Клетка, чью форму надо пересчитать после декорации соседей
    /// (`markPosForPostProcessing`). По умолчанию некуда записать.
    fn mark_shape(&mut self, _x: i32, _y: i32, _z: i32) {}
    /// `scheduleTick(pos, fluid, 0)`: жидкость потечёт, когда чанк станет
    /// полным. По умолчанию некуда записать.
    fn schedule_fluid(&mut self, _x: i32, _y: i32, _z: i32) {}
    /// `scheduleTick(pos, block, 1)` блока, поставленного фичей.
    fn schedule_block(&mut self, _x: i32, _y: i32, _z: i32) {}
    /// `level.getRandom().nextBoolean()`: случайность региона, а не фичи.
    fn region_bool(&mut self) -> bool {
        false
    }
    /// `Level.setBlockEntity` для сундуков структур: ванила пишет в них
    /// `LootTable` и `LootTableSeed`, а не готовые предметы.
    fn set_block_entity(
        &mut self,
        _x: i32,
        _y: i32,
        _z: i32,
        _id: &str,
        _nbt: chunkwake_world::nbt::Compound,
    ) {
    }
    /// `ServerLevelAccessor.addFreshEntity`: сущность из шаблона или
    /// `postProcess` куска структуры. `Pos` в NBT уже мировые координаты.
    fn add_entity(&mut self, _nbt: chunkwake_world::nbt::Compound) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heightmap {
    /// `WORLD_SURFACE(_WG)`: всё, кроме воздуха.
    WorldSurface,
    /// `OCEAN_FLOOR(_WG)`: тег `blocks_motion_in_heightmap`.
    OceanFloor,
    /// `MOTION_BLOCKING`: тот же тег или жидкость.
    MotionBlocking,
    /// `MOTION_BLOCKING_NO_LEAVES`: тег без листвы или жидкость.
    MotionBlockingNoLeaves,
    /// `WORLD_SURFACE_WG` и `OCEAN_FLOOR_WG`: те же правила, но карта
    /// застывает после рельефа — прото-чанк в статусе `TERRAIN` при записи
    /// фич обновляет лишь итоговые карты.
    WorldSurfaceWg,
    OceanFloorWg,
}

impl Heightmap {
    pub const ALL: [Heightmap; 4] = [
        Self::WorldSurface,
        Self::OceanFloor,
        Self::MotionBlocking,
        Self::MotionBlockingNoLeaves,
    ];

    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "WORLD_SURFACE" => Ok(Self::WorldSurface),
            "OCEAN_FLOOR" => Ok(Self::OceanFloor),
            "WORLD_SURFACE_WG" => Ok(Self::WorldSurfaceWg),
            "OCEAN_FLOOR_WG" => Ok(Self::OceanFloorWg),
            "MOTION_BLOCKING" => Ok(Self::MotionBlocking),
            "MOTION_BLOCKING_NO_LEAVES" => Ok(Self::MotionBlockingNoLeaves),
            other => Err(format!("heightmap {other} is not supported")),
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Жидкость состояния (`getFluidState`): источник и течение различаются
/// свойством `source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fluid {
    #[default]
    None,
    Water,
    FlowingWater,
    Lava,
    FlowingLava,
}

impl Fluid {
    pub fn is_water(self) -> bool {
        matches!(self, Self::Water | Self::FlowingWater)
    }
    pub fn is_lava(self) -> bool {
        matches!(self, Self::Lava | Self::FlowingLava)
    }
}

/// Чем блок проверяет `canSurvive` — по классу блока ванили.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Survive {
    #[default]
    Always,
    /// `VegetationBlock`: снизу `supports_vegetation`.
    Vegetation,
    /// `DryVegetationBlock`: снизу `supports_dry_vegetation`.
    Dry,
    /// `DoublePlantBlock`: нижняя половина как растение, верхняя — над нижней.
    Double,
    Seagrass,
    TallSeagrass,
    SugarCane,
    Cactus,
    /// Нужна прочная грань снизу (`LeafLitterBlock`).
    SturdyBelow,
    MossyCarpet,
    Mushroom,
    Snow,
    /// Корни, грибы и ростки Ада, бамбук, азалии: снизу свой тег
    /// `supports_<блок>`.
    OwnTag,
    LilyPad,
    SmallDripleaf,
    BigDripleaf,
    /// `SporeBlossomBlock`: сверху опора по центру, сама клетка не в воде.
    SporeBlossom,
    SeaPickle,
    SoulFire,
    /// `AbstractCrystalClusterBlock`: прочная грань со стороны, обратной `facing`.
    Crystal,
}

impl Survive {
    fn of_class(class: &str) -> Self {
        match class {
            "FlowerBlock"
            | "TallGrassBlock"
            | "BushBlock"
            | "SaplingBlock"
            | "FireflyBushBlock"
            | "FlowerBedBlock"
            | "SweetBerryBushBlock"
            | "EyeblossomBlock" => Self::Vegetation,
            "DryVegetationBlock" | "ShortDryGrassBlock" | "TallDryGrassBlock" => Self::Dry,
            "DoublePlantBlock" | "TallFlowerBlock" => Self::Double,
            "SeagrassBlock" => Self::Seagrass,
            "TallSeagrassBlock" => Self::TallSeagrass,
            "SugarCaneBlock" => Self::SugarCane,
            "CactusBlock" => Self::Cactus,
            "LeafLitterBlock" | "FireBlock" => Self::SturdyBelow,
            "MossyCarpetBlock" => Self::MossyCarpet,
            "MushroomBlock" => Self::Mushroom,
            "SnowLayerBlock" => Self::Snow,
            "NetherRootsBlock"
            | "NetherFungusBlock"
            | "NetherSproutsBlock"
            | "NetherWartBlock"
            | "AzaleaBlock"
            | "WitherRoseBlock"
            | "BambooStalkBlock"
            | "BambooSaplingBlock"
            | "MangrovePropaguleBlock" => Self::OwnTag,
            "LilyPadBlock" => Self::LilyPad,
            "SmallDripleafBlock" => Self::SmallDripleaf,
            "BigDripleafBlock" => Self::BigDripleaf,
            "SporeBlossomBlock" => Self::SporeBlossom,
            "SeaPickleBlock" => Self::SeaPickle,
            "SoulFireBlock" => Self::SoulFire,
            "IceCrystalBlock" | "AmethystClusterBlock" => Self::Crystal,
            _ => Self::Always,
        }
    }
}

/// Множество состояний блоков, бит на состояние. Таких множеств у генератора
/// сотни, и байт на состояние стоил бы десятков мегабайт.
#[derive(Clone, Debug, Default)]
pub struct StateSet {
    words: Box<[u64]>,
    len: usize,
}

impl StateSet {
    fn set(&mut self, state: usize, on: bool) {
        let bit = 1 << (state % 64);
        if on {
            self.words[state / 64] |= bit;
        } else {
            self.words[state / 64] &= !bit;
        }
    }

    fn heap_bytes(&self) -> usize {
        self.words.len() * 8
    }

    fn get(&self, state: usize) -> Option<&bool> {
        (state < self.len).then(|| &self[state])
    }
}

impl std::ops::Index<usize> for StateSet {
    type Output = bool;

    #[inline]
    fn index(&self, state: usize) -> &bool {
        if self.words[state / 64] >> (state % 64) & 1 != 0 {
            &true
        } else {
            &false
        }
    }
}

impl FromIterator<bool> for StateSet {
    fn from_iter<T: IntoIterator<Item = bool>>(states: T) -> Self {
        let (mut words, mut len) = (Vec::new(), 0);
        for on in states {
            if len % 64 == 0 {
                words.push(0u64);
            }
            words[len / 64] |= u64::from(on) << (len % 64);
            len += 1;
        }
        Self {
            words: words.into(),
            len,
        }
    }
}

/// Состояния блоков сервера: имя блока по состоянию, состояния по свойствам
/// и теги блоков из `data/minecraft/tags/block`.
#[derive(Clone)]
pub struct Palette {
    /// Состояние → номер блока.
    block_of: Arc<Vec<u32>>,
    /// Состояние → свойства: пары индексов в [`Self::strings`].
    /// Одинаковые наборы общие.
    props: Arc<Vec<Row>>,
    /// Пул строк ключей и значений свойств: одна строка на все состояния.
    strings: Arc<Vec<String>>,
    /// Имя блока → номер и его состояния по порядку.
    blocks: Arc<HashMap<String, (u32, Vec<u32>)>>,
    /// Номер блока → его имя.
    block_names: Arc<Vec<String>>,
    /// Номер блока → его состояния.
    by_block: Arc<Vec<Vec<u32>>>,
    /// Номер блока → смешанное основание его состояний, если они идут
    /// подряд произведением значений: `with_prop` сдвигом номера вместо
    /// перебора всех состояний блока со сравнением строк (у `sculk_vein` их
    /// 128, и на этом стояло распространение скалка).
    layouts: Arc<Vec<Option<StateLayout>>>,
    defaults: Arc<HashMap<String, u32>>,
    air: Arc<StateSet>,
    fluid: Arc<Vec<Fluid>>,
    /// `isSolid`, `canBeReplaced`, `LiquidBlock` по состоянию.
    solid: Arc<StateSet>,
    replaceable: Arc<StateSet>,
    liquid: Arc<StateSet>,
    /// Состояния блоков, у которых есть блок-сущность.
    tiles: Arc<StateSet>,
    /// Коллизия — один полный куб. Для блоков этих шаблонов это совпадает
    /// с `isCollisionShapeFullBlock && !hasDynamicShape`.
    full_cube: Arc<StateSet>,
    /// Биты `isFaceSturdy` по `Direction`: низ, верх, север, юг, запад, восток.
    sturdy: Arc<Vec<u8>>,
    /// `Block.canSupportCenter(..., DOWN)`: низ формы опоры закрывает
    /// квадрат 7..9 в центре (столб забора, цепь, стена).
    center_down: Arc<StateSet>,
    /// Опора по центру верхней грани: `Block.canSupportCenter(.., UP)`.
    center_up: Arc<StateSet>,
    survive: Arc<Vec<Survive>>,
    edge: Arc<Vec<shape::Edge>>,
    /// Теги карт высот: `blocks_motion_in_heightmap` и без листвы.
    motion: Arc<StateSet>,
    motion_no_leaves: Arc<StateSet>,
    tags: HashMap<String, Arc<StateSet>>,
    tag_dir: std::path::PathBuf,
    /// Теги, которые читает `canSurvive`.
    support: Support,
    /// `#features_cannot_replace`.
    protected: Arc<StateSet>,
    /// Сид мира: шумы фич вроде жеод строятся от него.
    pub(crate) world_seed: i64,
    /// Климат биомов для `Biome.getTemperature`. Индекс — сетевой ID биома;
    /// до заполнения в `Features::load` — пусто.
    climate: Arc<Vec<Climate>>,
}

/// Свойства одного состояния.
type Row = Arc<[(u32, u32)]>;

/// Свойства блока со всеми значениями и шагом номера состояния на каждое.
type StateLayout = Vec<(String, Vec<String>, u32)>;

/// Раскладка состояний блока, если номер состояния — `первый + Σ индекс
/// значения × шаг`; проверяется на всех состояниях, иначе `None`.
fn state_layout(list: &[u32], props: &[Row], strings: &[String]) -> Option<StateLayout> {
    let &first = list.first()?;
    if list.iter().enumerate().any(|(i, &s)| s != first + i as u32) {
        return None;
    }
    let base = props.get(first as usize)?;
    let mut layout: StateLayout = Vec::with_capacity(base.len());
    for (k, &(ki, vi)) in base.iter().enumerate() {
        let key = strings.get(ki as usize)?;
        let value = strings.get(vi as usize)?;
        let mut values: Vec<String> = Vec::new();
        let mut stride = 0;
        for (i, &s) in list.iter().enumerate() {
            let &(k2, v2) = props.get(s as usize)?.get(k)?;
            if strings.get(k2 as usize)? != key {
                return None;
            }
            let v = strings.get(v2 as usize)?;
            if !values.contains(v) {
                values.push(v.clone());
            }
            if stride == 0 && v != value {
                stride = i as u32;
            }
        }
        layout.push((key.clone(), values, stride));
    }
    for (i, &s) in list.iter().enumerate() {
        let row = props.get(s as usize)?;
        let mut at = 0;
        for (k, (_, values, stride)) in layout.iter().enumerate() {
            let &(_, vi) = row.get(k)?;
            let v = strings.get(vi as usize)?;
            at += values.iter().position(|x| x == v)? as u32 * stride;
        }
        if at != i as u32 {
            return None;
        }
    }
    Some(layout)
}

/// `Biome.ClimateSettings`: то, от чего зависят снег, лёд и холодные руины.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Climate {
    temperature: f32,
    /// `temperature_modifier: frozen`.
    frozen: bool,
    /// `has_precipitation`.
    precipitation: bool,
}

/// `Biome.TEMPERATURE_NOISE`.
fn temperature_noise() -> &'static Simplex {
    static NOISE: std::sync::OnceLock<Simplex> = std::sync::OnceLock::new();
    NOISE.get_or_init(|| Simplex::new(&mut Legacy::new(1234), true))
}

/// `Biome.FROZEN_TEMPERATURE_NOISE`: три слоя (частота, амплитуда).
fn frozen_noise(x: f64, z: f64) -> f32 {
    static NOISE: std::sync::OnceLock<[Simplex; 3]> = std::sync::OnceLock::new();
    let layers = NOISE.get_or_init(|| {
        let mut r = Legacy::new(3456);
        [
            Simplex::new(&mut r, true),
            Simplex::new(&mut r, true),
            Simplex::new(&mut r, true),
        ]
    });
    let mut value = 0.0f32;
    for (noise, (freq, amp)) in
        layers
            .iter()
            .zip([(1.0, 0.14285715f32), (0.5, 0.2857143), (0.25, 0.5714286)])
    {
        value += amp * noise.get(x * freq, z * freq);
    }
    value
}

/// `Biome.getHeightAdjustedTemperature`. Неизвестный биом тёплый — лучше
/// без льда, чем лёд в пустыне.
pub(crate) fn temperature(climate: &[Climate], biome: u32, pos: [i32; 3], sea_level: i32) -> f32 {
    let Some(c) = climate.get(biome as usize) else {
        return 2.0;
    };
    let mut t = c.temperature;
    if c.frozen {
        // `TemperatureModifier.FROZEN`.
        let large = (frozen_noise(pos[0] as f64 * 0.05, pos[2] as f64 * 0.05) * 7.0) as f64;
        let edge = biome_info_noise().get(pos[0] as f64 * 0.2, pos[2] as f64 * 0.2) as f64;
        if large + edge < 0.3
            && (biome_info_noise().get(pos[0] as f64 * 0.09, pos[2] as f64 * 0.09) as f64) < 0.8
        {
            t = 0.2;
        }
    }
    let snow_level = sea_level + 17;
    if pos[1] > snow_level {
        let v = temperature_noise().get((pos[0] as f32 / 8.0) as f64, (pos[2] as f32 / 8.0) as f64)
            * 8.0;
        t - (v + pos[1] as f32 - snow_level as f32) * 0.05 / 40.0
    } else {
        t
    }
}

/// `Biome.getTemperature(BlockPos, seaLevel)` для одного биома.
pub fn height_adjusted_temperature(base: f32, frozen: bool, pos: [i32; 3], sea_level: i32) -> f32 {
    let climate = [Climate {
        temperature: base,
        frozen,
        precipitation: true,
    }];
    temperature(&climate, 0, pos, sea_level)
}

/// `Biome.coldEnoughToSnow`.
pub(crate) fn cold_enough_to_snow(
    climate: &[Climate],
    biome: u32,
    pos: [i32; 3],
    sea_level: i32,
) -> bool {
    // `< 0.15` и NaN, как `!(t >= 0.15)` у ванили.
    !matches!(
        temperature(climate, biome, pos, sea_level).partial_cmp(&0.15),
        Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
    )
}

/// NBT спавнера моба в формате `BaseSpawner.save` 26.3: значения по
/// умолчанию и `SpawnData.entity.id`, если структура заранее задаёт моба
/// (`setEntityId`). `SpawnPotentials` при этом пуст.
pub(crate) fn spawner_nbt(entity: Option<&str>) -> chunkwake_world::nbt::Compound {
    use chunkwake_world::nbt::{Compound, Tag};
    let mut nbt = Compound::new();
    if let Some(id) = entity {
        let mut entity_tag = Compound::new();
        entity_tag.insert("id".into(), Tag::String(id.to_owned()));
        let mut spawn = Compound::new();
        spawn.insert("entity".into(), Tag::Compound(entity_tag));
        nbt.insert("SpawnData".into(), Tag::Compound(spawn));
    }
    nbt.insert("SpawnPotentials".into(), Tag::List(Vec::new()));
    // `Paper.Delay/MinSpawnDelay/MaxSpawnDelay` пишутся только при выходе за
    // short (32767); у умолчаний их нет, как у `BaseSpawner.save`.
    nbt.insert("Delay".into(), Tag::Short(20));
    nbt.insert("MinSpawnDelay".into(), Tag::Short(200));
    nbt.insert("MaxSpawnDelay".into(), Tag::Short(800));
    nbt.insert("SpawnCount".into(), Tag::Short(4));
    nbt.insert("MaxNearbyEntities".into(), Tag::Short(6));
    nbt.insert("RequiredPlayerRange".into(), Tag::Short(16));
    nbt.insert("SpawnRange".into(), Tag::Short(4));
    nbt
}

#[derive(Clone, Default)]
struct Support {
    vegetation: Arc<StateSet>,
    dry: Arc<StateSet>,
    cane: Arc<StateSet>,
    cane_adjacent: Arc<StateSet>,
    cactus: Arc<StateSet>,
    no_seagrass: Arc<StateSet>,
    no_snow: Arc<StateSet>,
    snow: Arc<StateSet>,
    lily_pad: Arc<StateSet>,
    small_dripleaf: Arc<StateSet>,
    big_dripleaf: Arc<StateSet>,
    soul_fire: Arc<StateSet>,
    /// `beneath_bamboo_podzol_replaceable`: что бамбук меняет на подзол.
    bamboo_podzol: Arc<StateSet>,
    /// `snow`: под чем трава заснежена.
    snowy: Arc<StateSet>,
    cocoa: Arc<StateSet>,
    hanging_propagule: Arc<StateSet>,
    /// Номер блока → его тег опоры (`Survive::OwnTag`).
    own: HashMap<u32, Arc<StateSet>>,
}

impl Palette {
    /// Приблизительный размер таблиц; общий Arc учитывается в каждом измерении.
    pub fn heap_bytes(&self) -> usize {
        let props = self
            .props
            .iter()
            .map(|row| std::mem::size_of_val(&**row) / Arc::strong_count(row))
            .sum::<usize>()
            + self.strings.iter().map(String::capacity).sum::<usize>();
        let blocks = self
            .blocks
            .iter()
            .map(|(name, (_, states))| name.capacity() + states.capacity() * 4)
            .sum::<usize>();
        props
            + blocks
            + self.block_of.capacity() * 4
            + self.block_names.iter().map(String::capacity).sum::<usize>()
            + self
                .by_block
                .iter()
                .map(|v| v.capacity() * 4)
                .sum::<usize>()
            + self.defaults.keys().map(String::capacity).sum::<usize>()
            + self.tags.values().map(|v| v.heap_bytes()).sum::<usize>()
            + self.air.heap_bytes()
            + self.solid.heap_bytes()
            + self.replaceable.heap_bytes()
            + self.liquid.heap_bytes()
            + self.full_cube.heap_bytes()
            + self.center_down.heap_bytes()
            + self.center_up.heap_bytes()
            + self.sturdy.capacity()
            + self.survive.capacity() * std::mem::size_of::<Survive>()
            + self.edge.capacity() * std::mem::size_of::<shape::Edge>()
    }

    /// `states` — по ID состояния имя блока и свойства (как в реестре сервера);
    /// `default` — состояние блока по умолчанию.
    pub fn new(data_dir: &Path, states: &States, default: &dyn Fn(&str) -> Option<u32>) -> Self {
        let mut blocks: HashMap<String, (u32, Vec<u32>)> = HashMap::new();
        let mut block_of = Vec::with_capacity(states.len());
        let mut props: Vec<Row> = Vec::with_capacity(states.len());
        // Наборы из реестра уже общие: копия на каждый адрес.
        let mut rows: HashMap<*const (&'static str, &'static str), Row> = HashMap::new();
        let empty: Row = Arc::new([]);
        let mut strings: Vec<String> = Vec::new();
        let mut string_ids: HashMap<String, u32> = HashMap::new();
        let mut intern = |s: &str| -> u32 {
            if let Some(&id) = string_ids.get(s) {
                return id;
            }
            let id = strings.len() as u32;
            strings.push(s.to_owned());
            string_ids.insert(s.to_owned(), id);
            id
        };
        for (id, s) in states.iter().enumerate() {
            match s {
                Some((name, p)) => {
                    let next = blocks.len() as u32;
                    let e = blocks
                        .entry((*name).to_owned())
                        .or_insert((next, Vec::new()));
                    e.1.push(id as u32);
                    block_of.push(e.0);
                    if p.is_empty() {
                        props.push(empty.clone());
                        continue;
                    }
                    let row = rows
                        .entry(p.as_ptr())
                        .or_insert_with(|| p.iter().map(|(k, v)| (intern(k), intern(v))).collect());
                    props.push(row.clone());
                }
                None => {
                    block_of.push(u32::MAX);
                    props.push(empty.clone());
                }
            }
        }
        drop(string_ids);
        let defaults = blocks
            .keys()
            .filter_map(|n| default(n).map(|s| (n.clone(), s)))
            .collect();
        let n = states.len();
        let none: Arc<StateSet> = Arc::new((0..n).map(|_| false).collect());
        let mut p = Self {
            air: none.clone(),
            fluid: Arc::new(vec![Fluid::None; n]),
            solid: none.clone(),
            replaceable: none.clone(),
            liquid: none.clone(),
            tiles: Arc::default(),
            full_cube: none.clone(),
            sturdy: Arc::new(vec![0; n]),
            center_down: none.clone(),
            center_up: none.clone(),
            survive: Arc::new(vec![Survive::Always; n]),
            edge: Arc::new(vec![shape::Edge::Fixed; n]),
            motion: Arc::default(),
            motion_no_leaves: Arc::default(),
            by_block: Arc::new({
                let mut v = vec![Vec::new(); blocks.len()];
                for (id, list) in blocks.values() {
                    v[*id as usize] = list.clone();
                }
                v
            }),
            layouts: Arc::new(Vec::new()),
            block_of: Arc::new(block_of),
            props: Arc::new(props),
            strings: Arc::new(strings),
            block_names: Arc::new({
                let mut v = vec![String::new(); blocks.len()];
                for (name, (id, _)) in &blocks {
                    v[*id as usize] = name.clone();
                }
                v
            }),
            blocks: Arc::new(blocks),
            defaults: Arc::new(defaults),
            tags: HashMap::new(),
            tag_dir: data_dir.join("data/minecraft/tags/block"),
            support: Support::default(),
            protected: Default::default(),
            world_seed: 0,
            climate: Arc::new(Vec::new()),
        };
        p.layouts = Arc::new(
            p.by_block
                .iter()
                .map(|list| state_layout(list, &p.props, &p.strings))
                .collect(),
        );
        p.tiles = Arc::new(tiles::states(&p));
        for name in ["minecraft:air", "minecraft:cave_air", "minecraft:void_air"] {
            for s in p.states_of(name) {
                Arc::make_mut(&mut p.air).set(s as usize, true);
            }
        }
        // `reports/worldgen_blocks.csv`: жидкость, isSolid, canBeReplaced, класс.
        let rows = std::fs::read_to_string(data_dir.join("reports/worldgen_blocks.csv"))
            .unwrap_or_default();
        for (id, line) in rows.lines().enumerate().take(n) {
            let mut f = line.split(',');
            let fluid = f.next().unwrap_or("0");
            Arc::make_mut(&mut p.solid).set(id, f.next() == Some("1"));
            Arc::make_mut(&mut p.replaceable).set(id, f.next() == Some("1"));
            let class = f.next().unwrap_or("");
            Arc::make_mut(&mut p.liquid).set(id, class == "LiquidBlock");
            Arc::make_mut(&mut p.survive)[id] = Survive::of_class(class);
            Arc::make_mut(&mut p.edge)[id] = shape::Edge::of_class(class);
            Arc::make_mut(&mut p.fluid)[id] = match fluid {
                "1" => Fluid::Water,
                "2" => Fluid::Lava,
                _ => Fluid::None,
            };
        }
        // Течение — у состояний с уровнем больше нуля; без выгрузки жидкость
        // узнаём по имени блока.
        for (name, (src, flow)) in [
            ("minecraft:water", (Fluid::Water, Fluid::FlowingWater)),
            ("minecraft:lava", (Fluid::Lava, Fluid::FlowingLava)),
        ] {
            for s in p.states_of(name) {
                let level = p.prop(s, "level").unwrap_or("0");
                Arc::make_mut(&mut p.fluid)[s as usize] = if level == "0" { src } else { flow };
                Arc::make_mut(&mut p.liquid).set(s as usize, true);
            }
        }
        // `reports/light.csv`: шестой столбец — маска прочных граней,
        // седьмой — `isSolid`; для `sturdy` нужна именно маска сторон.
        let light = std::fs::read_to_string(data_dir.join("reports/light.csv")).unwrap_or_default();
        for (id, line) in light.lines().enumerate().take(n) {
            Arc::make_mut(&mut p.sturdy)[id] = line
                .split(',')
                .nth(5)
                .and_then(|m| m.trim().parse::<u8>().ok())
                .unwrap_or(0)
                & 63;
        }
        // `reports/shapes.csv`: коробки коллизии через `|` после трёх чисел.
        // `getBlockSupportShape` совпадает с коллизией, кроме листвы (пусто).
        let shapes =
            std::fs::read_to_string(data_dir.join("reports/shapes.csv")).unwrap_or_default();
        let leaves = p.tag("minecraft:leaves").unwrap_or_default();
        for (id, line) in shapes.lines().enumerate().take(n) {
            if leaves.get(id).copied().unwrap_or(false) {
                continue;
            }
            let boxes = line.splitn(4, ',').nth(3).unwrap_or("");
            // У верхней грани полная опора засчитана и там, где коллизия ниже:
            // песок душ, грязь, восьмой слой снега.
            let (mut down, mut up) = (false, p.sturdy[id] >> 1 & 1 != 0);
            for b in boxes.split('|') {
                let v: Vec<f64> = b.split(' ').filter_map(|x| x.parse().ok()).collect();
                let center = v.len() == 6
                    && v[0] <= 7.0 / 16.0
                    && v[2] <= 7.0 / 16.0
                    && v[3] >= 9.0 / 16.0
                    && v[5] >= 9.0 / 16.0;
                down |= center && v[1] <= 0.0;
                up |= center && v[4] >= 1.0;
            }
            Arc::make_mut(&mut p.center_down).set(id, down);
            Arc::make_mut(&mut p.center_up).set(id, up);
        }
        p.motion = p
            .tag("minecraft:blocks_motion_in_heightmap")
            .unwrap_or_default();
        p.motion_no_leaves = p
            .tag("minecraft:blocks_motion_in_heightmap_no_leaves")
            .unwrap_or_default();
        p.protected = p
            .tag("minecraft:features_cannot_replace")
            .unwrap_or_default();
        let mut tag = |name: &str| p.tag(name).unwrap_or_default();
        p.support = Support {
            vegetation: tag("minecraft:supports_vegetation"),
            dry: tag("minecraft:supports_dry_vegetation"),
            cane: tag("minecraft:supports_sugar_cane"),
            cane_adjacent: tag("minecraft:supports_sugar_cane_adjacently"),
            cactus: tag("minecraft:supports_cactus"),
            no_seagrass: tag("minecraft:cannot_support_seagrass"),
            no_snow: tag("minecraft:cannot_support_snow_layer"),
            snow: tag("minecraft:support_override_snow_layer"),
            lily_pad: tag("minecraft:supports_lily_pad"),
            small_dripleaf: tag("minecraft:supports_small_dripleaf"),
            big_dripleaf: tag("minecraft:supports_big_dripleaf"),
            soul_fire: tag("minecraft:soul_fire_base_blocks"),
            bamboo_podzol: tag("minecraft:beneath_bamboo_podzol_replaceable"),
            snowy: tag("minecraft:snow"),
            cocoa: tag("minecraft:supports_cocoa"),
            hanging_propagule: tag("minecraft:supports_hanging_mangrove_propagule"),
            own: HashMap::new(),
        };
        let own: Vec<(u32, String)> = p
            .block_names
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                p.by_block[*i]
                    .first()
                    .is_some_and(|&s| p.survive[s as usize] == Survive::OwnTag)
            })
            .map(|(i, name)| {
                (
                    i as u32,
                    match name.as_str() {
                        "minecraft:flowering_azalea" => "minecraft:supports_azalea".to_owned(),
                        "minecraft:bamboo_sapling" => "minecraft:supports_bamboo".to_owned(),
                        _ => name.replacen("minecraft:", "minecraft:supports_", 1),
                    },
                )
            })
            .collect();
        for (block, tag_name) in own {
            let t = p.tag(&tag_name).unwrap_or_default();
            p.support.own.insert(block, t);
        }
        let shapes =
            std::fs::read_to_string(data_dir.join("reports/shapes.csv")).unwrap_or_default();
        for (id, line) in shapes.lines().enumerate().take(n) {
            let shape = line.splitn(4, ',').nth(3).unwrap_or("").trim();
            Arc::make_mut(&mut p.full_cube).set(id, full_cube_shape(shape));
        }
        p
    }

    fn edge(&self, state: u32) -> shape::Edge {
        self.edge.get(state as usize).copied().unwrap_or_default()
    }

    /// `SnowyBlock.isSnowySetting`: тег `snow`.
    fn is_snow(&self, state: u32) -> bool {
        Self::flag(&self.support.snowy, state)
    }

    fn is_jungle_log(&self, state: u32) -> bool {
        Self::flag(&self.support.cocoa, state)
    }

    /// `isSolidRender`: сплошной непрозрачный куб.
    fn solid_render(&self, state: u32) -> bool {
        Self::flag(&self.solid, state) && (0..6).all(|face| self.sturdy(state, face))
    }

    fn is_full_cube(&self, state: u32) -> bool {
        self.full_cube.get(state as usize).copied().unwrap_or(false)
    }

    fn block_index(&self, state: u32) -> Option<u32> {
        self.block_of
            .get(state as usize)
            .copied()
            .filter(|id| *id != u32::MAX)
    }

    /// Имя блока по состоянию (`BlockState.getBlock` и его реестровый ключ).
    pub fn block_name(&self, state: u32) -> Option<&str> {
        let id = self.block_index(state)?;
        self.block_names.get(id as usize).map(String::as_str)
    }

    /// Блок-жидкость (`water` / `lava`), не затопленная ступень.
    fn is_liquid(&self, state: u32) -> bool {
        self.liquid.get(state as usize).copied().unwrap_or(false)
    }

    /// Значение свойства состояния.
    pub fn prop(&self, state: u32, key: &str) -> Option<&str> {
        self.props
            .get(state as usize)?
            .iter()
            .find(|(k, _)| self.strings[*k as usize] == key)
            .map(|(_, v)| self.strings[*v as usize].as_str())
    }

    /// То же состояние с другим значением свойства (`trySetValue`): без
    /// такого свойства — `None`.
    pub fn with_prop(&self, state: u32, key: &str, value: &str) -> Option<u32> {
        let props = self.props.get(state as usize)?;
        let k = props
            .iter()
            .position(|(k, _)| self.strings[*k as usize] == key)?;
        let block = *self.block_of.get(state as usize)?;
        if let Some(Some(layout)) = self.layouts.get(block as usize) {
            let (_, values, stride) = &layout[k];
            let new = values.iter().position(|v| v == value)? as u32;
            let old = values
                .iter()
                .position(|v| *v == self.strings[props[k].1 as usize])?
                as u32;
            return Some(state - old * stride + new * stride);
        }
        self.with_prop_scan(state, key, value)
    }

    /// `with_prop` перебором состояний блока: для раскладок не подряд.
    fn with_prop_scan(&self, state: u32, key: &str, value: &str) -> Option<u32> {
        let props = self.props.get(state as usize)?;
        props
            .iter()
            .find(|(k, _)| self.strings[*k as usize] == key)?;
        let list = self
            .by_block
            .get(*self.block_of.get(state as usize)? as usize)?;
        list.iter().copied().find(|&s| {
            let row = &self.props[s as usize];
            row.len() == props.len()
                && row.iter().zip(props.iter()).all(|(&(k, v), &(k0, v0))| {
                    k == k0
                        && if self.strings[k as usize] == key {
                            self.strings[v as usize] == value
                        } else {
                            v == v0
                        }
                })
        })
    }

    pub fn fluid(&self, state: u32) -> Fluid {
        self.fluid.get(state as usize).copied().unwrap_or_default()
    }

    fn flag(list: &StateSet, state: u32) -> bool {
        list.get(state as usize).copied().unwrap_or(false)
    }

    /// `isFaceSturdy(dir)`, `dir` в порядке `Direction`.
    /// `Block.canSupportCenter(level, pos, DOWN)`.
    pub fn supports_center_below(&self, state: u32) -> bool {
        self.center_down
            .get(state as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn sturdy(&self, state: u32, dir: usize) -> bool {
        self.sturdy
            .get(state as usize)
            .is_some_and(|m| m >> dir & 1 != 0)
    }

    fn same_block(&self, a: u32, b: u32) -> bool {
        self.block_of
            .get(a as usize)
            .is_some_and(|x| Some(x) == self.block_of.get(b as usize))
    }

    fn states_of(&self, block: &str) -> Vec<u32> {
        self.blocks
            .get(block)
            .map(|b| b.1.clone())
            .unwrap_or_default()
    }

    pub fn is_air(&self, state: u32) -> bool {
        self.air.get(state as usize).copied().unwrap_or(false)
    }

    /// `Biome.coldEnoughToSnow` (он же `!warmEnoughToRain`).
    pub fn cold_enough_to_snow(&self, biome: u32, pos: [i32; 3], sea_level: i32) -> bool {
        cold_enough_to_snow(&self.climate, biome, pos, sea_level)
    }

    /// `Biome.getPrecipitationAt(...) == SNOW`.
    pub fn snows(&self, biome: u32, pos: [i32; 3], sea_level: i32) -> bool {
        self.climate
            .get(biome as usize)
            .is_some_and(|c| c.precipitation)
            && self.cold_enough_to_snow(biome, pos, sea_level)
    }

    pub(crate) fn climate(&self) -> Arc<Vec<Climate>> {
        Arc::clone(&self.climate)
    }

    /// Учитывает ли карта высот `kind` это состояние.
    pub fn hits(&self, kind: Heightmap, state: u32) -> bool {
        match kind {
            Heightmap::WorldSurface | Heightmap::WorldSurfaceWg => !self.is_air(state),
            Heightmap::OceanFloor | Heightmap::OceanFloorWg => Self::flag(&self.motion, state),
            Heightmap::MotionBlocking => {
                Self::flag(&self.motion, state) || self.fluid(state) != Fluid::None
            }
            Heightmap::MotionBlockingNoLeaves => {
                Self::flag(&self.motion_no_leaves, state) || self.fluid(state) != Fluid::None
            }
        }
    }

    fn block(&self, name: &str) -> Result<u32, String> {
        self.blocks
            .get(name)
            .map(|b| b.0)
            .ok_or_else(|| format!("no block {name}"))
    }

    /// `BlockState` из JSON: строка-имя или `{Name, Properties}` поверх
    /// состояния по умолчанию.
    pub fn state(&self, v: &Value) -> Result<u32, String> {
        let (name, overrides) = match v {
            Value::String(s) => (s.as_str(), None),
            _ => (
                v["Name"]
                    .as_str()
                    .or_else(|| v["id"].as_str())
                    .ok_or("block state: no Name")?,
                v["Properties"]
                    .as_object()
                    .or_else(|| v["properties"].as_object()),
            ),
        };
        let base = *self
            .defaults
            .get(name)
            .ok_or_else(|| format!("no block {name}"))?;
        let Some(overrides) = overrides.filter(|o| !o.is_empty()) else {
            return Ok(base);
        };
        let base_row = &self.props[base as usize];
        self.blocks[name]
            .1
            .iter()
            .copied()
            .find(|&s| {
                let row = &self.props[s as usize];
                row.len() == base_row.len()
                    && row
                        .iter()
                        .zip(base_row.iter())
                        .all(|(&(ki, vi), &(bk, bv))| {
                            ki == bk
                                && match overrides
                                    .get(self.strings[ki as usize].as_str())
                                    .and_then(|x| x.as_str())
                                {
                                    Some(want) => self.strings[vi as usize] == want,
                                    None => self.strings[vi as usize] == self.strings[bv as usize],
                                }
                        })
            })
            .ok_or_else(|| format!("no state {v}"))
    }

    /// Тег блоков как маска по состояниям; вложенные теги разворачиваются.
    pub fn tag(&mut self, name: &str) -> Result<Arc<StateSet>, String> {
        if let Some(t) = self.tags.get(name) {
            return Ok(t.clone());
        }
        let mut blocks = HashSet::new();
        self.collect_tag(name, &mut blocks, &mut HashSet::new())?;
        let mask: StateSet = self.block_of.iter().map(|b| blocks.contains(b)).collect();
        let mask = Arc::new(mask);
        self.tags.insert(name.to_owned(), mask.clone());
        Ok(mask)
    }

    fn collect_tag(
        &self,
        name: &str,
        out: &mut HashSet<u32>,
        seen: &mut HashSet<String>,
    ) -> Result<(), String> {
        if !seen.insert(name.to_owned()) {
            return Ok(());
        }
        let path = name.strip_prefix("minecraft:").unwrap_or(name);
        if !crate::valid_path(path) {
            return Err(format!("tag {name}: invalid id"));
        }
        let file = self.tag_dir.join(format!("{path}.json"));
        let text = std::fs::read_to_string(&file).map_err(|e| format!("tag {name}: {e}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("tag {name}: {e}"))?;
        for e in v["values"].as_array().into_iter().flatten() {
            let (id, required) = match e {
                Value::String(s) => (s.as_str(), true),
                _ => (
                    e["id"].as_str().unwrap_or(""),
                    e["required"].as_bool().unwrap_or(true),
                ),
            };
            let res = if let Some(t) = id.strip_prefix('#') {
                self.collect_tag(t, out, seen)
            } else {
                self.block(id).map(|b| {
                    out.insert(b);
                })
            };
            if let Err(e) = res
                && required
            {
                return Err(e);
            }
        }
        Ok(())
    }
}

/// `RuleTest` замены руды.
#[derive(Clone, Debug)]
pub enum Rule {
    True,
    Tag(Arc<StateSet>),
    Block(u32),
    State(u32),
    RandomBlock(u32, f32),
    Height(i32, i32),
    AnyOf(Vec<Rule>),
    AllOf(Vec<Rule>),
    Not(Box<Rule>),
}

impl Rule {
    fn parse(v: &Value, palette: &mut Palette) -> Result<Self, String> {
        let list = |palette: &mut Palette| -> Result<Vec<Rule>, String> {
            v["rules"]
                .as_array()
                .ok_or("rule test: no rules")?
                .iter()
                .map(|r| Rule::parse(r, palette))
                .collect()
        };
        match v["predicate_type"].as_str().unwrap_or("") {
            "minecraft:always_true" => Ok(Self::True),
            "minecraft:tag_match" => Ok(Self::Tag(palette.tag(v["tag"].as_str().unwrap_or(""))?)),
            "minecraft:block_match" => Ok(Self::Block(
                palette.block(v["block"].as_str().unwrap_or(""))?,
            )),
            "minecraft:blockstate_match" => Ok(Self::State(palette.state(&v["block_state"])?)),
            "minecraft:random_block_match" => Ok(Self::RandomBlock(
                palette.block(v["block"].as_str().unwrap_or(""))?,
                v["probability"].as_f64().unwrap_or(0.0) as f32,
            )),
            "minecraft:height_match" => Ok(Self::Height(
                v["min_inclusive"].as_i64().unwrap_or(i64::from(i32::MIN)) as i32,
                v["max_inclusive"].as_i64().unwrap_or(i64::from(i32::MAX)) as i32,
            )),
            "minecraft:any_of" => Ok(Self::AnyOf(list(palette)?)),
            "minecraft:all_of" => Ok(Self::AllOf(list(palette)?)),
            "minecraft:not" => Ok(Self::Not(Box::new(Self::parse(&v["rule"], palette)?))),
            other => Err(format!("rule test {other} is not supported")),
        }
    }

    fn test(&self, state: u32, y: i32, palette: &Palette, r: &mut Worldgen) -> bool {
        match self {
            Self::True => true,
            Self::Tag(mask) => mask.get(state as usize).copied().unwrap_or(false),
            Self::Block(b) => palette.block_of.get(state as usize) == Some(b),
            Self::State(s) => state == *s,
            Self::RandomBlock(b, p) => {
                palette.block_of.get(state as usize) == Some(b) && r.next_float() < *p
            }
            Self::Height(min, max) => *min <= y && y <= *max,
            Self::AnyOf(list) => list.iter().any(|t| t.test(state, y, palette, r)),
            Self::AllOf(list) => list.iter().all(|t| t.test(state, y, palette, r)),
            Self::Not(t) => !t.test(state, y, palette, r),
        }
    }
}

/// `AbstractOreFeature`: цели замены, размер и шанс отказа у воздуха.
#[derive(Clone, Debug)]
pub struct Ore {
    targets: Vec<(Rule, u32)>,
    size: i32,
    discard: f32,
}

#[derive(Clone, Debug)]
enum Feature {
    Ore(Ore),
    ScatteredOre(Ore),
    /// `simple_block`: провайдер и `schedule_tick`.
    SimpleBlock(Provider, bool),
    /// `random_selector`: по очереди `nextFloat() < chance`, иначе по умолчанию.
    RandomSelector(Vec<(f32, Arc<Placed>)>, Arc<Placed>),
    /// `simple_random_selector`: одна из списка равновероятно.
    SimpleRandomSelector(Vec<Arc<Placed>>),
    /// `weighted_random_selector`: общий вес и (вес, фича).
    WeightedSelector(i32, Vec<(i32, Arc<Placed>)>),
    /// `block_column`: слои (высота, провайдер), направление, допустимые
    /// клетки и `prioritize_tip`.
    BlockColumn(Vec<(IntP, Provider)>, [i32; 3], Predicate, bool),
    /// `block_pile`: стог сена, тыквы, снега и льда в деревнях.
    BlockPile(Provider),
    VegetationPatch(Box<Patch>),
    /// `random_boolean_selector`: `nextBoolean()` — первая, иначе вторая.
    BooleanSelector(Arc<Placed>, Arc<Placed>),
    Tree(Arc<tree::Tree>),
    FallenTree(Arc<tree::Fallen>),
    HugeMushroom(Box<Mushroom>),
    Disk(Arc<misc::Disk>),
    Spring(Arc<misc::Spring>),
    Vines,
    Blob(Arc<misc::Blob>),
    BlueIce,
    Lake(Arc<misc::Lake>),
    MonsterRoom(Arc<misc::MonsterRoom>),
    Geode(Arc<misc::Geode>),
    RootSystem(Arc<misc::RootSystem>),
    Multiface(Arc<misc::Multiface>),
    Speleothem(Arc<misc::Speleothem>),
    LargeSpeleothem(Arc<misc::LargeSpeleothem>),
    SpeleothemCluster(Arc<misc::SpeleothemCluster>),
    Crevasse(Arc<misc::Crevasse>),
    /// `sequence`: фичи по порядку в одной точке.
    Sequence(Vec<Arc<Placed>>),
    /// `freeze_top_layer`: лёд и снег на поверхности холодных биомов.
    FreezeTopLayer,
    /// `underwater_magma`: магма под морским дном.
    UnderwaterMagma(Arc<misc::UnderwaterMagma>),
    /// `bamboo`: стебли бамбука; доля `probability` — саженцы на подзоле.
    Bamboo(f32),
    /// `spike`: ледяные шипы (`ice_spike`).
    IceSpike(Arc<misc::IceSpike>),
    /// `iceberg`: айсберг с синим или пакованным льдом.
    Iceberg(misc::Iceberg),
    /// `coral_tree`, `coral_claw`, `coral_mushroom`: коралл из одной фичи.
    CoralTree(String, Arc<Placed>),
    /// `overlay`: встроенные фичи поверх друг друга, каждая в своей точке.
    Overlay(Vec<Arc<Placed>>),
    /// `sculk_patch`: скалк в тёмных пещерах.
    SculkPatch(Arc<misc::SculkPatch>),
    /// `no_op`: ничего не ставит (`NoOpFeature`).
    NoOp,
    /// `void_start_platform`: квадрат 33×33 на `minY + 3` у нуля мира.
    VoidPlatform(u32, u32),
    /// `template`: взвешенный NBT-шаблон и случайный поворот.
    Template(Arc<template::TemplateFeature>),
    /// `fossil`: пара шаблонов, пустые углы и два списка процессоров.
    Fossil(Arc<template::Fossil>),
    /// `single_block_pillar`: базальтовый столб с шапкой.
    Pillar(Arc<nether::Pillar>),
    /// `delta_feature`: лужи базальтовых дельт.
    Delta(Arc<nether::Delta>),
    /// `stepped_column_cluster`: гроздь столбов базальта.
    ColumnCluster(Arc<nether::ColumnCluster>),
    /// `netherrack_replace_blobs`: пятна в незераке.
    ReplaceBlobs(Arc<nether::ReplaceBlobs>),
    /// `random_neighbor_spread`: светокамень, плакучие лианы.
    NeighborSpread(Arc<nether::NeighborSpread>),
    /// `huge_fungus`: огромные грибы Ада.
    HugeFungus(Arc<nether::HugeFungus>),
    /// `projected_random_patchy_square`: шапка базальтового столба.
    PatchySquare(Arc<nether::PatchySquare>),
    /// `end_island`: перевёрнутый конус камня Края.
    EndIsland(Arc<end::Blocks>),
    /// `end_platform`: обсидиановая площадка точки входа.
    EndPlatform(Arc<end::Blocks>),
    /// `end_gateway`: шлюз в бедроковой оправе.
    EndGateway(Arc<end::Blocks>, end::Gateway),
    /// `end_spike`: обсидиановые шипы вокруг главного острова.
    EndSpike(Arc<end::Blocks>, end::Spikes),
    /// `chorus_plant`: хорус на камне Края.
    Chorus(Arc<end::Blocks>),
}

pub mod end;
pub(crate) mod end_city;
mod fortress;
mod java_set;
pub(crate) mod mansion;
pub(crate) mod mineshaft;
pub(crate) mod monument;
mod nether;
pub(crate) mod ocean_ruin;
pub(crate) mod portal;
use java_set::JavaSet;
mod pyramid;
pub(crate) use pyramid::region_random;
mod shape;
pub(crate) use shape::settle;
mod shore;
pub(crate) mod stronghold;
pub(crate) mod structure;
mod template;
pub mod tiles;
mod treasure;
pub(crate) use template::{
    load_public, load_template_file, place_into, place_public, size_public, template_file_info,
};

fn full_cube_shape(shape: &str) -> bool {
    if shape.is_empty() || shape.contains('|') {
        return false;
    }
    let v: Vec<f64> = shape.split(' ').filter_map(|x| x.parse().ok()).collect();
    v.len() == 6
        && v[0].abs() < 1e-4
        && v[1].abs() < 1e-4
        && v[2].abs() < 1e-4
        && (v[3] - 1.0).abs() < 1e-4
        && (v[4] - 1.0).abs() < 1e-4
        && (v[5] - 1.0).abs() < 1e-4
}

mod misc;

/// `huge_red_mushroom` и `huge_brown_mushroom`.
#[derive(Clone, Debug)]
struct Mushroom {
    red: bool,
    cap: Provider,
    stem: Provider,
    radius: i32,
    on: Predicate,
    replaceable: Arc<StateSet>,
    leaves: Arc<StateSet>,
}

mod tree;

/// `VegetationPatchFeature` и его залитый водой вариант.
#[derive(Clone, Debug)]
struct Patch {
    replaceable: Arc<StateSet>,
    ground: Provider,
    vegetation: Arc<Placed>,
    /// Направление внутрь поверхности: вниз у пола, вверх у потолка.
    inwards: usize,
    depth: IntP,
    extra_bottom: f32,
    vertical_range: i32,
    vegetation_chance: f32,
    radius: IntP,
    extra_edge: f32,
    waterlogged: bool,
}

/// `PlacementModifier`.
#[derive(Clone, Debug)]
enum Modifier {
    Count(IntP),
    InSquare,
    Height(HeightP),
    Biome,
    Rarity(i32),
    Heightmap(Heightmap),
    Fixed(Vec<[i32; 3]>),
    /// `random_chance`.
    Chance(f32),
    /// `environment_scan`: шаг, цель, где можно идти, число шагов.
    Scan([i32; 3], Predicate, Predicate, i32),
    /// `noise_threshold_count`: уровень, ниже, выше.
    NoiseThreshold(f64, i32, i32),
    /// `noise_based_count`: отношение, масштаб, сдвиг.
    NoiseBased(i32, f64, f64),
    Offset(IntP, IntP, IntP),
    Filter(Predicate),
    /// `surface_water_depth_filter`.
    WaterDepth(i32),
    /// `surface_relative_threshold_filter`.
    Relative(Heightmap, i32, i32),
    /// `count_on_every_layer`: по `count` точек на каждый слой пола, пока
    /// хоть одна точка нашла свой слой.
    OnEveryLayer(IntP),
    /// `cuboid`: случайная точка в полом коробе (`CuboidPlacement`).
    Cuboid {
        /// `include_edges`, `include_interior` — какие клетки участвуют.
        edges: bool,
        interior: bool,
        xz: IntP,
        y: IntP,
    },
    /// `randomly_selected`: один модификатор из списка, `nextInt(len)`.
    RandomlySelected(Vec<Modifier>),
}

impl Modifier {
    fn parse(v: &Value, palette: &mut Palette, min_y: i32, height: i32) -> Result<Self, String> {
        let int = |k: &str, d: i64| v[k].as_i64().unwrap_or(d) as i32;
        match v["type"].as_str().unwrap_or("") {
            "minecraft:noise_threshold_count" => Ok(Self::NoiseThreshold(
                v["noise_level"].as_f64().unwrap_or(0.0),
                int("below_noise", 0),
                int("above_noise", 0),
            )),
            "minecraft:noise_based_count" => Ok(Self::NoiseBased(
                int("noise_to_count_ratio", 0),
                v["noise_factor"].as_f64().unwrap_or(1.0),
                v["noise_offset"].as_f64().unwrap_or(0.0),
            )),
            "minecraft:offset" => Ok(Self::Offset(
                IntP::parse(&v["x"])?,
                IntP::parse(&v["y"])?,
                IntP::parse(&v["z"])?,
            )),
            "minecraft:block_predicate_filter" => {
                Ok(Self::Filter(Predicate::parse(&v["predicate"], palette)?))
            }
            "minecraft:surface_water_depth_filter" => {
                Ok(Self::WaterDepth(int("max_water_depth", 0)))
            }
            "minecraft:surface_relative_threshold_filter" => Ok(Self::Relative(
                Heightmap::parse(v["heightmap"].as_str().unwrap_or(""))?,
                int("min_inclusive", i32::MIN as i64),
                int("max_inclusive", i32::MAX as i64),
            )),
            "minecraft:environment_scan" => {
                let d = v["direction_of_search"].as_str().unwrap_or("");
                let d = DIRECTION_NAMES
                    .iter()
                    .position(|n| *n == d)
                    .ok_or("environment_scan: direction")?;
                let allowed = match &v["allowed_search_condition"] {
                    Value::Null => Predicate::True,
                    a => Predicate::parse(a, palette)?,
                };
                Ok(Self::Scan(
                    DIRS[d],
                    Predicate::parse(&v["target_condition"], palette)?,
                    allowed,
                    int("max_steps", 0),
                ))
            }
            "minecraft:random_chance" => {
                Ok(Self::Chance(v["chance"].as_f64().unwrap_or(0.0) as f32))
            }
            "minecraft:count" => Ok(Self::Count(IntP::parse(&v["count"])?)),
            "minecraft:in_square" => Ok(Self::InSquare),
            "minecraft:height_range" => {
                Ok(Self::Height(HeightP::parse(&v["height"], min_y, height)?))
            }
            "minecraft:biome" => Ok(Self::Biome),
            "minecraft:rarity_filter" => Ok(Self::Rarity(v["chance"].as_i64().unwrap_or(1) as i32)),
            "minecraft:heightmap" => Ok(Self::Heightmap(Heightmap::parse(
                v["heightmap"].as_str().unwrap_or(""),
            )?)),
            "minecraft:fixed_placement" => Ok(Self::Fixed(
                v["positions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let p = p.as_array()?;
                        Some([
                            p.first()?.as_i64()? as i32,
                            p.get(1)?.as_i64()? as i32,
                            p.get(2)?.as_i64()? as i32,
                        ])
                    })
                    .collect(),
            )),
            "minecraft:count_on_every_layer" => Ok(Self::OnEveryLayer(IntP::parse(&v["count"])?)),
            "minecraft:cuboid" => Ok(Self::Cuboid {
                edges: v["include_edges"].as_bool().unwrap_or(true),
                interior: v["include_interior"].as_bool().unwrap_or(true),
                xz: IntP::parse(&v["xz_size"])?,
                y: IntP::parse(&v["y_size"])?,
            }),
            "minecraft:randomly_selected" => {
                let list = v["placements"]
                    .as_array()
                    .ok_or("randomly_selected: no placements")?;
                if list.is_empty() {
                    return Err("randomly_selected: empty".into());
                }
                Ok(Self::RandomlySelected(
                    list.iter()
                        .map(|m| Self::parse(m, palette, min_y, height))
                        .collect::<Result<_, _>>()?,
                ))
            }
            other => Err(format!("placement {other} is not supported")),
        }
    }
}

#[derive(Clone, Debug)]
struct Placed {
    feature: Feature,
    placement: Vec<Modifier>,
}

/// Все фичи оверворлда, разложенные по шагам декорации.
pub struct Features {
    /// Размещённые фичи по глобальному номеру: `steps[step][index]`;
    /// `None` — тип ещё не перенесён.
    steps: Vec<Vec<Option<Arc<Placed>>>>,
    /// Биом → по шагу номера его фич в [`Self::steps`].
    by_biome: HashMap<u32, Vec<Vec<u32>>>,
    /// Биом → все его фичи (`(шаг, номер)`) для фильтра `minecraft:biome`.
    has: HashMap<u32, HashSet<(u32, u32)>>,
    /// Фичи, которые не разобрались: имя и причина. Пустой список у полного
    /// набора; нужен, чтобы отчёт при старте называл дыры, а не только счёт.
    /// Имена фич по `steps[step][index]` — для профиля.
    names: Vec<Vec<String>>,
    failures: Vec<(String, String)>,
    pub palette: Palette,
    seed: i64,
    min_y: i32,
    /// Структуры измерения грузятся при первом обращении: их пулы и шаблоны
    /// занимают десятки мегабайт, а измерения без игроков в них не нуждаются.
    pub(crate) structures: Option<LazyStructures>,
    /// `keepJigsaws` у `JigsawBlockEntity.generate`: не заменять блоки-загадки
    /// их `final_state`.
    pub(crate) keep_jigsaws: bool,
}

/// Отложенная загрузка структур измерения.
pub(crate) struct LazyStructures {
    data_dir: std::path::PathBuf,
    palette: Palette,
    biome_order: Vec<String>,
    biome_ids: HashMap<String, u32>,
    min_y: i32,
    height: i32,
    loaded: std::sync::OnceLock<Result<Arc<structure::Structures>, String>>,
}

impl LazyStructures {
    fn new(
        data_dir: &Path,
        palette: Palette,
        biome_order: &[String],
        biome_ids: &HashMap<String, u32>,
        min_y: i32,
        height: i32,
    ) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            palette,
            biome_order: biome_order.to_vec(),
            biome_ids: biome_ids.clone(),
            min_y,
            height,
            loaded: std::sync::OnceLock::new(),
        }
    }

    fn build(&self) -> Result<Arc<structure::Structures>, String> {
        let data_dir = &self.data_dir;
        let read = |dir: &str, name: &str| -> Result<Value, String> {
            let path = crate::worldgen_file(data_dir, dir, name)
                .ok_or_else(|| format!("{dir} {name}: invalid id"))?;
            let bytes = std::fs::read(&path).map_err(|e| format!("{dir} {name}: {e}"))?;
            serde_json::from_slice(&bytes).map_err(|e| format!("{dir} {name}: {e}"))
        };
        let mut palette = self.palette.clone();
        structure::Structures::load(
            data_dir,
            &mut palette,
            &self.biome_order,
            &self.biome_ids,
            &read,
            self.min_y,
            self.height,
            false,
        )
        .map(Arc::new)
    }

    /// Загрузить (если ещё нет) и вернуть структуры.
    pub(crate) fn get(&self) -> Option<&Arc<structure::Structures>> {
        self.loaded.get_or_init(|| self.build()).as_ref().ok()
    }

    /// Только уже загруженные структуры, без запуска загрузки.
    pub(crate) fn loaded(&self) -> Option<&Arc<structure::Structures>> {
        self.loaded.get()?.as_ref().ok()
    }
}

/// Деревья из конфигурации для роста саженцев в уже загруженном мире.
/// Декорация и живой рост должны ставить одинаковые ствол, листву и корни.
pub struct RuntimeTrees {
    features: Features,
    trees: HashMap<String, Feature>,
    /// `TreeType.CHORUS_PLANT`: `ChorusFlowerBlock.generatePlant` без проверки почвы.
    chorus: Arc<end::Blocks>,
    /// Биом → цветы, которые в нём сажает костная мука.
    flowers: HashMap<String, Vec<String>>,
}

/// `BiomeGenerationSettings.getBoneMealFeatures`: фичи биома из тега
/// `can_spawn_from_bone_meal`. Все они лежат в размещениях прямо, без
/// вложенных выборов.
fn bone_meal_flowers(data_dir: &Path) -> HashMap<String, Vec<String>> {
    let read = |path: std::path::PathBuf| -> Option<Value> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    };
    let root = data_dir.join("data/minecraft");
    let Some(tag) = read(root.join("tags/worldgen/feature/can_spawn_from_bone_meal.json")) else {
        return HashMap::new();
    };
    let tagged: Vec<&str> = tag["values"]
        .as_array()
        .map(|v| v.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out = HashMap::new();
    for ns in crate::namespaces(data_dir) {
        let dir = data_dir.join("data").join(&ns).join("worldgen/biome");
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let name = format!("{ns}:{stem}");
            let Some(biome) = read(path) else { continue };
            let mut list = Vec::new();
            for id in biome["features"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(Value::as_str)
                // Чтение всех размещений мира ради восьми цветов ни к чему.
                .filter(|id| id.contains("flower"))
            {
                let placed = crate::worldgen_file(data_dir, "placed_feature", id).and_then(read);
                if let Some(feature) = placed.as_ref().and_then(|p| p["feature"].as_str())
                    && tagged.contains(&feature)
                {
                    list.push(feature.trim_start_matches("minecraft:").to_owned());
                }
            }
            if !list.is_empty() {
                out.insert(name, list);
            }
        }
    }
    out
}

impl RuntimeTrees {
    pub fn load(
        data_dir: &Path,
        states: &States,
        default: &dyn Fn(&str) -> Option<u32>,
        min_y: i32,
        height: i32,
    ) -> Result<Self, String> {
        Self::load_with_palette(
            data_dir,
            Palette::new(data_dir, states, default),
            min_y,
            height,
        )
    }

    pub fn load_with_palette(
        data_dir: &Path,
        mut palette: Palette,
        min_y: i32,
        height: i32,
    ) -> Result<Self, String> {
        let read = |dir: &str, name: &str| -> Result<Value, String> {
            let path = crate::worldgen_file(data_dir, dir, name)
                .ok_or_else(|| format!("{dir} {name}: invalid id"))?;
            let bytes = std::fs::read(path).map_err(|e| format!("{dir} {name}: {e}"))?;
            serde_json::from_slice(&bytes).map_err(|e| format!("{dir} {name}: {e}"))
        };
        const NAMES: &[&str] = &[
            "oak",
            "fancy_oak",
            "spruce",
            "pine",
            "mega_spruce",
            "mega_pine",
            "birch",
            "jungle_tree",
            "mega_jungle_tree",
            "acacia",
            "dark_oak",
            "cherry",
            "pale_oak_bonemeal",
            "mangrove",
            "tall_mangrove",
            "red_poplar",
            "orange_poplar",
            "yellow_poplar",
            "oak_bees_005",
            "fancy_oak_bees_005",
            "birch_bees_005",
            "cherry_bees_005",
            "jungle_tree_no_vine",
            "azalea_tree",
        ];
        // Что ещё выращивает костная мука.
        const MEAL: &[&str] = &[
            "grass",
            "moss_patch_bonemeal",
            "pale_moss_patch_bonemeal",
            "nylium_bonemeal",
            "huge_brown_mushroom",
            "huge_red_mushroom",
            "crimson_fungus_planted",
            "warped_fungus_planted",
        ];
        // Остальные `TreeType` для `generateTree` плагинов.
        const API: &[&str] = &[
            "swamp_oak",
            "super_birch_bees_0002",
            "jungle_bush",
            "pale_oak",
            "pale_oak_creaking",
            "crimson_fungus",
            "warped_fungus",
        ];
        let flowers = bone_meal_flowers(data_dir);
        let chorus = end::Blocks::load(&mut palette)?;
        let mut trees = HashMap::new();
        for &name in NAMES {
            let value = read("feature", name)?;
            let feature = parse_feature(&value, &read, &mut palette, min_y, height, data_dir)?;
            if !matches!(feature, Feature::Tree(_)) {
                return Err(format!("feature {name} is not a tree"));
            }
            trees.insert(name.to_owned(), feature);
        }
        for name in MEAL
            .iter()
            .chain(API)
            .copied()
            .chain(flowers.values().flatten().map(String::as_str))
        {
            if !trees.contains_key(name) {
                let value = read("feature", name)?;
                let feature = parse_feature(&value, &read, &mut palette, min_y, height, data_dir)?;
                trees.insert(name.to_owned(), feature);
            }
        }
        Ok(Self {
            features: Features {
                steps: Vec::new(),
                by_biome: HashMap::new(),
                has: HashMap::new(),
                failures: Vec::new(),
                names: Vec::new(),
                palette,
                seed: 0,
                min_y,
                structures: None,
                keep_jigsaws: false,
            },
            trees,
            chorus,
            flowers,
        })
    }

    /// Дерево по имени; `None` — такого среди загруженных нет.
    pub fn try_place(
        &self,
        name: &str,
        level: &mut dyn Level,
        origin: [i32; 3],
        seed: i64,
    ) -> Option<bool> {
        if name == "chorus_plant" {
            let (pal, r) = (&self.features.palette, &mut Worldgen::new(seed));
            end::grow_chorus(pal, &self.chorus, level, r, origin);
            return Some(true);
        }
        self.trees
            .contains_key(name)
            .then(|| self.place(name, level, origin, seed))
    }

    pub fn place(&self, name: &str, level: &mut dyn Level, origin: [i32; 3], seed: i64) -> bool {
        self.trees.get(name).is_some_and(|f| {
            self.features
                .feature(level, f, &mut Worldgen::new(seed), origin)
        })
    }

    /// Цветы биома для костной муки: имена для [`Self::place`].
    pub fn flowers(&self, biome: &str) -> &[String] {
        self.flowers.get(biome).map_or(&[], Vec::as_slice)
    }
}

/// Число шагов `GenerationStep.Decoration`.
const DECORATION_STEPS: usize = 11;

impl Features {
    /// `biome_order` — биомы источника в порядке `possibleBiomes()`;
    /// `biome_ids` — их сетевые ID.
    pub fn load(
        data_dir: &Path,
        mut palette: Palette,
        biome_order: &[String],
        biome_ids: &HashMap<String, u32>,
        seed: i64,
        min_y: i32,
        height: i32,
    ) -> Result<Self, String> {
        palette.world_seed = seed;
        let read = |dir: &str, name: &str| -> Result<Value, String> {
            let path = crate::worldgen_file(data_dir, dir, name)
                .ok_or_else(|| format!("{dir} {name}: invalid id"))?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{dir} {name}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{dir} {name}: {e}"))
        };
        // Списки фич биомов в порядке источника.
        let mut sources: Vec<(u32, Vec<Vec<String>>)> = Vec::new();
        for name in biome_order {
            let Some(&id) = biome_ids.get(name) else {
                continue;
            };
            let biome = read("biome", name)?;
            let i = id as usize;
            let climate = Arc::make_mut(&mut palette.climate);
            if climate.len() <= i {
                climate.resize(
                    i + 1,
                    Climate {
                        temperature: 2.0,
                        frozen: false,
                        precipitation: false,
                    },
                );
            }
            climate[i] = Climate {
                temperature: biome["temperature"].as_f64().unwrap_or(0.5) as f32,
                frozen: biome["temperature_modifier"].as_str() == Some("frozen"),
                precipitation: biome["has_precipitation"].as_bool().unwrap_or(false),
            };
            let steps = biome["features"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|step| match step {
                    Value::String(one) => vec![one.clone()],
                    _ => step
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect(),
                })
                .collect();
            sources.push((id, steps));
        }
        let order = sort_features(sources.iter().map(|(_, s)| s.as_slice()));
        let mut steps: Vec<Vec<Option<Arc<Placed>>>> = Vec::new();
        let mut global: HashMap<(usize, &str), u32> = HashMap::new();
        let mut failures: Vec<(String, String)> = Vec::new();
        for (step, names) in order.iter().enumerate() {
            let mut list = Vec::with_capacity(names.len());
            for (i, name) in names.iter().enumerate() {
                global.insert((step, name.as_str()), i as u32);
                let placed = read("placed_feature", name)
                    .and_then(|v| parse_placed(&v, &read, &mut palette, min_y, height, data_dir));
                if let Err(e) = &placed {
                    // `CHUNKWAKE_FEATURE_ERRORS=1` — те же причины в stderr.
                    if std::env::var_os("CHUNKWAKE_FEATURE_ERRORS").is_some() {
                        eprintln!("{name}: {e}");
                    }
                    failures.push((name.clone(), e.clone()));
                }
                // `CHUNKWAKE_ONLY_FEATURES=a,b` — только эти фичи (для сверки).
                let placed = match std::env::var("CHUNKWAKE_ONLY_FEATURES") {
                    Ok(only) if !only.split(',').any(|n| name.ends_with(n)) => Err(String::new()),
                    _ => placed,
                };
                list.push(placed.ok().map(Arc::new));
            }
            steps.push(list);
        }
        let mut by_biome = HashMap::new();
        let mut has: HashMap<u32, HashSet<(u32, u32)>> = HashMap::new();
        for (id, biome_steps) in &sources {
            let mut per = Vec::new();
            for (step, names) in biome_steps.iter().enumerate() {
                let idx: Vec<u32> = names
                    .iter()
                    .filter_map(|n| global.get(&(step, n.as_str())).copied())
                    .collect();
                has.entry(*id)
                    .or_default()
                    .extend(idx.iter().map(|&i| (step as u32, i)));
                per.push(idx);
            }
            by_biome.insert(*id, per);
        }
        let structures = LazyStructures::new(
            data_dir,
            palette.clone(),
            biome_order,
            biome_ids,
            min_y,
            height,
        );
        Ok(Self {
            steps,
            by_biome,
            has,
            failures,
            names: order.clone(),
            palette,
            seed,
            min_y,
            structures: Some(structures),
            keep_jigsaws: false,
        })
    }

    /// Структуры измерения, при необходимости загружая их.
    pub(crate) fn structures(&self) -> Option<&structure::Structures> {
        self.structures.as_ref()?.get().map(Arc::as_ref)
    }

    /// Только уже загруженные структуры (для статистики без загрузки).
    pub(crate) fn structures_loaded(&self) -> Option<&structure::Structures> {
        self.structures.as_ref()?.loaded().map(Arc::as_ref)
    }

    /// Фичи, которые не разобрались: имя и причина.
    pub fn failures(&self) -> &[(String, String)] {
        &self.failures
    }

    /// Сколько фич каждого шага перенесено — для отчёта при старте.
    pub fn coverage(&self) -> (usize, usize) {
        let all = self.steps.iter().map(Vec::len).sum();
        let done = self.steps.iter().flatten().filter(|p| p.is_some()).count();
        (done, all)
    }

    /// `applyBiomeDecoration` чанка `(cx, cz)`; `biomes` — биомы, что есть
    /// в секциях региона 3×3.
    pub(crate) fn decorate(
        &self,
        level: &mut dyn Level,
        cx: i32,
        cz: i32,
        biomes: &HashSet<u32>,
        columns: Option<&dyn structure::Columns>,
    ) {
        let (ox, oz) = (cx * 16, cz * 16);
        let mut r = Worldgen::new(0);
        let seed = r.set_decoration_seed(self.seed, ox, oz);
        // `CHUNKWAKE_PROF=1` — время по шагам декорации в stderr.
        let prof = crate::prof();
        // `CHUNKWAKE_FEATURE_TRACE=1` — какой индекс и сид у фичи.
        let trace = crate::feature_trace();
        if trace {
            eprintln!("D {cx} {cz}");
        }
        for step in 0..self.steps.len().min(DECORATION_STEPS) {
            // Куски структур шага пишутся до его фич (крепость Ада — шаг 7,
            // `underground_decoration`). У каждой структуры свой `setFeatureSeed`.
            let structures = columns.and_then(|_| self.structures());
            if let (Some(structures), Some(columns)) = (structures, columns) {
                structures.place(self, level, cx, cz, columns, &mut r, seed, step as i32);
            }
            let t_step = prof.then(Instant::now);
            let mut wanted: Vec<u32> = biomes
                .iter()
                .filter_map(|b| self.by_biome.get(b)?.get(step))
                .flatten()
                .copied()
                .collect();
            wanted.sort_unstable();
            wanted.dedup();
            for index in wanted {
                let Some(placed) = &self.steps[step][index as usize] else {
                    continue;
                };
                if trace {
                    eprintln!("F {step} {index} {}", self.names[step][index as usize]);
                }
                r.set_feature_seed(seed, index as i32, step as i32);
                let key = Some((step as u32, index));
                let t_feature = prof.then(Instant::now);
                self.place(level, placed, key, &mut r, [ox, self.min_y, oz]);
                if let Some(t) = t_feature {
                    let us = t.elapsed().as_micros();
                    if us > 300 {
                        eprintln!("    feature {}: {us} мкс", self.names[step][index as usize]);
                    }
                }
            }
            if let Some(t) = t_step {
                let us = t.elapsed().as_micros();
                if us > 500 {
                    eprintln!("  step {step}: {us} мкс");
                }
            }
        }
    }

    /// `PlacedFeature.place` с ответом «поставлено ли»: успех хоть одной
    /// точки. Честный ответ дают дерево, `sculk_patch`, `simple_block`,
    /// `sequence`, `overlay` и выборщики; остальные фичи считаются успехом.
    fn place_ok(
        &self,
        level: &mut dyn Level,
        placed: &Placed,
        r: &mut Worldgen,
        origin: [i32; 3],
    ) -> bool {
        self.place(level, placed, None, r, origin)
    }

    /// Уже размещённая фича в готовой точке — без повторных модификаторов.
    /// Нужна вложенным фичам (`coral_tree`), где точка вычислена внешней фичей.
    fn place_feature_at(
        &self,
        level: &mut dyn Level,
        placed: &Placed,
        r: &mut Worldgen,
        pos: [i32; 3],
    ) {
        self.place(level, placed, None, r, pos);
    }

    /// `FeaturePlacer.placeWithBiomeCheck`: модификаторы в глубину, по порядку.
    fn place(
        &self,
        level: &mut dyn Level,
        placed: &Placed,
        key: Option<(u32, u32)>,
        r: &mut Worldgen,
        origin: [i32; 3],
    ) -> bool {
        self.modify(level, placed, key, r, origin, 0)
    }

    /// `CountOnEveryLayerPlacement.findOnGroundYPosition`: `layer`-й сверху
    /// пол (непустой блок под пустым, не бедрок); пустые — воздух, вода, лава.
    fn layer_floor(&self, level: &dyn Level, x: i32, top: i32, z: i32, layer: i32) -> Option<i32> {
        let pal = &self.palette;
        let empty = |s: u32| pal.is_air(s) || pal.is_liquid(s);
        let mut current = level.get(x, top, z);
        let mut seen = 0;
        for y in (level.min_y() + 1..=top).rev() {
            let below = level.get(x, y - 1, z);
            if !empty(below) && empty(current) && pal.block_name(below) != Some("minecraft:bedrock")
            {
                if seen == layer {
                    return Some(y);
                }
                seen += 1;
            }
            current = below;
        }
        None
    }

    fn modify(
        &self,
        level: &mut dyn Level,
        placed: &Placed,
        key: Option<(u32, u32)>,
        r: &mut Worldgen,
        pos: [i32; 3],
        at: usize,
    ) -> bool {
        let Some(m) = placed.placement.get(at) else {
            return self.feature(level, &placed.feature, r, pos);
        };
        let next = at + 1;
        let [x, y, z] = pos;
        let mut ok = false;
        match m {
            Modifier::Count(n) => {
                let n = n.sample(r);
                // Все копии в стеке до развёртывания: счёт бросается один раз.
                for _ in 0..n {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::InSquare => {
                let nx = r.next_int_bound(16) + x;
                let nz = r.next_int_bound(16) + z;
                ok |= self.modify(level, placed, key, r, [nx, y, nz], next);
            }
            Modifier::Height(h) => {
                let ny = h.sample(r);
                ok |= self.modify(level, placed, key, r, [x, ny, z], next);
            }
            Modifier::Biome => {
                let b = level.biome(x, y, z);
                if key.is_some_and(|key| self.has.get(&b).is_some_and(|s| s.contains(&key))) {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::Rarity(chance) => {
                if r.next_float() < 1.0 / *chance as f32 {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::Heightmap(kind) => {
                let ny = level.surface(*kind, x, z);
                if ny > level.min_y() {
                    ok |= self.modify(level, placed, key, r, [x, ny, z], next);
                }
            }
            Modifier::Scan(dir, target, allowed, steps) => {
                let pal = &self.palette;
                if !allowed.test(&*level, pal, pos) {
                    return ok;
                }
                let (lo, hi) = (level.min_y(), level.min_y() + level.height());
                let mut at = pos;
                for _ in 0..*steps {
                    if target.test(&*level, pal, at) {
                        ok |= self.modify(level, placed, key, r, at, next);
                        return ok;
                    }
                    at = add(at, *dir);
                    if at[1] < lo || at[1] >= hi {
                        return ok;
                    }
                    if !allowed.test(&*level, pal, at) {
                        break;
                    }
                }
                if target.test(&*level, pal, at) {
                    ok |= self.modify(level, placed, key, r, at, next);
                }
            }
            Modifier::Chance(chance) => {
                if r.next_float() < *chance {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::NoiseThreshold(level_at, below, above) => {
                let noise = biome_info_noise().get(x as f64 / 200.0, z as f64 / 200.0);
                let n = if (noise as f64) < *level_at {
                    *below
                } else {
                    *above
                };
                for _ in 0..n {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::NoiseBased(ratio, factor, offset) => {
                let noise = biome_info_noise().get(x as f64 / factor, z as f64 / factor);
                let n = ((noise as f64 + offset) * *ratio as f64).ceil() as i32;
                for _ in 0..n {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::OnEveryLayer(count) => {
                // `CountOnEveryLayerPlacement`: счёт бросается заново на каждой
                // итерации (`i < count.sample(random)`). `FeaturePlacer` сначала
                // собирает все точки модификатора, потом обходит их по порядку.
                let mut out = Vec::new();
                let mut layer = 0;
                loop {
                    let mut found = false;
                    let mut i = 0;
                    while i < count.sample(r) {
                        let nx = r.next_int_bound(16) + x;
                        let nz = r.next_int_bound(16) + z;
                        let top = level.surface(Heightmap::MotionBlocking, nx, nz);
                        if let Some(ny) = self.layer_floor(&*level, nx, top, nz, layer) {
                            out.push([nx, ny, nz]);
                            found = true;
                        }
                        i += 1;
                    }
                    if !found {
                        break;
                    }
                    layer += 1;
                }
                for p in out {
                    ok |= self.modify(level, placed, key, r, p, next);
                }
            }
            Modifier::Cuboid {
                edges,
                interior,
                xz,
                y: ysize,
            } => {
                // `CuboidPlacement`: точка на полом коробе вокруг центра.
                let sx = xz.sample(r).max(1);
                let sy = ysize.sample(r).max(1);
                let (hx, hy) = (sx / 2, sy / 2);
                let mut chosen = [x, y, z];
                // Грани короба и его нутро; флаги говорят, что включать.
                for _ in 0..16 {
                    let dx = r.next_int_bound(sx + 1) - hx;
                    let dz = r.next_int_bound(sx + 1) - hx;
                    let dy = r.next_int_bound(sy + 1) - hy;
                    let on_edge = dx.abs() == hx || dz.abs() == hx || dy.abs() == hy;
                    if (*edges && on_edge) || (*interior && !on_edge) {
                        chosen = [x + dx, y + dy, z + dz];
                        break;
                    }
                }
                ok |= self.modify(level, placed, key, r, chosen, next);
            }
            Modifier::Offset(dx, dy, dz) => {
                let (a, b) = (dx.sample(r), dy.sample(r));
                let c = dz.sample(r);
                ok |= self.modify(level, placed, key, r, [x + a, y + b, z + c], next);
            }
            Modifier::Filter(p) => {
                if p.test(&*level, &self.palette, pos) {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::WaterDepth(max) => {
                let floor = level.surface(Heightmap::OceanFloor, x, z);
                let top = level.surface(Heightmap::WorldSurface, x, z);
                if top - floor <= *max {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::Relative(kind, min, max) => {
                let h = level.surface(*kind, x, z) as i64;
                if h + *min as i64 <= y as i64 && y as i64 <= h + *max as i64 {
                    ok |= self.modify(level, placed, key, r, pos, next);
                }
            }
            Modifier::Fixed(list) => {
                for p in list {
                    // Только точки внутри этого чанка (`FixedPlacement`).
                    if p[0] >> 4 == x >> 4 && p[2] >> 4 == z >> 4 {
                        ok |= self.modify(level, placed, key, r, *p, next);
                    }
                }
            }
            Modifier::RandomlySelected(list) => {
                let i = r.next_int_bound(list.len() as i32) as usize;
                let mut placement = Vec::with_capacity(1 + placed.placement.len() - next);
                placement.push(list[i].clone());
                placement.extend_from_slice(&placed.placement[next..]);
                let tmp = Placed {
                    feature: placed.feature.clone(),
                    placement,
                };
                ok |= self.modify(level, &tmp, key, r, pos, 0);
            }
        }
        ok
    }

    /// `ConfiguredFeature.place`: ответ фичи там, где он влияет на ход
    /// генерации (`SequenceFeature` останавливается на первом отказе).
    fn feature(&self, level: &mut dyn Level, f: &Feature, r: &mut Worldgen, pos: [i32; 3]) -> bool {
        if crate::feature_trace() {
            let kind = format!("{f:?}");
            let kind = kind.split(['(', ' ', '{']).next().unwrap_or("");
            let [x, y, z] = pos;
            eprintln!("P {x} {y} {z} {:x} {kind}", r.state_low());
        }
        match f {
            Feature::Tree(t) => t.place(self, level, r, pos),
            Feature::SculkPatch(s) => s.place(self, level, r, pos),
            Feature::Ore(ore) => self.ore(level, ore, r, pos),
            Feature::SimpleBlock(p, tick) => self.simple_block(level, p, *tick, r, pos),
            Feature::Sequence(list) => list.iter().all(|p| self.place(level, p, None, r, pos)),
            Feature::Overlay(list) => {
                let mut any = false;
                for p in list {
                    any |= self.place(level, p, None, r, pos);
                }
                any
            }
            Feature::RandomSelector(list, default) => {
                for (chance, placed) in list {
                    if r.next_float() < *chance {
                        return self.place(level, placed, None, r, pos);
                    }
                }
                self.place(level, default, None, r, pos)
            }
            Feature::WeightedSelector(total, list) => {
                if *total <= 0 {
                    return false;
                }
                let mut i = r.next_int_bound(*total);
                for (w, placed) in list {
                    if i < *w {
                        return self.place(level, placed, None, r, pos);
                    }
                    i -= w;
                }
                false
            }
            Feature::BooleanSelector(yes, no) => {
                let f = if r.next_bool() { yes } else { no };
                self.place(level, f, None, r, pos)
            }
            _ => {
                self.feature_rest(level, f, r, pos);
                true
            }
        }
    }

    fn feature_rest(&self, level: &mut dyn Level, f: &Feature, r: &mut Worldgen, pos: [i32; 3]) {
        match f {
            Feature::ScatteredOre(ore) => self.scattered_ore(level, ore, r, pos),
            // Ответ этих фич нужен ходу генерации — их ставит `feature`.
            Feature::SimpleBlock(..)
            | Feature::Ore(..)
            | Feature::RandomSelector(..)
            | Feature::WeightedSelector(..)
            | Feature::BooleanSelector(..)
            | Feature::Tree(_)
            | Feature::Sequence(_)
            | Feature::Overlay(_)
            | Feature::SculkPatch(_) => unreachable!("фича с ответом в feature_rest"),
            Feature::BlockPile(p) => self.block_pile(level, p, r, pos),
            Feature::VegetationPatch(patch) => self.vegetation_patch(level, patch, r, pos),
            Feature::FallenTree(t) => t.place(self, level, r, pos),
            Feature::HugeMushroom(m) => self.huge_mushroom(level, m, r, pos),
            Feature::Disk(d) => d.place(self, level, r, pos),
            Feature::Spring(s) => s.place(self, level, pos),
            Feature::Vines => misc::vines(self, level, pos),
            Feature::Blob(b) => b.place(self, level, r, pos),
            Feature::BlueIce => misc::blue_ice(self, level, r, pos),
            Feature::Lake(l) => l.place(self, level, r, pos),
            Feature::MonsterRoom(m) => m.place(self, level, r, pos),
            Feature::Geode(g) => g.place(self, level, r, pos),
            Feature::RootSystem(s) => s.place(self, level, r, pos),
            Feature::FreezeTopLayer => misc::freeze_top_layer(self, level, pos),
            Feature::UnderwaterMagma(m) => m.place(self, level, r, pos),
            Feature::Bamboo(chance) => misc::bamboo(self, level, r, pos, *chance),
            Feature::IceSpike(s) => s.place(self, level, r, pos),
            Feature::Iceberg(i) => {
                // `CHUNKWAKE_ICE_TRACE=1` — какой айсберг и где: по имени
                // состояния видно, `packed` это или `blue`.
                if crate::ice_trace() {
                    eprintln!("iceberg {} at {pos:?}", i.state_name());
                }
                i.place(self, level, r, pos)
            }
            Feature::CoralTree(kind, inner) => misc::coral(self, level, r, pos, kind, inner),
            Feature::NoOp => {}
            Feature::VoidPlatform(stone, cobble) => {
                place_void_platform(level, pos, *stone, *cobble);
            }
            Feature::Multiface(m) => m.place(self, level, r, pos),
            Feature::Speleothem(s) => s.place(self, level, r, pos),
            Feature::LargeSpeleothem(d) => d.place(self, level, r, pos),
            Feature::Crevasse(c) => c.place(self, level, r, pos),
            Feature::SpeleothemCluster(s) => s.place(self, level, r, pos),
            Feature::BlockColumn(layers, dir, allowed, tip) => {
                self.block_column(level, layers, *dir, allowed, *tip, r, pos)
            }
            Feature::SimpleRandomSelector(list) => {
                let i = r.next_int_bound(list.len() as i32) as usize;
                self.place(level, &list[i], None, r, pos);
            }
            Feature::Template(t) => t.place(&self.palette, level, r, pos),
            Feature::Fossil(f) => f.place(&self.palette, level, r, pos),
            Feature::Pillar(p) => p.place(self, level, r, pos),
            Feature::Delta(d) => d.place(self, level, r, pos),
            Feature::ColumnCluster(c) => c.place(self, level, r, pos),
            Feature::ReplaceBlobs(b) => b.place(self, level, r, pos),
            Feature::NeighborSpread(n) => n.place(self, level, r, pos),
            Feature::HugeFungus(g) => g.place(self, level, r, pos),
            Feature::PatchySquare(p) => p.place(self, level, r, pos),
            Feature::EndIsland(b) => end::island(b, level, r, pos),
            Feature::EndPlatform(b) => end::platform(b, &self.palette, level, pos),
            Feature::EndGateway(b, g) => g.place(b, level, pos),
            Feature::EndSpike(b, s) => s.place(self, b, level, r, pos),
            Feature::Chorus(b) => end::chorus(&self.palette, b, level, r, pos),
        }
    }

    /// `VegetationPatchFeature.place`; множества точек обходятся в порядке
    /// `HashSet` Java.
    fn vegetation_patch(
        &self,
        level: &mut dyn Level,
        p: &Patch,
        r: &mut Worldgen,
        origin: [i32; 3],
    ) {
        let pal = &self.palette;
        let xr = p.radius.sample(r) + 1;
        let zr = p.radius.sample(r) + 1;
        let inwards = DIRS[p.inwards];
        let outwards = DIRS[p.inwards ^ 1];
        let mut surface = Vec::new();
        for dx in -xr..=xr {
            let x_edge = dx == -xr || dx == xr;
            for dz in -zr..=zr {
                let z_edge = dz == -zr || dz == zr;
                let corner = x_edge && z_edge;
                let edge = (x_edge || z_edge) && !corner;
                if corner || (edge && (p.extra_edge == 0.0 || r.next_float() > p.extra_edge)) {
                    continue;
                }
                let mut pos = add(origin, [dx, 0, dz]);
                let mut i = 0;
                while i < p.vertical_range && pal.is_air(level.get(pos[0], pos[1], pos[2])) {
                    pos = add(pos, inwards);
                    i += 1;
                }
                let mut i = 0;
                while i < p.vertical_range && !pal.is_air(level.get(pos[0], pos[1], pos[2])) {
                    pos = add(pos, outwards);
                    i += 1;
                }
                let mut below = add(pos, inwards);
                let below_state = level.get(below[0], below[1], below[2]);
                if !pal.is_air(level.get(pos[0], pos[1], pos[2]))
                    || !pal.sturdy(below_state, p.inwards ^ 1)
                {
                    continue;
                }
                let depth = p.depth.sample(r)
                    + i32::from(p.extra_bottom > 0.0 && r.next_float() < p.extra_bottom);
                let ground = below;
                // `placeGround`.
                let mut placed = true;
                for i in 0..depth {
                    let Some(state) = p.ground.get(&*level, pal, r, below) else {
                        continue;
                    };
                    let current = level.get(below[0], below[1], below[2]);
                    if pal.same_block(state, current) {
                        continue;
                    }
                    if !Palette::flag(&p.replaceable, current) {
                        placed = i != 0;
                        break;
                    }
                    if level.can_write(below[0], below[2]) {
                        level.set(below[0], below[1], below[2], state);
                    }
                    below = add(below, inwards);
                }
                if placed {
                    surface.push(ground);
                }
            }
        }
        let mut surface: Vec<[i32; 3]> = JavaSet::from_iter(surface).iter().copied().collect();
        if p.waterlogged {
            let exposed = |level: &dyn Level, at: [i32; 3]| {
                [2usize, 5, 3, 4, 0].iter().any(|&d| {
                    let [x, y, z] = add(at, DIRS[d]);
                    !pal.sturdy(level.get(x, y, z), d ^ 1)
                })
            };
            surface = JavaSet::from_iter(surface.into_iter().filter(|&at| !exposed(&*level, at)))
                .iter()
                .copied()
                .collect();
            let water = pal.defaults.get("minecraft:water").copied().unwrap_or(0);
            for &[x, y, z] in &surface {
                if level.can_write(x, z) {
                    level.set(x, y, z, water);
                }
            }
        }
        for at in surface {
            if p.vegetation_chance > 0.0 && r.next_float() < p.vegetation_chance {
                if p.waterlogged {
                    self.place(level, &p.vegetation, None, r, at);
                    let s = level.get(at[0], at[1], at[2]);
                    if pal.prop(s, "waterlogged") == Some("false")
                        && let Some(wet) = pal.with_prop(s, "waterlogged", "true")
                        && level.can_write(at[0], at[2])
                    {
                        level.set(at[0], at[1], at[2], wet);
                    }
                } else {
                    self.place(level, &p.vegetation, None, r, add(at, outwards));
                }
            }
        }
    }

    /// `AbstractHugeMushroomFeature.place`.
    fn huge_mushroom(&self, level: &mut dyn Level, m: &Mushroom, r: &mut Worldgen, o: [i32; 3]) {
        let pal = &self.palette;
        let mut h = r.next_int_bound(3) + 4;
        if r.next_int_bound(12) == 0 {
            h *= 2;
        }
        let top = level.min_y() + level.height() - 1;
        if o[1] < level.min_y() + 1
            || o[1] + h + 1 > top
            || !m.on.test(&*level, pal, add(o, [0, -1, 0]))
        {
            return;
        }
        for dy in 0..=h {
            // У красного радиус берётся с высотой -1 — проверяется только ствол.
            let radius = if m.red || dy <= 3 { 0 } else { m.radius };
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let s = level.get(o[0] + dx, o[1] + dy, o[2] + dz);
                    if !pal.is_air(s) && !Palette::flag(&m.leaves, s) {
                        return;
                    }
                }
            }
        }
        let put = |level: &mut dyn Level, [x, y, z]: [i32; 3], state: u32| {
            let cur = level.get(x, y, z);
            if (pal.is_air(cur) || Palette::flag(&m.replaceable, cur)) && level.can_write(x, z) {
                level.set(x, y, z, state);
            }
        };
        let faces = |mut s: u32, list: &[(&str, bool)]| {
            if list.iter().all(|(k, _)| pal.prop(s, k).is_some()) {
                for (k, v) in list {
                    s = pal
                        .with_prop(s, k, if *v { "true" } else { "false" })
                        .unwrap_or(s);
                }
            }
            s
        };
        let rad = m.radius;
        if m.red {
            for dy in h - 3..=h {
                let radius = if dy < h { rad } else { rad - 1 };
                let center = rad - 2;
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        let x_edge = dx == -radius || dx == radius;
                        let z_edge = dz == -radius || dz == radius;
                        if dy >= h || x_edge != z_edge {
                            let Some(s) = m.cap.get(&*level, pal, r, o) else {
                                continue;
                            };
                            let s = faces(
                                s,
                                &[
                                    ("up", dy >= h - 1),
                                    ("west", dx < -center),
                                    ("east", dx > center),
                                    ("north", dz < -center),
                                    ("south", dz > center),
                                ],
                            );
                            put(level, add(o, [dx, dy, dz]), s);
                        }
                    }
                }
            }
        } else {
            for dx in -rad..=rad {
                for dz in -rad..=rad {
                    let (min_x, max_x, min_z, max_z) =
                        (dx == -rad, dx == rad, dz == -rad, dz == rad);
                    let (x_edge, z_edge) = (min_x || max_x, min_z || max_z);
                    if x_edge && z_edge {
                        continue;
                    }
                    let Some(s) = m.cap.get(&*level, pal, r, o) else {
                        continue;
                    };
                    let s = faces(
                        s,
                        &[
                            ("west", min_x || z_edge && dx == 1 - rad),
                            ("east", max_x || z_edge && dx == rad - 1),
                            ("north", min_z || x_edge && dz == 1 - rad),
                            ("south", max_z || x_edge && dz == rad - 1),
                        ],
                    );
                    put(level, add(o, [dx, h, dz]), s);
                }
            }
        }
        for dy in 0..h {
            if let Some(s) = m.stem.get(&*level, pal, r, o) {
                put(level, add(o, [0, dy, 0]), s);
            }
        }
    }

    /// `BlockColumnFeature.place`: проверка идёт со сдвигом на клетку вперёд.
    #[allow(clippy::too_many_arguments)]
    fn block_column(
        &self,
        level: &mut dyn Level,
        layers: &[(IntP, Provider)],
        dir: [i32; 3],
        allowed: &Predicate,
        tip: bool,
        r: &mut Worldgen,
        pos: [i32; 3],
    ) {
        let mut heights: Vec<i32> = layers.iter().map(|l| l.0.sample(r)).collect();
        let total: i32 = heights.iter().sum();
        if total == 0 {
            return;
        }
        let mut next = add(pos, dir);
        for y in 0..total {
            if !allowed.test(&*level, &self.palette, next) {
                let mut remove = total - y;
                let order: Vec<usize> = if tip {
                    (0..heights.len()).collect()
                } else {
                    (0..heights.len()).rev().collect()
                };
                for i in order {
                    if remove <= 0 {
                        break;
                    }
                    let take = heights[i].min(remove);
                    remove -= take;
                    heights[i] -= take;
                }
                break;
            }
            next = add(next, dir);
        }
        let mut at = pos;
        for (i, (_, provider)) in layers.iter().enumerate() {
            for _ in 0..heights[i] {
                if let Some(s) = provider.get(&*level, &self.palette, r, at)
                    && level.can_write(at[0], at[2])
                {
                    level.set(at[0], at[1], at[2], s);
                }
                at = add(at, dir);
            }
        }
    }

    /// `BlockPileFeature.place`: круг по `x` быстрее `y`, затем `z`.
    fn block_pile(
        &self,
        level: &mut dyn Level,
        provider: &Provider,
        r: &mut Worldgen,
        pos: [i32; 3],
    ) {
        if pos[1] < level.min_y() + 5 {
            return;
        }
        let wx = 2 + r.next_int_bound(2);
        let wz = 2 + r.next_int_bound(2);
        let (x0, x1) = (pos[0] - wx, pos[0] + wx);
        let (y0, y1) = (pos[1], pos[1] + 1);
        let (z0, z1) = (pos[2] - wz, pos[2] + wz);
        let (sx, sy, sz) = (x1 - x0 + 1, y1 - y0 + 1, z1 - z0 + 1);
        let n = sx * sy * sz;
        let path = self.palette.blocks.get("minecraft:dirt_path").map(|b| b.0);
        for index in 0..n {
            let dx = index % sx;
            let div = index / sx;
            let dy = div % sy;
            let dz = div / sy;
            let at = [x0 + dx, y0 + dy, z0 + dz];
            let ox = pos[0] - at[0];
            let oz = pos[2] - at[2];
            let dist = (ox * ox + oz * oz) as f32;
            let threshold = r.next_float() * 10.0 - r.next_float() * 6.0;
            let place = if dist <= threshold {
                true
            } else {
                (r.next_float() as f64) < 0.031
            };
            if place {
                self.try_pile(level, provider, r, at, path);
            }
        }
    }

    fn try_pile(
        &self,
        level: &mut dyn Level,
        provider: &Provider,
        r: &mut Worldgen,
        at: [i32; 3],
        path: Option<u32>,
    ) {
        if !self.palette.is_air(level.get(at[0], at[1], at[2])) {
            return;
        }
        let below = [at[0], at[1] - 1, at[2]];
        let ground = level.get(below[0], below[1], below[2]);
        let ok = if path.is_some_and(|id| self.palette.block_index(ground) == Some(id)) {
            r.next_bool()
        } else {
            self.palette.sturdy(ground, 1)
        };
        if !ok {
            return;
        }
        let Some(state) = provider.get(&*level, &self.palette, r, at) else {
            return;
        };
        if level.can_write(at[0], at[2]) {
            level.set(at[0], at[1], at[2], state);
        }
    }

    /// `SimpleBlockFeature.place`.
    fn simple_block(
        &self,
        level: &mut dyn Level,
        p: &Provider,
        schedule_tick: bool,
        r: &mut Worldgen,
        pos: [i32; 3],
    ) -> bool {
        let pal = &self.palette;
        let Some(state) = p.get(&*level, pal, r, pos) else {
            return false;
        };
        if !can_survive(&*level, pal, state, pos) {
            return false;
        }
        let [x, y, z] = pos;
        if !level.can_write(x, z) {
            return false;
        }
        if matches!(
            pal.survive.get(state as usize),
            Some(Survive::Double | Survive::TallSeagrass | Survive::SmallDripleaf)
        ) {
            let above = level.get(x, y + 1, z);
            if !pal.is_air(above)
                && (pal.fluid(state) != pal.fluid(above) || !Palette::flag(&pal.replaceable, above))
            {
                return false;
            }
            // `DoublePlantBlock.placeAt`: обе половины, вода из мира.
            let half = |half: &str, at: [i32; 3]| {
                let s = pal.with_prop(state, "half", half).unwrap_or(state);
                let wet = pal.fluid(level.get(at[0], at[1], at[2])) == Fluid::Water;
                pal.with_prop(s, "waterlogged", if wet { "true" } else { "false" })
                    .unwrap_or(s)
            };
            let (lower, upper) = (half("lower", pos), half("upper", [x, y + 1, z]));
            level.set(x, y, z, lower);
            level.set(x, y + 1, z, upper);
        } else if pal.survive.get(state as usize) == Some(&Survive::MossyCarpet) {
            shape::place_mossy_carpet(level, pal, state, pos);
        } else {
            level.set(x, y, z, state);
            if schedule_tick {
                level.schedule_block(x, y, z);
            }
        }
        true
    }

    /// Клетка руды: первая подошедшая цель решает, и у воздуха она же может
    /// отказаться — до следующих целей дело уже не доходит.
    fn replace_with_ore(
        &self,
        level: &mut dyn Level,
        ore: &Ore,
        r: &mut Worldgen,
        [x, y, z]: [i32; 3],
    ) -> bool {
        let inside = (level.min_y()..level.min_y() + level.height()).contains(&y);
        let state = if inside { level.get(x, y, z) } else { u32::MAX };
        let target = ore
            .targets
            .iter()
            .find(|(rule, _)| rule.test(state, y, &self.palette, r));
        if let Some(&(_, to)) = target
            && self.passes_air_check(&*level, ore.discard, r, [x, y, z])
            && inside
            && level.can_write(x, z)
        {
            level.set(x, y, z, to);
            return true;
        }
        false
    }

    /// `AbstractOreFeature.checkAirExposure`.
    fn passes_air_check(
        &self,
        level: &dyn Level,
        discard: f32,
        r: &mut Worldgen,
        [x, y, z]: [i32; 3],
    ) -> bool {
        // `shouldSkipAirCheck`.
        let skip = if discard <= 0.0 {
            true
        } else if discard >= 1.0 {
            false
        } else {
            r.next_float() >= discard
        };
        if skip {
            return true;
        }
        // `Direction.values()`: вниз, вверх, север, юг, запад, восток.
        let near = [
            [x, y - 1, z],
            [x, y + 1, z],
            [x, y, z - 1],
            [x, y, z + 1],
            [x - 1, y, z],
            [x + 1, y, z],
        ];
        !near
            .iter()
            .any(|&[a, b, c]| self.palette.is_air(level.get(a, b, c)))
    }

    /// `OreFeature.place`: `false`, если ни один блок не заменён, —
    /// на этом `SequenceFeature` ледяных пещер обрывает цепочку.
    fn ore(
        &self,
        level: &mut dyn Level,
        ore: &Ore,
        r: &mut Worldgen,
        [ox, oy, oz]: [i32; 3],
    ) -> bool {
        let size = ore.size;
        let dir = r.next_float() * std::f32::consts::PI;
        let spread = size as f32 / 8.0;
        let max_radius = ((size as f32 / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i32;
        let (sin, cos) = ((dir as f64).sin(), (dir as f64).cos());
        let spread64 = spread as f64;
        let x0 = ox as f64 + sin * spread64;
        let x1 = ox as f64 - sin * spread64;
        let z0 = oz as f64 + cos * spread64;
        let z1 = oz as f64 - cos * spread64;
        let y0 = (oy + r.next_int_bound(3) - 2) as f64;
        let y1 = (oy + r.next_int_bound(3) - 2) as f64;
        let ceil_spread = spread.ceil() as i32;
        let xs = ox - ceil_spread - max_radius;
        let ys = oy - 2 - max_radius;
        let zs = oz - ceil_spread - max_radius;
        let size_xz = 2 * (ceil_spread + max_radius);
        let reachable = (xs..xs + size_xz).any(|x| {
            (zs..zs + size_xz).any(|z| ys <= level.surface(Heightmap::OceanFloorWg, x, z))
        });
        if !reachable {
            return false;
        }
        // `doPlace`.
        let n = size as usize;
        let mut data = vec![[0f64; 4]; n];
        for (i, d) in data.iter_mut().enumerate() {
            let step = i as f32 / size as f32;
            let s = step as f64;
            let xx = x0 + s * (x1 - x0);
            let yy = y0 + s * (y1 - y0);
            let zz = z0 + s * (z1 - z0);
            let ss = r.next_double() * size as f64 / 16.0;
            let rad = (((crate::carver::sin((std::f32::consts::PI * step) as f64) + 1.0) as f64)
                * ss
                + 1.0)
                / 2.0;
            *d = [xx, yy, zz, rad];
        }
        // Шары стоят на прямой через равный шаг; поглощённый соседом выпадает.
        let largest = data.iter().map(|d| d[3]).fold(0.0, f64::max);
        let spacing =
            ((x1 - x0).powi(2) + (y1 - y0).powi(2) + (z1 - z0).powi(2)).sqrt() / f64::from(size);
        for a in 0..n.saturating_sub(1) {
            if data[a][3] <= 0.0 {
                continue;
            }
            for b in a + 1..n {
                if data[b][3] <= 0.0 {
                    continue;
                }
                let apart = (b - a) as f64 * spacing;
                let dr = data[a][3] - data[b][3];
                if dr * dr > apart * apart {
                    if dr > 0.0 {
                        data[b][3] = -1.0;
                    } else {
                        data[a][3] = -1.0;
                        break;
                    }
                }
                if apart > largest {
                    break;
                }
            }
        }
        // Шары сливаются в столбцы: на каждый — нижняя и верхняя клетка.
        let (min_y, max_y) = (level.min_y(), level.min_y() + level.height() - 1);
        let side = size_xz as usize;
        let mut columns = vec![(i32::MAX, i32::MIN); side * side];
        for &[xx, yy, zz, rad] in &data {
            if rad < 0.0 {
                continue;
            }
            let x_min = ((xx - rad).floor() as i32).max(xs);
            let z_min = ((zz - rad).floor() as i32).max(zs);
            let x_max = ((xx + rad).floor() as i32).clamp(x_min, xs + size_xz - 1);
            let z_max = ((zz + rad).floor() as i32).clamp(z_min, zs + size_xz - 1);
            for x in x_min..=x_max {
                let xd = f64::from(x) + 0.5 - xx;
                let left = rad * rad - xd * xd;
                if left <= 0.0 {
                    continue;
                }
                for z in z_min..=z_max {
                    let zd = f64::from(z) + 0.5 - zz;
                    let left = left - zd * zd;
                    if left <= 0.0 {
                        continue;
                    }
                    let half = left.sqrt();
                    let low = ((yy - 0.5 - half).floor() as i32 + 1).max(min_y);
                    let high = ((yy - 0.5 + half).ceil() as i32 - 1).min(max_y);
                    if low <= high {
                        let column = &mut columns[(x - xs) as usize * side + (z - zs) as usize];
                        *column = (column.0.min(low), column.1.max(high));
                    }
                }
            }
        }
        let mut placed = false;
        for (i, &(low, high)) in columns.iter().enumerate() {
            let (x, z) = (xs + (i / side) as i32, zs + (i % side) as i32);
            if low > high || !level.can_write(x, z) {
                continue;
            }
            for y in low..=high {
                placed |= self.replace_with_ore(level, ore, r, [x, y, z]);
            }
        }
        placed
    }

    /// `ScatteredOreFeature.place`.
    fn scattered_ore(
        &self,
        level: &mut dyn Level,
        ore: &Ore,
        r: &mut Worldgen,
        [ox, oy, oz]: [i32; 3],
    ) {
        let tries = r.next_int_bound(ore.size + 1);
        for i in 0..tries {
            let d = i.min(7) as f32;
            let mut axis = || ((r.next_float() - r.next_float()) * d + 0.5).floor() as i32;
            let (x, y, z) = (ox + axis(), oy + axis(), oz + axis());
            self.replace_with_ore(level, ore, r, [x, y, z]);
        }
    }
}

/// `LevelChunk.postProcessGeneration` для пузырьков: `magma_block` и
/// `soul_sand` (`postProcessAbove`) помечают клетку над собой, и вода-источник
/// там по `LiquidBlock.tick` становится `bubble_column`
/// (`BubbleColumnBlock.updateColumn`) до первого не-источника вверх.
/// Состояния чанка — `(y * 16 + z) * 16 + x`.
pub(crate) fn bubble_columns(pal: &Palette, states: &mut [u32]) {
    let get = |n: &str| pal.defaults.get(n).copied();
    let (Some(water), Some(column), Some(magma), Some(soul)) = (
        get("minecraft:water"),
        get("minecraft:bubble_column"),
        get("minecraft:magma_block"),
        get("minecraft:soul_sand"),
    ) else {
        return;
    };
    let (Some(down), Some(up)) = (
        pal.with_prop(column, "drag", "true"),
        pal.with_prop(column, "drag", "false"),
    ) else {
        return;
    };
    let height = states.len() / 256;
    for i in 0..256 {
        for y in 0..height.saturating_sub(1) {
            let below = states[y * 256 + i];
            let fill = if below == magma {
                down
            } else if below == soul {
                up
            } else {
                continue;
            };
            let mut at = y + 1;
            while at < height
                && (states[at * 256 + i] == water
                    || pal.block_name(states[at * 256 + i]) == Some("minecraft:bubble_column"))
            {
                states[at * 256 + i] = fill;
                at += 1;
            }
        }
    }
}

type Read<'a> = dyn Fn(&str, &str) -> Result<Value, String> + 'a;

/// `PlacementUtils.BIOME_INFO_NOISE`: шум счётчиков по шуму биома.
fn biome_info_noise() -> &'static Simplex {
    static NOISE: std::sync::OnceLock<Simplex> = std::sync::OnceLock::new();
    NOISE.get_or_init(|| Simplex::new(&mut Legacy::new(2345), true))
}

/// Направления в порядке `Direction`: низ, верх, север, юг, запад, восток.
const DIRS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];
const DIRECTION_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

fn offset(v: &Value) -> [i32; 3] {
    let mut o = [0; 3];
    for (i, c) in v["offset"]
        .as_array()
        .into_iter()
        .flatten()
        .take(3)
        .enumerate()
    {
        o[i] = c.as_i64().unwrap_or(0) as i32;
    }
    o
}

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Список блоков или тег (`HolderSet<Block>`) как маска по состояниям.
fn block_set(v: &Value, palette: &mut Palette) -> Result<Arc<StateSet>, String> {
    if let Some(tag) = v.as_str().and_then(|s| s.strip_prefix('#')) {
        return palette.tag(tag);
    }
    let names: Vec<&str> = match v {
        Value::String(s) => vec![s.as_str()],
        _ => v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect(),
    };
    // Одинаковые списки блоков встречаются у десятков фич: таблица общая.
    let key = names.join(",");
    if let Some(set) = palette.tags.get(&key) {
        return Ok(set.clone());
    }
    let mut ids = HashSet::new();
    for n in names {
        ids.insert(palette.block(n)?);
    }
    let set: StateSet = palette.block_of.iter().map(|b| ids.contains(b)).collect();
    let set = Arc::new(set);
    palette.tags.insert(key, set.clone());
    Ok(set)
}

/// `BlockPredicate` со сдвигом от проверяемой точки.
#[derive(Clone, Debug)]
enum Predicate {
    True,
    Blocks([i32; 3], Arc<StateSet>),
    Fluids([i32; 3], Vec<Fluid>),
    Survive([i32; 3], u32),
    Solid([i32; 3]),
    Replaceable([i32; 3]),
    Sturdy([i32; 3], usize),
    InsideWorld([i32; 3]),
    AllOf(Vec<Predicate>),
    AnyOf(Vec<Predicate>),
    Not(Box<Predicate>),
    /// `volume_match`: каждая клетка `min`…`max` проходит вложенный предикат.
    Volume([i32; 3], [i32; 3], Box<Predicate>),
    /// `height_range`: y между якорями включительно.
    HeightRange(Anchor, Anchor),
    /// `below_heightmap`: точка ниже карты высот.
    BelowHeightmap(Heightmap),
}

/// `VerticalAnchor`, который разрешается по уровню (`WorldGenerationContext`).
#[derive(Clone, Copy, Debug)]
enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
    RelativeToSea(i32),
}

impl Anchor {
    fn parse(v: &Value) -> Result<Self, String> {
        let i = |k: &str| v[k].as_i64().map(|n| n as i32);
        if let Some(y) = i("absolute") {
            Ok(Self::Absolute(y))
        } else if let Some(o) = i("above_bottom") {
            Ok(Self::AboveBottom(o))
        } else if let Some(o) = i("below_top") {
            Ok(Self::BelowTop(o))
        } else if let Some(o) = i("relative_to_sea_level") {
            Ok(Self::RelativeToSea(o))
        } else {
            Err(format!("vertical anchor {v} is not supported"))
        }
    }

    fn resolve(self, level: &dyn Level) -> i32 {
        match self {
            Self::Absolute(y) => y,
            Self::AboveBottom(o) => level.min_y() + o,
            Self::BelowTop(o) => level.min_y() + level.gen_height() - 1 - o,
            Self::RelativeToSea(o) => level.sea_level() + o,
        }
    }
}

impl Predicate {
    fn parse(v: &Value, palette: &mut Palette) -> Result<Self, String> {
        let o = offset(v);
        let list = |palette: &mut Palette| -> Result<Vec<Predicate>, String> {
            v["predicates"]
                .as_array()
                .ok_or("block predicate: no predicates")?
                .iter()
                .map(|p| Predicate::parse(p, palette))
                .collect()
        };
        match predicate_kind(v) {
            "minecraft:true" | "minecraft:always_true" => Ok(Self::True),
            "minecraft:volume_match" => {
                let inner = v
                    .get("match")
                    .or_else(|| v.get("predicate"))
                    .ok_or("volume_match: no match")?;
                Ok(Self::Volume(
                    ivec(&v["min"]),
                    ivec(&v["max"]),
                    Box::new(Self::parse(inner, palette)?),
                ))
            }
            "minecraft:matching_blocks" => Ok(Self::Blocks(o, block_set(&v["blocks"], palette)?)),
            "minecraft:matching_block_tag" => Ok(Self::Blocks(
                o,
                palette.tag(v["tag"].as_str().unwrap_or(""))?,
            )),
            "minecraft:matching_fluids" => {
                let names: Vec<&str> = match &v["fluids"] {
                    Value::String(s) => vec![s.as_str()],
                    f => f
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect(),
                };
                // Течение — та же жидкость с `source=false`.
                let source = v["state"]["source"].as_str();
                let mut fluids = Vec::new();
                for n in names {
                    let (still, flowing) = match n.trim_start_matches('#') {
                        "minecraft:empty" => {
                            fluids.push(Fluid::None);
                            continue;
                        }
                        "minecraft:water" => (Fluid::Water, Fluid::FlowingWater),
                        "minecraft:lava" => (Fluid::Lava, Fluid::FlowingLava),
                        other => return Err(format!("fluid {other} is not supported")),
                    };
                    if source != Some("false") {
                        fluids.push(still);
                    }
                    if source != Some("true") {
                        fluids.push(flowing);
                    }
                }
                Ok(Self::Fluids(o, fluids))
            }
            "minecraft:would_survive" => Ok(Self::Survive(o, palette.state(&v["state"])?)),
            "minecraft:solid" => Ok(Self::Solid(o)),
            "minecraft:replaceable" => Ok(Self::Replaceable(o)),
            "minecraft:has_sturdy_face" => {
                let d = v["direction"].as_str().unwrap_or("");
                let d = DIRECTION_NAMES
                    .iter()
                    .position(|n| *n == d)
                    .ok_or_else(|| format!("direction {d}"))?;
                Ok(Self::Sturdy(o, d))
            }
            "minecraft:inside_world_bounds" => Ok(Self::InsideWorld(o)),
            "minecraft:below_heightmap" => Ok(Self::BelowHeightmap(Heightmap::parse(
                v["heightmap"].as_str().unwrap_or(""),
            )?)),
            "minecraft:height_range" => Ok(Self::HeightRange(
                Anchor::parse(&v["min_inclusive"])?,
                Anchor::parse(&v["max_inclusive"])?,
            )),
            "minecraft:all_of" => Ok(Self::AllOf(list(palette)?)),
            "minecraft:any_of" => Ok(Self::AnyOf(list(palette)?)),
            "minecraft:not" => Ok(Self::Not(Box::new(Self::parse(&v["predicate"], palette)?))),
            other => Err(format!("block predicate {other} is not supported")),
        }
    }

    fn test(&self, level: &dyn Level, pal: &Palette, pos: [i32; 3]) -> bool {
        let at = |o: &[i32; 3]| {
            let [x, y, z] = add(pos, *o);
            level.get(x, y, z)
        };
        match self {
            Self::True => true,
            Self::Blocks(o, mask) => Palette::flag(mask, at(o)),
            Self::Fluids(o, list) => list.contains(&pal.fluid(at(o))),
            Self::Survive(o, state) => can_survive(level, pal, *state, add(pos, *o)),
            Self::Solid(o) => Palette::flag(&pal.solid, at(o)),
            Self::Replaceable(o) => Palette::flag(&pal.replaceable, at(o)),
            Self::Sturdy(o, d) => pal.sturdy(at(o), *d),
            Self::InsideWorld(o) => {
                let y = pos[1] + o[1];
                level.min_y() <= y && y < level.min_y() + level.height()
            }
            Self::AllOf(list) => list.iter().all(|p| p.test(level, pal, pos)),
            Self::AnyOf(list) => list.iter().any(|p| p.test(level, pal, pos)),
            Self::Not(p) => !p.test(level, pal, pos),
            Self::BelowHeightmap(map) => pos[1] < level.surface(*map, pos[0], pos[2]),
            Self::HeightRange(min, max) => {
                min.resolve(level) <= pos[1] && pos[1] <= max.resolve(level)
            }
            Self::Volume(min, max, inner) => {
                if (0..3).any(|i| min[i] > max[i]) {
                    return true;
                }
                for x in min[0]..=max[0] {
                    for z in min[2]..=max[2] {
                        for y in min[1]..=max[1] {
                            if !inner.test(level, pal, [pos[0] + x, pos[1] + y, pos[2] + z]) {
                                return false;
                            }
                        }
                    }
                }
                true
            }
        }
    }
}

fn predicate_kind(v: &Value) -> &str {
    v["type"]
        .as_str()
        .or_else(|| v["predicate_type"].as_str())
        .unwrap_or("")
}

fn ivec(v: &Value) -> [i32; 3] {
    let mut o = [0; 3];
    for (i, c) in v.as_array().into_iter().flatten().take(3).enumerate() {
        o[i] = c.as_i64().unwrap_or(0) as i32;
    }
    o
}

/// Шум провайдера: `NormalNoise` с сидом `LegacyRandomSource`.
#[derive(Clone)]
struct ProviderNoise(Arc<crate::noise::Stack>);

impl std::fmt::Debug for ProviderNoise {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProviderNoise")
    }
}

impl ProviderNoise {
    fn parse(v: &Value, seed: i64) -> Result<Self, String> {
        Ok(Self(Arc::new(
            NormalNoise::from_json(v)?.create_legacy(seed),
        )))
    }

    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.0.get(x, y, z)
    }
}

/// `BlockStateProvider`.
#[derive(Clone, Debug)]
enum Provider {
    Simple(u32),
    Weighted(i32, Vec<(i32, u32)>),
    Noise {
        noise: ProviderNoise,
        scale: f32,
        states: Vec<u32>,
    },
    Threshold {
        noise: ProviderNoise,
        scale: f32,
        threshold: f32,
        high_chance: f32,
        default: u32,
        low: Vec<u32>,
        high: Vec<u32>,
    },
    Dual {
        noise: ProviderNoise,
        scale: f32,
        states: Vec<u32>,
        slow: ProviderNoise,
        slow_scale: f32,
        variety: (i32, i32),
    },
    RandomizedInt(Box<Provider>, String, IntP),
    /// `rotated`: источник и направление (`None` — случайное).
    Rotated(Box<Provider>, Option<usize>),
    /// `random_block`: состояния по умолчанию блоков набора.
    RandomBlock(Vec<u32>),
    RuleBased(Vec<(Predicate, Provider)>, Option<Box<Provider>>),
}

impl Provider {
    fn parse(v: &Value, read: &Read, palette: &mut Palette) -> Result<Self, String> {
        if let Value::String(name) = v {
            return Self::parse(&read("block_state_provider", name)?, read, palette);
        }
        let Some(kind) = v["type"].as_str() else {
            return Ok(Self::Simple(palette.state(v)?));
        };
        let states = |k: &str, palette: &Palette| -> Result<Vec<u32>, String> {
            v[k].as_array()
                .ok_or_else(|| format!("provider: no {k}"))?
                .iter()
                .map(|s| palette.state(s))
                .collect()
        };
        let seed = v["seed"].as_i64().unwrap_or(0);
        let f32_of = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32;
        match kind {
            "minecraft:simple_state_provider" => Ok(Self::Simple(palette.state(&v["state"])?)),
            "minecraft:weighted" => {
                let mut list = Vec::new();
                for e in v["entries"].as_array().ok_or("weighted: no entries")? {
                    list.push((
                        e["weight"].as_i64().unwrap_or(1) as i32,
                        palette.state(&e["data"])?,
                    ));
                }
                let total = list.iter().map(|e| e.0).sum();
                Ok(Self::Weighted(total, list))
            }
            "minecraft:noise" => Ok(Self::Noise {
                noise: ProviderNoise::parse(&v["noise"], seed)?,
                scale: f32_of("scale"),
                states: states("states", palette)?,
            }),
            "minecraft:noise_threshold" => Ok(Self::Threshold {
                noise: ProviderNoise::parse(&v["noise"], seed)?,
                scale: f32_of("scale"),
                threshold: f32_of("threshold"),
                high_chance: f32_of("high_chance"),
                default: palette.state(&v["default_state"])?,
                low: states("low_states", palette)?,
                high: states("high_states", palette)?,
            }),
            "minecraft:dual_noise" => {
                let range = &v["variety"];
                let (min, max) = match range.as_array() {
                    Some(a) => (
                        a.first().and_then(Value::as_i64).unwrap_or(1),
                        a.get(1).and_then(Value::as_i64).unwrap_or(1),
                    ),
                    None => {
                        let n = range.as_i64().unwrap_or(1);
                        (n, n)
                    }
                };
                Ok(Self::Dual {
                    noise: ProviderNoise::parse(&v["noise"], seed)?,
                    scale: f32_of("scale"),
                    states: states("states", palette)?,
                    slow: ProviderNoise::parse(&v["slow_noise"], seed)?,
                    slow_scale: f32_of("slow_scale"),
                    variety: (min as i32, max as i32),
                })
            }
            "minecraft:randomized_int" => Ok(Self::RandomizedInt(
                Box::new(Self::parse(&v["source"], read, palette)?),
                v["property"].as_str().unwrap_or("").to_owned(),
                IntP::parse(&v["values"])?,
            )),
            "minecraft:rotated" => {
                let dir = match v["direction"].as_str() {
                    Some(d) => Some(
                        DIRECTION_NAMES
                            .iter()
                            .position(|n| *n == d)
                            .ok_or_else(|| format!("direction {d}"))?,
                    ),
                    None => None,
                };
                Ok(Self::Rotated(
                    Box::new(Self::parse(&v["state"], read, palette)?),
                    dir,
                ))
            }
            "minecraft:random_block" => {
                let mask = block_set(&v["blocks"], palette)?;
                // Порядок элементов набора — порядок блоков в реестре.
                let mut list: Vec<(u32, u32)> = palette
                    .blocks
                    .iter()
                    .filter(|(_, (_, states))| states.first().is_some_and(|&st| mask[st as usize]))
                    .filter_map(|(name, (id, _))| Some((*id, *palette.defaults.get(name)?)))
                    .collect();
                list.sort_unstable();
                let defaults = list.into_iter().map(|e| e.1).collect();
                Ok(Self::RandomBlock(defaults))
            }
            "minecraft:rule_based" => {
                let mut rules = Vec::new();
                for e in v["rules"].as_array().into_iter().flatten() {
                    rules.push((
                        Predicate::parse(&e["if_true"], palette)?,
                        Self::parse(&e["then"], read, palette)?,
                    ));
                }
                let fallback = match &v["fallback"] {
                    Value::Null => None,
                    f => Some(Box::new(Self::parse(f, read, palette)?)),
                };
                Ok(Self::RuleBased(rules, fallback))
            }
            other => Err(format!("state provider {other} is not supported")),
        }
    }

    /// `getOptionalState`: `None`, если провайдеру нечего поставить.
    fn get(
        &self,
        level: &dyn Level,
        pal: &Palette,
        r: &mut Worldgen,
        pos: [i32; 3],
    ) -> Option<u32> {
        let [x, y, z] = pos;
        // `NoiseProvider.getRandomState`.
        let pick = |states: &[u32], v: f32| {
            let t = ((1.0 + v) / 2.0).clamp(0.0, 0.9999);
            states[(t * states.len() as f32) as usize]
        };
        let sample = |noise: &ProviderNoise, scale: f32| {
            let s = scale as f64;
            noise.get(x as f64 * s, y as f64 * s, z as f64 * s)
        };
        Some(match self {
            Self::Simple(s) => *s,
            Self::Weighted(total, list) => {
                let mut i = r.next_int_bound(*total);
                let mut out = list[0].1;
                for (w, s) in list {
                    if i < *w {
                        out = *s;
                        break;
                    }
                    i -= w;
                }
                out
            }
            Self::Noise {
                noise,
                scale,
                states,
            } => pick(states, sample(noise, *scale)),
            Self::Threshold {
                noise,
                scale,
                threshold,
                high_chance,
                default,
                low,
                high,
            } => {
                if (sample(noise, *scale) as f64) < *threshold as f64 {
                    low[r.next_int_bound(low.len() as i32) as usize]
                } else if r.next_float() < *high_chance {
                    high[r.next_int_bound(high.len() as i32) as usize]
                } else {
                    *default
                }
            }
            Self::Dual {
                noise,
                scale,
                states,
                slow,
                slow_scale,
                variety,
            } => {
                // Медленный шум: `pos * slowScale` во float.
                let slow_at = |dx: i32, dz: i32| {
                    let s = *slow_scale;
                    slow.get(
                        ((x + dx) as f32 * s) as f64,
                        (y as f32 * s) as f64,
                        ((z + dz) as f32 * s) as f64,
                    )
                };
                let v = slow_at(0, 0) as f64;
                let (lo, hi) = (variety.0 as f64, variety.1 as f64 + 1.0);
                let t = ((v + 1.0) / 2.0).clamp(0.0, 1.0);
                let n = (lo + t * (hi - lo)) as i32;
                let local: Vec<u32> = (0..n)
                    .map(|i| pick(states, slow_at(i * 54545, i * 34234)))
                    .collect();
                pick(&local, sample(noise, *scale))
            }
            Self::RandomizedInt(source, prop, values) => {
                let s = source.get(level, pal, r, pos)?;
                if pal.prop(s, prop).is_none() {
                    return Some(s);
                }
                let v = values.sample(r);
                pal.with_prop(s, prop, &v.to_string()).unwrap_or(s)
            }
            Self::Rotated(source, dir) => {
                let d = match dir {
                    Some(d) => *d,
                    None => r.next_int_bound(6) as usize,
                };
                let s = source.get(level, pal, r, pos)?;
                let axis = ["y", "y", "z", "z", "x", "x"][d];
                let s = pal.with_prop(s, "axis", axis).unwrap_or(s);
                let s = pal.with_prop(s, "facing", DIRECTION_NAMES[d]).unwrap_or(s);
                if d >= 2 {
                    pal.with_prop(s, "horizontal_facing", DIRECTION_NAMES[d])
                        .unwrap_or(s)
                } else {
                    s
                }
            }
            Self::RandomBlock(list) => {
                if list.is_empty() {
                    return None;
                }
                list[r.next_int_bound(list.len() as i32) as usize]
            }
            Self::RuleBased(rules, fallback) => {
                for (p, then) in rules {
                    if p.test(level, pal, pos)
                        && let Some(s) = then.get(level, pal, r, pos)
                    {
                        return Some(s);
                    }
                }
                return fallback.as_ref()?.get(level, pal, r, pos);
            }
        })
    }
}

/// `BlockState.canSurvive` для классов растений, которые ставят фичи.
fn can_survive(level: &dyn Level, pal: &Palette, state: u32, [x, y, z]: [i32; 3]) -> bool {
    let below = level.get(x, y - 1, z);
    let sup = &pal.support;
    let flag = Palette::flag;
    let upper = || pal.prop(state, "half") == Some("upper");
    let on_lower = || pal.same_block(below, state) && pal.prop(below, "half") == Some("lower");
    let seagrass = || pal.sturdy(below, 1) && !flag(&sup.no_seagrass, below);
    const SIDES: [[i32; 2]; 4] = [[0, -1], [0, 1], [-1, 0], [1, 0]];
    match pal.survive.get(state as usize).copied().unwrap_or_default() {
        Survive::Always => true,
        Survive::Vegetation => flag(&sup.vegetation, below),
        Survive::Dry => flag(&sup.dry, below),
        Survive::Double => {
            if upper() {
                on_lower()
            } else {
                flag(&sup.vegetation, below)
            }
        }
        Survive::Seagrass => seagrass(),
        Survive::TallSeagrass => {
            if upper() {
                on_lower()
            } else {
                seagrass() && pal.fluid(level.get(x, y, z)) == Fluid::Water
            }
        }
        Survive::SugarCane => {
            if pal.same_block(below, state) {
                return true;
            }
            flag(&sup.cane, below)
                && SIDES.iter().any(|[dx, dz]| {
                    let s = level.get(x + dx, y - 1, z + dz);
                    pal.fluid(s).is_water() || flag(&sup.cane_adjacent, s)
                })
        }
        Survive::Cactus => {
            for [dx, dz] in SIDES {
                let s = level.get(x + dx, y, z + dz);
                if flag(&pal.solid, s) || pal.fluid(s).is_lava() {
                    return false;
                }
            }
            (pal.same_block(below, state) || flag(&sup.cactus, below))
                && !flag(&pal.liquid, level.get(x, y + 1, z))
        }
        Survive::SturdyBelow => pal.sturdy(below, 1),
        Survive::MossyCarpet => {
            if pal.prop(state, "bottom") == Some("true") {
                !pal.is_air(below)
            } else {
                pal.same_block(below, state) && pal.prop(below, "bottom") == Some("true")
            }
        }
        // Свет больше не проверяется: хватает опоры по центру.
        Survive::Mushroom => flag(&pal.center_up, below),
        Survive::Crystal => {
            let facing = pal.prop(state, "facing").unwrap_or("up");
            let d = DIRECTION_NAMES.iter().position(|n| *n == facing);
            d.is_some_and(|d| {
                let [dx, dy, dz] = DIRS[d ^ 1];
                pal.sturdy(level.get(x + dx, y + dy, z + dz), d)
            })
        }
        // Своя клетка без жидкости, снизу источник воды или лёд.
        Survive::LilyPad => {
            pal.fluid(level.get(x, y, z)) == Fluid::None
                && (pal.fluid(below) == Fluid::Water || flag(&sup.lily_pad, below))
        }
        Survive::SmallDripleaf => {
            if upper() {
                on_lower()
            } else {
                flag(&sup.small_dripleaf, below)
                    || (pal.fluid(level.get(x, y, z)) == Fluid::Water
                        && flag(&sup.vegetation, below))
            }
        }
        Survive::BigDripleaf => {
            pal.same_block(below, state)
                || pal.block_name(below) == Some("minecraft:big_dripleaf_stem")
                || flag(&sup.big_dripleaf, below)
        }
        Survive::SporeBlossom => {
            flag(&pal.center_down, level.get(x, y + 1, z))
                && !pal.fluid(level.get(x, y, z)).is_water()
        }
        Survive::SeaPickle => pal.sturdy(below, 1) || pal.is_full_cube(below),
        Survive::SoulFire => flag(&sup.soul_fire, below),
        // Висячий росток мангра держится за листву сверху.
        Survive::OwnTag if pal.prop(state, "hanging") == Some("true") => {
            flag(&sup.hanging_propagule, level.get(x, y + 1, z))
        }
        Survive::OwnTag => pal
            .block_index(state)
            .and_then(|b| sup.own.get(&b))
            .is_some_and(|t| flag(t, below)),
        Survive::Snow => {
            if flag(&sup.no_snow, below) {
                return false;
            }
            flag(&sup.snow, below)
                // `isFaceFull` по коллизии: листва полная, хотя опорой не служит.
                || pal.sturdy(below, 1)
                || pal.is_full_cube(below)
                || (pal.same_block(below, state) && pal.prop(below, "layers") == Some("8"))
        }
    }
}

/// Свой кусок платформы: чанк не дальше 1 от `(0, 0)`, блоки внутри квадрата.
fn place_void_platform(level: &mut dyn Level, pos: [i32; 3], stone: u32, cobble: u32) {
    let cx = pos[0].div_euclid(16);
    let cz = pos[2].div_euclid(16);
    if !crate::void_platform_chunk(cx, cz) {
        return;
    }
    let y = crate::void_platform_y(level.min_y());
    let x0 = cx * 16;
    let z0 = cz * 16;
    for dz in 0..16 {
        for dx in 0..16 {
            let x = x0 + dx;
            let z = z0 + dz;
            let Some(kind) = crate::void_platform_block(x, z) else {
                continue;
            };
            if !level.can_write(x, z) {
                continue;
            }
            let state = match kind {
                crate::VoidPlatformBlock::Cobblestone => cobble,
                crate::VoidPlatformBlock::Stone => stone,
            };
            level.set(x, y, z, state);
        }
    }
}

fn parse_placed(
    v: &Value,
    read: &Read,
    palette: &mut Palette,
    min_y: i32,
    height: i32,
    data_dir: &Path,
) -> Result<Placed, String> {
    // Ссылка на `placed_feature` строкой или встроенная фича с размещением.
    let v = match v {
        Value::String(name) => &read("placed_feature", name)?,
        v => v,
    };
    let feature = match &v["feature"] {
        Value::String(name) => read("feature", name)?,
        inline => inline.clone(),
    };
    let feature = parse_feature(&feature, read, palette, min_y, height, data_dir)?;
    let placement = v["placement"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| Modifier::parse(m, palette, min_y, height))
        .collect::<Result<_, _>>()?;
    Ok(Placed { feature, placement })
}

fn parse_feature(
    v: &Value,
    read: &Read,
    palette: &mut Palette,
    min_y: i32,
    height: i32,
    data_dir: &Path,
) -> Result<Feature, String> {
    let placed = |v: &Value, palette: &mut Palette| -> Result<Arc<Placed>, String> {
        Ok(Arc::new(parse_placed(
            v, read, palette, min_y, height, data_dir,
        )?))
    };
    let ore = |palette: &mut Palette| -> Result<Ore, String> {
        let mut targets = Vec::new();
        for t in v["targets"].as_array().ok_or("ore: no targets")? {
            targets.push((
                Rule::parse(&t["target"], palette)?,
                palette.state(&t["state"])?,
            ));
        }
        Ok(Ore {
            targets,
            size: v["size"].as_i64().unwrap_or(0) as i32,
            discard: v["discard_chance_on_air_exposure"].as_f64().unwrap_or(0.0) as f32,
        })
    };
    match v["type"].as_str().unwrap_or("") {
        "minecraft:ore" => Ok(Feature::Ore(ore(palette)?)),
        "minecraft:scattered_ore" => Ok(Feature::ScatteredOre(ore(palette)?)),
        "minecraft:block_pile" => Ok(Feature::BlockPile(Provider::parse(
            &v["state_provider"],
            read,
            palette,
        )?)),
        "minecraft:simple_block" => Ok(Feature::SimpleBlock(
            Provider::parse(&v["to_place"], read, palette)?,
            v["schedule_tick"].as_bool().unwrap_or(false),
        )),
        "minecraft:random_selector" => {
            let mut list = Vec::new();
            for e in v["features"]
                .as_array()
                .ok_or("random_selector: no features")?
            {
                list.push((
                    e["chance"].as_f64().unwrap_or(0.0) as f32,
                    placed(&e["feature"], palette)?,
                ));
            }
            Ok(Feature::RandomSelector(
                list,
                placed(&v["default"], palette)?,
            ))
        }
        "minecraft:random_boolean_selector" => Ok(Feature::BooleanSelector(
            placed(&v["feature_true"], palette)?,
            placed(&v["feature_false"], palette)?,
        )),
        "minecraft:weighted_random_selector" => {
            let mut list = Vec::new();
            for e in v["features"]
                .as_array()
                .ok_or("weighted_random_selector: no features")?
            {
                list.push((
                    e["weight"].as_i64().unwrap_or(1) as i32,
                    placed(&e["data"], palette)?,
                ));
            }
            Ok(Feature::WeightedSelector(
                list.iter().map(|e| e.0).sum(),
                list,
            ))
        }
        kind @ ("minecraft:vegetation_patch" | "minecraft:waterlogged_vegetation_patch") => {
            let f = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32;
            Ok(Feature::VegetationPatch(Box::new(Patch {
                replaceable: block_set(&v["replaceable"], palette)?,
                ground: Provider::parse(&v["ground_state"], read, palette)?,
                vegetation: placed(&v["vegetation_feature"], palette)?,
                inwards: if v["surface"].as_str() == Some("ceiling") {
                    1
                } else {
                    0
                },
                depth: IntP::parse(&v["depth"])?,
                extra_bottom: f("extra_bottom_block_chance"),
                vertical_range: v["vertical_range"].as_i64().unwrap_or(0) as i32,
                vegetation_chance: f("vegetation_chance"),
                radius: IntP::parse(&v["xz_radius"])?,
                extra_edge: f("extra_edge_column_chance"),
                waterlogged: kind == "minecraft:waterlogged_vegetation_patch",
            })))
        }
        "minecraft:tree" => Ok(Feature::Tree(Arc::new(tree::Tree::parse(
            v,
            palette,
            &mut |v, palette| Provider::parse(v, read, palette),
            &mut |v, palette| placed(v, palette),
        )?))),
        kind @ ("minecraft:huge_red_mushroom" | "minecraft:huge_brown_mushroom") => {
            Ok(Feature::HugeMushroom(Box::new(Mushroom {
                red: kind == "minecraft:huge_red_mushroom",
                cap: Provider::parse(&v["cap_provider"], read, palette)?,
                stem: Provider::parse(&v["stem_provider"], read, palette)?,
                radius: v["foliage_radius"].as_i64().unwrap_or(2) as i32,
                on: Predicate::parse(&v["can_place_on"], palette)?,
                replaceable: palette.tag("minecraft:replaceable_by_mushrooms")?,
                leaves: palette.tag("minecraft:leaves")?,
            })))
        }
        "minecraft:disk" => {
            let provider = Provider::parse(&v["state_provider"], read, palette)?;
            Ok(Feature::Disk(Arc::new(misc::Disk::parse(
                v, palette, provider,
            )?)))
        }
        "minecraft:spring_feature" => {
            Ok(Feature::Spring(Arc::new(misc::Spring::parse(v, palette)?)))
        }
        "minecraft:vines" => Ok(Feature::Vines),
        "minecraft:block_blob" => Ok(Feature::Blob(Arc::new(misc::Blob::parse(v, palette)?))),
        "minecraft:blue_ice" => Ok(Feature::BlueIce),
        "minecraft:lake" => {
            let fluid = Provider::parse(&v["fluid"], read, palette)?;
            let barrier = Provider::parse(&v["barrier"], read, palette)?;
            Ok(Feature::Lake(Arc::new(misc::Lake::parse(
                v, palette, fluid, barrier,
            )?)))
        }
        "minecraft:geode" => {
            let seed = palette.world_seed;
            let geode = misc::Geode::parse(
                v,
                palette,
                &mut |v, palette| Provider::parse(v, read, palette),
                seed,
            )?;
            Ok(Feature::Geode(Arc::new(geode)))
        }
        "minecraft:root_system" => {
            let tree = placed(&v["feature"], palette)?;
            let system = misc::RootSystem::parse(
                v,
                palette,
                &mut |v, palette| Provider::parse(v, read, palette),
                tree,
            )?;
            Ok(Feature::RootSystem(Arc::new(system)))
        }
        "minecraft:multiface_growth" => Ok(Feature::Multiface(Arc::new(misc::Multiface::parse(
            v, palette,
        )?))),
        "minecraft:crevasse" => Ok(Feature::Crevasse(Arc::new(misc::Crevasse::parse(
            v, read, palette,
        )?))),
        "minecraft:large_speleothem" => Ok(Feature::LargeSpeleothem(Arc::new(
            misc::LargeSpeleothem::parse(v, palette)?,
        ))),
        "minecraft:speleothem" => Ok(Feature::Speleothem(Arc::new(misc::Speleothem::parse(
            v, palette,
        )?))),
        "minecraft:speleothem_cluster" => Ok(Feature::SpeleothemCluster(Arc::new(
            misc::SpeleothemCluster::parse(v, palette)?,
        ))),
        "minecraft:monster_room" => Ok(Feature::MonsterRoom(Arc::new(misc::MonsterRoom::parse(
            palette,
        )?))),
        "minecraft:sequence" => Ok(Feature::Sequence(
            v["features"]
                .as_array()
                .ok_or("sequence: no features")?
                .iter()
                .map(|e| placed(e, palette))
                .collect::<Result<_, _>>()?,
        )),
        "minecraft:freeze_top_layer" => Ok(Feature::FreezeTopLayer),
        "minecraft:underwater_magma" => Ok(Feature::UnderwaterMagma(Arc::new(
            misc::UnderwaterMagma::parse(v)?,
        ))),
        "minecraft:bamboo" => Ok(Feature::Bamboo(
            v["probability"].as_f64().unwrap_or(0.0) as f32
        )),
        "minecraft:spike" => Ok(Feature::IceSpike(Arc::new(misc::IceSpike::parse(
            v, palette,
        )?))),
        "minecraft:iceberg" => Ok(Feature::Iceberg(misc::Iceberg::parse(v, palette)?)),
        "minecraft:coral_tree" | "minecraft:coral_claw" | "minecraft:coral_mushroom" => {
            Ok(Feature::CoralTree(
                v["type"].as_str().unwrap_or("").to_owned(),
                placed(&v["feature"], palette)?,
            ))
        }
        // Единственную фичу кодек пишет без списка.
        "minecraft:overlay" => Ok(Feature::Overlay(
            match &v["features"] {
                Value::Array(list) => list.as_slice(),
                Value::Null => return Err("overlay: no features".into()),
                one => std::slice::from_ref(one),
            }
            .iter()
            .map(|e| placed(e, palette))
            .collect::<Result<_, _>>()?,
        )),
        "minecraft:sculk_patch" => Ok(Feature::SculkPatch(Arc::new(misc::SculkPatch::parse(
            v, palette,
        )?))),
        "minecraft:no_op" => Ok(Feature::NoOp),
        "minecraft:void_start_platform" => {
            let stone = palette.state(&Value::String("minecraft:stone".into()))?;
            let cobble = palette.state(&Value::String("minecraft:cobblestone".into()))?;
            Ok(Feature::VoidPlatform(stone, cobble))
        }
        "minecraft:fallen_tree" => Ok(Feature::FallenTree(Arc::new(tree::Fallen::parse(
            v,
            palette,
            &mut |v, palette| Provider::parse(v, read, palette),
            &mut |v, palette| placed(v, palette),
        )?))),
        "minecraft:block_column" => {
            let mut layers = Vec::new();
            for l in v["layers"].as_array().ok_or("block_column: no layers")? {
                layers.push((
                    IntP::parse(&l["height"])?,
                    Provider::parse(&l["provider"], read, palette)?,
                ));
            }
            let d = v["direction"].as_str().unwrap_or("up");
            let d = DIRECTION_NAMES
                .iter()
                .position(|n| *n == d)
                .ok_or("block_column: direction")?;
            Ok(Feature::BlockColumn(
                layers,
                DIRS[d],
                Predicate::parse(&v["allowed_placement"], palette)?,
                v["prioritize_tip"].as_bool().unwrap_or(false),
            ))
        }
        "minecraft:template" => Ok(Feature::Template(Arc::new(
            template::TemplateFeature::parse(v, read, palette, data_dir)?,
        ))),
        "minecraft:fossil" => Ok(Feature::Fossil(Arc::new(template::Fossil::parse(
            v, read, palette, data_dir,
        )?))),
        "minecraft:simple_random_selector" => Ok(Feature::SimpleRandomSelector(
            v["features"]
                .as_array()
                .ok_or("simple_random_selector: no features")?
                .iter()
                .map(|e| placed(e, palette))
                .collect::<Result<_, _>>()?,
        )),
        "minecraft:single_block_pillar" => {
            let block = Provider::parse(&v["block"], read, palette)?;
            let cap = match v.get("cap_feature") {
                Some(c) if !c.is_null() => Some(placed(c, palette)?),
                _ => None,
            };
            Ok(Feature::Pillar(Arc::new(nether::Pillar::parse(
                v, palette, block, cap,
            )?)))
        }
        "minecraft:delta_feature" => {
            Ok(Feature::Delta(Arc::new(nether::Delta::parse(v, palette)?)))
        }
        "minecraft:stepped_column_cluster" => {
            let block = Provider::parse(&v["block"], read, palette)?;
            Ok(Feature::ColumnCluster(Arc::new(
                nether::ColumnCluster::parse(v, palette, block)?,
            )))
        }
        "minecraft:netherrack_replace_blobs" => Ok(Feature::ReplaceBlobs(Arc::new(
            nether::ReplaceBlobs::parse(v, palette)?,
        ))),
        "minecraft:random_neighbor_spread" => {
            let block = Provider::parse(&v["block"], read, palette)?;
            Ok(Feature::NeighborSpread(Arc::new(
                nether::NeighborSpread::parse(v, palette, block)?,
            )))
        }
        "minecraft:projected_random_patchy_square" => {
            let block = Provider::parse(&v["block"], read, palette)?;
            Ok(Feature::PatchySquare(Arc::new(
                nether::PatchySquare::parse(v, palette, block)?,
            )))
        }
        "minecraft:huge_fungus" => Ok(Feature::HugeFungus(Arc::new(nether::HugeFungus::parse(
            v, palette,
        )?))),
        "minecraft:end_island" => Ok(Feature::EndIsland(end::Blocks::load(palette)?)),
        "minecraft:end_platform" => Ok(Feature::EndPlatform(end::Blocks::load(palette)?)),
        "minecraft:end_gateway" => Ok(Feature::EndGateway(
            end::Blocks::load(palette)?,
            end::Gateway::parse(v)?,
        )),
        "minecraft:end_spike" => Ok(Feature::EndSpike(
            end::Blocks::load(palette)?,
            end::Spikes::parse(v)?,
        )),
        "minecraft:chorus_plant" => Ok(Feature::Chorus(end::Blocks::load(palette)?)),
        other => Err(format!("feature {other} is not supported")),
    }
}

/// `FeatureSorter.buildFeaturesPerStep`: общий порядок фич шага по всем
/// биомам — топологическая сортировка цепочек «фича → следующая в биоме».
/// Возвращает имена фич по шагам.
pub fn sort_features<'a>(sources: impl Iterator<Item = &'a [Vec<String>]>) -> Vec<Vec<String>> {
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut names: Vec<&str> = Vec::new();
    // Узел — `(шаг, номер фичи)`: так же их сравнивает `TreeMap` ванили.
    let mut edges: BTreeMap<(usize, usize), BTreeSet<(usize, usize)>> = BTreeMap::new();
    let mut max_step = 0;
    for steps in sources {
        max_step = max_step.max(steps.len());
        let mut list = Vec::new();
        for (step, feats) in steps.iter().enumerate() {
            for f in feats {
                let i = *index.entry(f.as_str()).or_insert_with(|| {
                    names.push(f.as_str());
                    names.len() - 1
                });
                list.push((step, i));
            }
        }
        for (k, node) in list.iter().enumerate() {
            let set = edges.entry(*node).or_default();
            if let Some(next) = list.get(k + 1) {
                set.insert(*next);
            }
        }
    }
    let mut discovered = BTreeSet::new();
    let mut sorted = Vec::new();
    fn dfs(
        edges: &BTreeMap<(usize, usize), BTreeSet<(usize, usize)>>,
        discovered: &mut BTreeSet<(usize, usize)>,
        visiting: &mut BTreeSet<(usize, usize)>,
        out: &mut Vec<(usize, usize)>,
        node: (usize, usize),
    ) {
        if discovered.contains(&node) || !visiting.insert(node) {
            return;
        }
        if let Some(next) = edges.get(&node) {
            for &n in next {
                dfs(edges, discovered, visiting, out, n);
            }
        }
        visiting.remove(&node);
        discovered.insert(node);
        out.push(node);
    }
    for &node in edges.keys() {
        dfs(
            &edges,
            &mut discovered,
            &mut BTreeSet::new(),
            &mut sorted,
            node,
        );
    }
    sorted.reverse();
    (0..max_step)
        .map(|step| {
            sorted
                .iter()
                .filter(|n| n.0 == step)
                .map(|n| names[n.1].to_owned())
                .collect()
        })
        .collect()
}

/// Чем кончилась постановка структуры или jigsaw из команды.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructurePlace {
    /// Куски записаны в уровень.
    Done,
    /// Имя есть, но сборка не дала кусков.
    Failed,
    /// Нет такого пула, разъёма или структуры.
    Missing,
    /// Часть коробки в незагруженных чанках: не записано ничего.
    Unloaded,
}

/// Configured feature в точку, без модификаторов размещения.
///
/// Сид уже смешан с позицией: повтор в том же месте даёт то же дерево.
/// `Ok(false)` — фича отказала (`TreeFeature` и `simple_block` так умеют).
// Аргументы — контекст `WorldGenLevel` и границы измерения; сигнатура общая
// для всех вызовов размещения фич.
#[allow(clippy::too_many_arguments)]
pub fn place_configured(
    data_dir: &Path,
    palette: &mut Palette,
    id: &str,
    level: &mut dyn Level,
    origin: [i32; 3],
    seed: i64,
    min_y: i32,
    height: i32,
) -> Result<bool, String> {
    let read = |dir: &str, name: &str| -> Result<Value, String> {
        let path = crate::worldgen_file(data_dir, dir, name)
            .ok_or_else(|| format!("{dir} {name}: invalid id"))?;
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    };
    let value = read("feature", id)?;
    let feature = parse_feature(&value, &read, palette, min_y, height, data_dir)?;
    let features = Features {
        steps: Vec::new(),
        by_biome: HashMap::new(),
        has: HashMap::new(),
        names: Vec::new(),
        failures: Vec::new(),
        palette: palette.clone(),
        seed,
        min_y,
        structures: None,
        keep_jigsaws: false,
    };
    let mut rng = Worldgen::new(seed);
    Ok(features.feature(level, &feature, &mut rng, origin))
}

/// `/place structure`: чанк позиции — чанк старта, высота — поверхность
/// уже загруженного мира, биом считается подходящим. Сетка спавна не
/// проверяется. Пишутся все куски коробки, не один чанк.
#[allow(clippy::too_many_arguments)]
pub fn place_structure(
    data_dir: &Path,
    palette: &mut Palette,
    name: &str,
    level: &mut dyn Level,
    chunk_x: i32,
    chunk_z: i32,
    seed: i64,
    min_y: i32,
    height: i32,
    sea_level: i32,
    surface: &dyn Fn(i32, i32) -> i32,
) -> Result<StructurePlace, String> {
    let loaded = structure::Structures::command_load(data_dir, palette, min_y, height)?;
    Ok(loaded.command_structure(
        name, chunk_x, chunk_z, level, palette, seed, min_y, height, sea_level, surface,
    ))
}

/// `/place jigsaw`: случайный элемент пула сдвигается так, чтобы разъём
/// `target` встал в точку. Дети — тот же обход, глубина аргумента, без
/// проекции на рельеф и без алиасов, предел 128.
#[allow(clippy::too_many_arguments)]
pub fn place_jigsaw(
    data_dir: &Path,
    palette: &mut Palette,
    pool: &str,
    target: &str,
    depth: i32,
    at: [i32; 3],
    level: &mut dyn Level,
    seed: i64,
    min_y: i32,
    height: i32,
    sea_level: i32,
    surface: &dyn Fn(i32, i32) -> i32,
    keep_jigsaws: bool,
) -> Result<StructurePlace, String> {
    let loaded = structure::Structures::command_load(data_dir, palette, min_y, height)?;
    Ok(loaded.command_jigsaw(
        pool,
        target,
        depth,
        at,
        level,
        palette,
        seed,
        min_y,
        height,
        sea_level,
        surface,
        keep_jigsaws,
    ))
}

/// Мир-запись для тестов фич и структур: блоки в карте, сущности списком.
#[cfg(test)]
pub(crate) mod test_support {
    use super::{Heightmap, Level};
    use chunkwake_world::nbt::Compound;
    use std::collections::HashMap;

    pub(crate) struct RecordLevel {
        pub blocks: HashMap<[i32; 3], u32>,
        pub entities: Vec<Compound>,
        pub block_entities: Vec<([i32; 3], String, Compound)>,
        pub min_y: i32,
        pub height: i32,
        pub sea_level: i32,
        pub air: u32,
        pub floor: i32,
    }

    impl RecordLevel {
        pub(crate) fn air(min_y: i32, height: i32, sea_level: i32, air: u32) -> Self {
            Self {
                blocks: HashMap::new(),
                entities: Vec::new(),
                block_entities: Vec::new(),
                min_y,
                height,
                sea_level,
                air,
                floor: 64,
            }
        }

        pub(crate) fn ids(&self) -> Vec<&str> {
            self.entities
                .iter()
                .filter_map(|n| n.get("id").and_then(|t| t.as_str()))
                .collect()
        }
    }

    impl Level for RecordLevel {
        fn min_y(&self) -> i32 {
            self.min_y
        }
        fn height(&self) -> i32 {
            self.height
        }
        fn get(&self, x: i32, y: i32, z: i32) -> u32 {
            self.blocks.get(&[x, y, z]).copied().unwrap_or(self.air)
        }
        fn set(&mut self, x: i32, y: i32, z: i32, state: u32) {
            self.blocks.insert([x, y, z], state);
        }
        fn can_write(&self, x: i32, z: i32) -> bool {
            x.abs() < 30_000_000 && z.abs() < 30_000_000
        }
        fn surface(&self, _kind: Heightmap, _x: i32, _z: i32) -> i32 {
            self.floor
        }
        fn sea_level(&self) -> i32 {
            self.sea_level
        }
        fn biome(&self, _x: i32, _y: i32, _z: i32) -> u32 {
            0
        }
        fn set_block_entity(&mut self, x: i32, y: i32, z: i32, id: &str, nbt: Compound) {
            self.block_entities.push(([x, y, z], id.to_owned(), nbt));
        }
        fn add_entity(&mut self, nbt: Compound) {
            self.entities.push(nbt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawner_nbt_has_defaults_and_entity() {
        use chunkwake_world::nbt::Tag;
        let plain = spawner_nbt(None);
        assert!(!plain.contains_key("SpawnData"));
        assert_eq!(plain.get("SpawnPotentials"), Some(&Tag::List(Vec::new())));
        assert_eq!(plain.get("Delay"), Some(&Tag::Short(20)));
        assert_eq!(plain.get("MaxSpawnDelay"), Some(&Tag::Short(800)));
        assert!(!plain.contains_key("Paper.Delay"));
        assert!(!plain.contains_key("Paper.MinSpawnDelay"));
        assert!(!plain.contains_key("Paper.MaxSpawnDelay"));
        let blaze = spawner_nbt(Some("minecraft:blaze"));
        let data = blaze
            .get("SpawnData")
            .and_then(Tag::as_compound)
            .expect("SpawnData");
        let entity = data
            .get("entity")
            .and_then(Tag::as_compound)
            .expect("entity");
        assert_eq!(
            entity.get("id").and_then(Tag::as_str),
            Some("minecraft:blaze")
        );
        assert_eq!(blaze.get("SpawnPotentials"), Some(&Tag::List(Vec::new())));
    }

    #[test]
    fn sorter_merges_chains() {
        let s = |v: &[&[&str]]| -> Vec<Vec<String>> {
            v.iter()
                .map(|x| x.iter().map(|s| s.to_string()).collect())
                .collect()
        };
        let a = s(&[&["a", "c"], &["x"]]);
        let b = s(&[&["a", "b", "c"]]);
        let out = sort_features([a.as_slice(), b.as_slice()].into_iter());
        assert_eq!(out[0], vec!["a", "b", "c"]);
        assert_eq!(out[1], vec!["x"]);
    }

    /// `light.csv`: маска прочных граней — шестой столбец, а не седьмой
    /// (`isSolid`). Полный блок должен держать все шесть сторон, а стена —
    /// соединяться с ним, как в `WallBlock.sideUpdate`.
    #[test]
    fn wall_connects_to_sturdy_full_block() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        let pal = Palette::new(&data, &blocks.states(), &state);
        let planks = pal.defaults["minecraft:dark_oak_planks"];
        for face in 0..6 {
            assert!(pal.sturdy(planks, face), "грань {face}");
        }
        let wall = pal.defaults["minecraft:cobblestone_wall"];
        let air = pal.defaults["minecraft:air"];
        let updates = crate::feature::mineshaft::wall_updates(&pal, &[[0, 64, 0]], |x, y, z| {
            Some(match (x, y, z) {
                (0, 64, 0) => wall,
                (1, 64, 0) => planks,
                _ => air,
            })
        });
        assert_eq!(updates.len(), 1, "{updates:?}");
        let updated = updates[0].1;
        assert_eq!(pal.prop(updated, "east"), Some("low"));
        assert_eq!(pal.prop(updated, "west"), Some("none"));
        assert_eq!(pal.prop(updated, "up"), Some("true"));
    }

    /// Декорация не должна молча откатываться: каждая фича биомов
    /// оверворлда разбирается. `CHUNKWAKE_DATA` — каталог `generated/26.3`;
    /// без него тест пропускается.
    /// Фичи и структуры Ада и Края разбираются без отказов.
    #[test]
    fn other_dimension_features_parse() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let registries = chunkwake_data::registries::RegistryData::load(&data).unwrap();
        let biome_ids: HashMap<String, u32> = registries
            .synchronized
            .iter()
            .find(|r| r.name == "worldgen/biome")
            .map(|r| {
                r.entries
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.clone(), i as u32))
                    .collect()
            })
            .unwrap_or_default();
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        for settings in ["minecraft:nether", "minecraft:end"] {
            let mut noise = crate::Generator::load_settings(&data, 1, None, settings).unwrap();
            noise.bind_biomes(biome_ids.clone());
            let features = Features::load(
                &data,
                Palette::new(&data, &blocks.states(), &state),
                &noise.feature_biomes(),
                &biome_ids,
                1,
                noise.min_y,
                noise.height,
            )
            .unwrap();
            assert!(
                features.failures().is_empty(),
                "{settings}: отказы {:?}",
                features.failures()
            );
            let (done, all) = features.coverage();
            assert_eq!(done, all, "{settings}: {done} из {all}");
        }
    }

    /// Сдвиг по раскладке даёт то же состояние, что и перебор, на всех
    /// состояниях, свойствах и значениях.
    #[test]
    fn with_prop_layout_matches_scan() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        let pal = Palette::new(&data, &blocks.states(), &state);
        let laid = pal.layouts.iter().filter(|l| l.is_some()).count();
        assert!(
            laid * 10 > pal.layouts.len() * 9,
            "раскладок {laid} из {}",
            pal.layouts.len()
        );
        for (b, list) in pal.by_block.iter().enumerate() {
            let Some(layout) = &pal.layouts[b] else {
                continue;
            };
            for &s in list {
                for (key, values, _) in layout {
                    for v in values.iter().map(String::as_str).chain(["nope"]) {
                        assert_eq!(
                            pal.with_prop(s, key, v),
                            pal.with_prop_scan(s, key, v),
                            "{s} {key}={v}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn overworld_features_parse() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let registries = chunkwake_data::registries::RegistryData::load(&data).unwrap();
        let biome_ids: HashMap<String, u32> = registries
            .synchronized
            .iter()
            .find(|r| r.name == "worldgen/biome")
            .map(|r| {
                r.entries
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.clone(), i as u32))
                    .collect()
            })
            .unwrap_or_default();
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let mut noise = crate::Generator::load_with_version(&data, 1, None).unwrap();
        noise.bind_biomes(biome_ids.clone());
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        let features = Features::load(
            &data,
            Palette::new(&data, &blocks.states(), &state),
            &noise.biome_order(),
            &biome_ids,
            1,
            noise.min_y,
            noise.height,
        )
        .unwrap();
        assert!(
            features.failures().is_empty(),
            "фичи без причины: {:?}",
            features.failures()
        );
        let (done, all) = features.coverage();
        assert_eq!(done, all, "{done} из {all}");
        // Разных фич в 57 биомах верхнего мира 26.4.1.
        assert_eq!(all, 197);
        let structures = features.structures().expect("structures");
        assert_eq!(structures.structure_count(), 48);
        assert_eq!(
            structures.feature_seed("minecraft:village_plains"),
            Some((4, 40))
        );
        assert_eq!(
            structures.feature_seed("minecraft:pillager_outpost"),
            Some((4, 27))
        );
        assert_eq!(
            structures.feature_seed("minecraft:abandoned_camp_forest"),
            Some((4, 5))
        );
        assert_eq!(
            structures.feature_seed("minecraft:desert_pyramid"),
            Some((4, 19))
        );
        assert_eq!(
            structures.feature_seed("minecraft:jungle_pyramid"),
            Some((4, 22))
        );
        assert_eq!(structures.feature_seed("minecraft:igloo"), Some((4, 21)));
        assert_eq!(
            structures.feature_seed("minecraft:shipwreck"),
            Some((4, 35))
        );
        assert_eq!(
            structures.feature_seed("minecraft:shipwreck_beached"),
            Some((4, 36))
        );
        assert_eq!(
            structures.feature_seed("minecraft:swamp_hut"),
            Some((4, 38))
        );
        assert_eq!(structures.feature_seed("minecraft:mineshaft"), Some((3, 1)));
        assert_eq!(
            structures.feature_seed("minecraft:mineshaft_mesa"),
            Some((3, 2))
        );
        assert_eq!(structures.feature_seed("minecraft:monument"), Some((4, 24)));
        assert_eq!(
            structures.feature_seed("minecraft:stronghold"),
            Some((4, 37))
        );
        assert_eq!(
            structures.feature_seed("minecraft:trial_chambers"),
            Some((3, 4))
        );
        assert_eq!(
            structures.feature_seed("minecraft:ocean_ruin_cold"),
            Some((4, 25))
        );
        assert_eq!(
            structures.feature_seed("minecraft:ocean_ruin_warm"),
            Some((4, 26))
        );
        assert_eq!(
            structures.feature_seed("minecraft:ruined_portal"),
            Some((4, 28))
        );
        assert_eq!(
            structures.feature_seed("minecraft:ruined_portal_swamp"),
            Some((4, 34))
        );
    }

    #[test]
    fn runtime_trees_parse_26_3() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        let trees = RuntimeTrees::load(&data, &blocks.states(), &state, -64, 384).unwrap();
        for name in ["oak_bees_005", "azalea_tree", "grass", "flower_plain"] {
            assert!(trees.trees.contains_key(name), "{name}");
        }
        // Каждая фича `CraftTreeType.toFeature` готова без чтения с диска.
        for name in [
            "oak",
            "fancy_oak",
            "spruce",
            "pine",
            "mega_spruce",
            "mega_pine",
            "birch",
            "super_birch_bees_0002",
            "mega_jungle_tree",
            "jungle_tree_no_vine",
            "jungle_tree",
            "jungle_bush",
            "huge_red_mushroom",
            "huge_brown_mushroom",
            "swamp_oak",
            "acacia",
            "dark_oak",
            "crimson_fungus",
            "crimson_fungus_planted",
            "warped_fungus",
            "warped_fungus_planted",
            "azalea_tree",
            "mangrove",
            "tall_mangrove",
            "cherry",
            "pale_oak",
            "pale_oak_creaking",
            "red_poplar",
            "orange_poplar",
            "yellow_poplar",
        ] {
            assert!(trees.trees.contains_key(name), "{name}");
        }
        assert_eq!(trees.flowers("minecraft:plains"), ["flower_plain"]);
        assert_eq!(
            trees.flowers("minecraft:meadow"),
            ["flower_meadow", "wildflower"]
        );
        assert!(trees.flowers("minecraft:nether_wastes").is_empty());
        struct Flat {
            air: u32,
            dirt: u32,
            placed: HashMap<[i32; 3], u32>,
        }
        impl Level for Flat {
            fn min_y(&self) -> i32 {
                -64
            }
            fn height(&self) -> i32 {
                384
            }
            fn get(&self, x: i32, y: i32, z: i32) -> u32 {
                self.placed.get(&[x, y, z]).copied().unwrap_or(if y == 63 {
                    self.dirt
                } else {
                    self.air
                })
            }
            fn set(&mut self, x: i32, y: i32, z: i32, value: u32) {
                self.placed.insert([x, y, z], value);
            }
            fn can_write(&self, _x: i32, _z: i32) -> bool {
                true
            }
            fn surface(&self, _kind: Heightmap, _x: i32, _z: i32) -> i32 {
                64
            }
            fn sea_level(&self) -> i32 {
                63
            }
            fn biome(&self, _x: i32, _y: i32, _z: i32) -> u32 {
                0
            }
        }
        let mut level = Flat {
            air: state("minecraft:air").unwrap(),
            dirt: state("minecraft:dirt").unwrap(),
            placed: HashMap::new(),
        };
        assert!(trees.place("oak", &mut level, [0, 64, 0], 12345));
        assert!(
            level
                .placed
                .values()
                .any(|&s| trees.features.palette.block_name(s) == Some("minecraft:oak_log"))
        );
        assert!(
            level
                .placed
                .values()
                .any(|&s| trees.features.palette.block_name(s) == Some("minecraft:oak_leaves"))
        );
        // Все саженцы 26.3 растут своим configured tree feature.
        for (name, wood) in [
            ("oak", "oak"),
            ("fancy_oak", "oak"),
            ("spruce", "spruce"),
            ("pine", "spruce"),
            ("mega_spruce", "spruce"),
            ("mega_pine", "spruce"),
            ("birch", "birch"),
            ("jungle_tree", "jungle"),
            ("mega_jungle_tree", "jungle"),
            ("acacia", "acacia"),
            ("dark_oak", "dark_oak"),
            ("cherry", "cherry"),
            ("pale_oak_bonemeal", "pale_oak"),
            ("mangrove", "mangrove"),
            ("tall_mangrove", "mangrove"),
            ("red_poplar", "poplar"),
            ("orange_poplar", "poplar"),
            ("yellow_poplar", "poplar"),
        ] {
            level.placed.clear();
            assert!(trees.place(name, &mut level, [0, 64, 0], 12345), "{name}");
            let log = format!("minecraft:{wood}_log");
            assert!(
                level
                    .placed
                    .values()
                    .any(|&s| trees.features.palette.block_name(s) == Some(log.as_str())),
                "{name}: нет {log}"
            );
        }
    }
}
