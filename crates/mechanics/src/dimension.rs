//! Измерения и динамические миры: ключи, окружения и реестр слотов.

use std::sync::Mutex;

/// Измерение мира: в ванили у каждого свой `ServerLevel` со своими чанками,
/// шаблоном и границами по Y. Здесь то же самое — [`DimState`] на измерение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dimension {
    Overworld,
    Nether,
    End,
    /// Динамический мир (`WorldCreator`): слот 3..; имя хранится в реестре.
    Custom(u8),
}

/// Слоты динамических миров по окружению: Normal, Nether, End. Обычных больше:
/// один плагин с мини-играми легко держит десяток.
pub const CUSTOM_PER_ENV: [usize; 3] = [32, 8, 8];

/// Всего динамических миров: Normal, Nether и End группами.
pub const CUSTOM_SLOTS: usize = CUSTOM_PER_ENV[0] + CUSTOM_PER_ENV[1] + CUSTOM_PER_ENV[2];

/// Индексы слотов окружения без [`CUSTOM_FIRST`].
pub fn custom_slots_of(environment: DynamicEnvironment) -> std::ops::Range<usize> {
    let index = environment.index();
    let start = CUSTOM_PER_ENV[..index].iter().sum();
    start..start + CUSTOM_PER_ENV[index]
}

/// Первый слот динамического мира (0..2 заняты ванильными).
pub const CUSTOM_FIRST: u8 = 3;

/// Занятый динамический слот: имя, окружение и тип мира.
#[derive(Clone, Copy, Debug)]
pub struct CustomWorld {
    pub key: &'static str,
    pub environment: DynamicEnvironment,
    pub world_type: DynamicWorldType,
    /// `generatorSettings` для записи в `data/chunkwake_world.json` мира.
    pub generator_settings: Option<&'static str>,
    /// Измерение объявлено датапаком (`dimension/<name>.json`): не
    /// записывается на диск и не выгружается плагинами.
    pub pack: bool,
}

/// Динамические миры: `None` — слот ещё не создан. Слоты сгруппированы по
/// окружению, потому что `DimSpec` (высота, небо, dimension_type) известен
/// только при сборке плана.
pub static CUSTOM_WORLDS: Mutex<Vec<Option<CustomWorld>>> = Mutex::new(Vec::new());

/// Слоты обычного окружения для типа мира, чей пресет датапак перевёл на
/// другой `dimension_type`: высота и небо у них свои, общие слоты не годятся.
static TYPE_SLOTS: Mutex<Vec<(DynamicWorldType, std::ops::Range<usize>)>> = Mutex::new(Vec::new());

/// Миров на один такой тип.
const PER_TYPE: usize = 8;

/// Выделить слоты типу мира (идемпотентно). Пусто — слоты кончились.
pub fn register_type_slots(world_type: DynamicWorldType) -> Vec<Dimension> {
    init_custom_slots();
    let mut worlds = CUSTOM_WORLDS.lock().unwrap();
    let mut types = TYPE_SLOTS.lock().unwrap();
    let known = types.iter().find(|(t, _)| *t == world_type);
    let range = match known.map(|(_, range)| range.clone()) {
        Some(range) => range,
        None => {
            let range = worlds.len()..worlds.len() + PER_TYPE;
            if range.end + CUSTOM_FIRST as usize > u8::MAX as usize {
                return Vec::new();
            }
            worlds.resize(range.end, None);
            types.push((world_type, range.clone()));
            range
        }
    };
    range
        .map(|index| Dimension::Custom(index as u8 + CUSTOM_FIRST))
        .collect()
}

/// Слоты, из которых берётся мир с таким окружением и типом.
fn slots_for(
    environment: DynamicEnvironment,
    world_type: DynamicWorldType,
) -> std::ops::Range<usize> {
    if environment == DynamicEnvironment::Normal
        && let Some((_, range)) = TYPE_SLOTS
            .lock()
            .unwrap()
            .iter()
            .find(|(t, _)| *t == world_type)
    {
        return range.clone();
    }
    custom_slots_of(environment)
}

/// Выделить слоты под динамические миры (идемпотентно).
pub fn init_custom_slots() {
    let mut worlds = CUSTOM_WORLDS.lock().unwrap();
    if worlds.len() < CUSTOM_SLOTS {
        worlds.resize(CUSTOM_SLOTS, None);
    }
}

/// Информация о динамическом мире по слоту.
pub fn custom_world(slot: u8) -> Option<CustomWorld> {
    let worlds = CUSTOM_WORLDS.lock().unwrap();
    let index = slot.checked_sub(CUSTOM_FIRST)? as usize;
    worlds.get(index).copied().flatten()
}

/// Имя динамического мира по слоту.
pub fn custom_name(slot: u8) -> Option<&'static str> {
    custom_world(slot).map(|world| world.key)
}

/// Окружение динамического мира по слоту.
pub fn custom_environment(slot: u8) -> Option<DynamicEnvironment> {
    custom_world(slot).map(|world| world.environment)
}

/// Тип динамического мира по слоту.
pub fn custom_world_type(slot: u8) -> Option<DynamicWorldType> {
    custom_world(slot).map(|world| world.world_type)
}

/// Слот уже занятого мира с этим именем (в любом окружении).
pub fn find_custom_slot(key: &str) -> Option<u8> {
    init_custom_slots();
    let worlds = CUSTOM_WORLDS.lock().unwrap();
    worlds
        .iter()
        .position(|world| world.is_some_and(|world| world.key == key))
        .map(|index| index as u8 + CUSTOM_FIRST)
}

/// Занять свободный слот нужного окружения и сразу записать в него мир:
/// между выбором слота и записью имени другой поток не получит тот же слот.
pub fn reserve_custom_slot(
    key: &str,
    environment: DynamicEnvironment,
    world_type: DynamicWorldType,
    generator_settings: Option<&str>,
) -> Option<u8> {
    init_custom_slots();
    let mut worlds = CUSTOM_WORLDS.lock().unwrap();
    let index = slots_for(environment, world_type).find(|&index| worlds[index].is_none())?;
    // `'static` — только у занятого слота: неудачный вызов не течёт.
    worlds[index] = Some(CustomWorld {
        key: Box::leak(key.to_owned().into_boxed_str()),
        environment,
        world_type,
        generator_settings: generator_settings
            .map(|settings| &*Box::leak(settings.to_owned().into_boxed_str())),
        pack: false,
    });
    Some(index as u8 + CUSTOM_FIRST)
}

/// Зарегистрировать измерение из датапака в слотах после `WorldCreator`.
/// Возвращает `None`, если имя уже занято другим измерением или слоты
/// кончились (`Dimension::Custom` хранит `u8`). Повторный вызов с тем же
/// ключом возвращает тот же слот.
pub fn register_pack_dimension(key: &str, environment: DynamicEnvironment) -> Option<Dimension> {
    init_custom_slots();
    let mut worlds = CUSTOM_WORLDS.lock().unwrap();
    if let Some(index) = worlds
        .iter()
        .position(|world| world.is_some_and(|world| world.key == key))
    {
        if !worlds[index].is_some_and(|world| world.pack) {
            return None;
        }
        let slot = u8::try_from(index.checked_add(CUSTOM_FIRST as usize)?).ok()?;
        return Some(Dimension::Custom(slot));
    }
    let types = TYPE_SLOTS.lock().unwrap();
    let index = (CUSTOM_SLOTS..worlds.len())
        .find(|index| worlds[*index].is_none() && !types.iter().any(|(_, r)| r.contains(index)))
        .unwrap_or(worlds.len());
    let slot = u8::try_from(index.checked_add(CUSTOM_FIRST as usize)?).ok()?;
    if index >= worlds.len() {
        worlds.resize(index + 1, None);
    }
    worlds[index] = Some(CustomWorld {
        key: Box::leak(key.to_owned().into_boxed_str()),
        environment,
        world_type: DynamicWorldType::Normal,
        generator_settings: None,
        pack: true,
    });
    Some(Dimension::Custom(slot))
}

pub fn custom_is_pack(slot: u8) -> bool {
    custom_world(slot).is_some_and(|world| world.pack)
}

#[chunkwake_units::own_unit]
impl Dimension {
    /// Ключ, которым измерение зовётся в ванили и в реестре `dimension_type`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Overworld => "minecraft:overworld",
            Self::Nether => "minecraft:the_nether",
            Self::End => "minecraft:the_end",
            Self::Custom(slot) => custom_name(slot).unwrap_or("chunkwake:dynamic"),
        }
    }

    /// Чьи часы и погода действуют в этом мире. У мира плагина свои, как в
    /// Paper; ванильные измерения и измерения датапаков делят общие.
    pub fn sky_home(self) -> Self {
        match self {
            Self::Custom(slot) if !custom_is_pack(slot) => self,
            _ => Self::Overworld,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "minecraft:overworld" | "overworld" => Self::Overworld,
            "minecraft:the_nether" | "the_nether" | "nether" => Self::Nether,
            "minecraft:the_end" | "the_end" | "end" => Self::End,
            _ => Self::Custom(find_custom_slot(key)?),
        })
    }

    /// Номер измерения в числовых вызовах моста: 0..2 ванильные, дальше слот.
    pub fn plugin_id(self) -> i32 {
        match self {
            Self::Overworld => 0,
            Self::Nether => 1,
            Self::End => 2,
            Self::Custom(slot) => i32::from(slot),
        }
    }

    /// Обратное к [`Self::plugin_id`].
    pub fn from_plugin_id(id: i32) -> Option<Self> {
        Some(match id {
            0 => Self::Overworld,
            1 => Self::Nether,
            2 => Self::End,
            _ => Self::Custom(u8::try_from(id).ok()?),
        })
    }

    /// Окружение измерения: у динамического мира — из `WorldCreator`.
    pub fn environment(self) -> DynamicEnvironment {
        match self {
            Self::Overworld => DynamicEnvironment::Normal,
            Self::Nether => DynamicEnvironment::Nether,
            Self::End => DynamicEnvironment::End,
            Self::Custom(slot) => custom_environment(slot).unwrap_or_default(),
        }
    }

    /// Тип мира (`World.getWorldType`): у динамического — из `WorldCreator`.
    pub fn world_type(self) -> DynamicWorldType {
        match self {
            Self::Custom(slot) => custom_world_type(slot).unwrap_or_default(),
            _ => DynamicWorldType::Normal,
        }
    }

    /// Номер для `PlayPlan::active`: активное измерение читается на каждом
    /// `sim()`/`dim_state()`, то есть сотни раз за тик, и мьютекс там дороже
    /// самого значения.
    pub fn slot(self) -> u8 {
        match self {
            Self::Overworld => 0,
            Self::Nether => 1,
            Self::End => 2,
            Self::Custom(slot) => slot,
        }
    }

    pub fn from_slot(slot: u8) -> Self {
        match slot {
            1 => Self::Nether,
            2 => Self::End,
            0..=2 => Self::Overworld,
            _ => Self::Custom(slot),
        }
    }

    /// Во сколько раз меняются координаты при переходе в Ад и обратно.
    ///
    /// `Level.NETHER_COORDINATE_SCALE`: оверворлд → Ад делит на 8, обратно
    /// умножает. У Края масштаб 1.
    pub fn coordinate_scale(self, to: Self) -> f64 {
        match (self.environment(), to.environment()) {
            (DynamicEnvironment::Normal, DynamicEnvironment::Nether) => 1.0 / 8.0,
            (DynamicEnvironment::Nether, DynamicEnvironment::Normal) => 8.0,
            _ => 1.0,
        }
    }
}

/// Окружение динамического мира (`WorldCreator.environment()`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DynamicEnvironment {
    #[default]
    Normal,
    Nether,
    End,
}

#[chunkwake_units::own_unit]
impl DynamicEnvironment {
    /// Имя `World.Environment` из Bukkit (`NORMAL`, `NETHER`, `THE_END`).
    pub fn from_bukkit(name: &str) -> Self {
        match name.trim().to_ascii_uppercase().as_str() {
            "NETHER" | "THE_NETHER" => Self::Nether,
            "THE_END" | "END" => Self::End,
            _ => Self::Normal,
        }
    }

    pub fn bukkit_name(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Nether => "NETHER",
            Self::End => "THE_END",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Normal => 0,
            Self::Nether => 1,
            Self::End => 2,
        }
    }
}

/// Тип мира (`WorldCreator.type()`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DynamicWorldType {
    #[default]
    Normal,
    Flat,
    LargeBiomes,
    Amplified,
    SingleBiomeSurface,
    DebugAllBlockStates,
}

#[chunkwake_units::own_unit]
impl DynamicWorldType {
    pub fn from_bukkit(name: &str) -> Self {
        match name.trim().to_ascii_uppercase().as_str() {
            "FLAT" => Self::Flat,
            "LARGE_BIOMES" => Self::LargeBiomes,
            "AMPLIFIED" => Self::Amplified,
            "SINGLE_BIOME_SURFACE" => Self::SingleBiomeSurface,
            "DEBUG_ALL_BLOCK_STATES" => Self::DebugAllBlockStates,
            _ => Self::Normal,
        }
    }

    pub fn bukkit_name(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Flat => "FLAT",
            Self::LargeBiomes => "LARGE_BIOMES",
            Self::Amplified => "AMPLIFIED",
            Self::SingleBiomeSurface => "SINGLE_BIOME_SURFACE",
            Self::DebugAllBlockStates => "DEBUG_ALL_BLOCK_STATES",
        }
    }
}

pub fn clear_custom_name(slot: u8) {
    let mut worlds = CUSTOM_WORLDS.lock().unwrap();
    if let Some(index) = slot.checked_sub(CUSTOM_FIRST).map(|s| s as usize)
        && let Some(entry) = worlds.get_mut(index)
    {
        *entry = None;
    }
}
