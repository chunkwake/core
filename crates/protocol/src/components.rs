//! Компоненты предметов сверх износа: чары, имя, описание.
//!
//! Стопка остаётся `Copy`: набор компонентов хранится один раз в общей
//! таблице, а в [`crate::inventory::Stack::extra`] — его номер (0 — нет).

use crate::inventory::{Slot, Stack};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

/// Неразобранный хвост `DataComponentPatch`: байты от id первого неизвестного
/// компонента до конца добавленных и их количество.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RawTail {
    pub bytes: Vec<u8>,
    pub added: i32,
}

/// `minecraft:custom_model_data`: четыре списка. `floats` хранит биты `f32`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CustomModelData {
    pub floats: Vec<u32>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub colors: Vec<i32>,
}

impl CustomModelData {
    pub const MAX: usize = 256;

    /// Старый целочисленный `ItemMeta`: один float.
    pub fn from_legacy(n: i32) -> Self {
        Self {
            floats: vec![(n as f32).to_bits()],
            flags: Vec::new(),
            strings: Vec::new(),
            colors: Vec::new(),
        }
    }

    /// `floats[0]`, усечённый до целого, как раньше читал `ItemMeta`.
    pub fn legacy_int(&self) -> Option<i32> {
        let bits = *self.floats.first()?;
        let value = f32::from_bits(bits);
        value.is_finite().then_some(value as i32)
    }

    /// Один целый float и пустые остальные списки — прежняя строка состояния.
    pub fn is_legacy_int(&self) -> bool {
        self.flags.is_empty()
            && self.strings.is_empty()
            && self.colors.is_empty()
            && self.floats.len() == 1
            && self
                .legacy_int()
                .is_some_and(|n| (n as f32).to_bits() == self.floats[0])
    }

    pub fn is_empty(&self) -> bool {
        self.floats.is_empty()
            && self.flags.is_empty()
            && self.strings.is_empty()
            && self.colors.is_empty()
    }
}

/// Компоненты одной стопки. Имя и строки описания — текст в JSON (Adventure).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Extra {
    /// `(сетевой ID чара, уровень)` в порядке добавления.
    pub enchantments: Vec<(i32, i32)>,
    /// Чары, хранимые зачарованной книгой (`stored_enchantments`).
    pub stored: Vec<(i32, i32)>,
    pub custom_name: Option<String>,
    /// `minecraft:repair_cost`: штраф за предыдущие работы на наковальне.
    pub repair_cost: i32,
    /// `minecraft:trim`: сетевые ID материала и узора.
    pub trim: Option<(i32, i32)>,
    /// Слои знамени: сетевой ID узора и ID цвета.
    pub banner_patterns: Vec<(i32, i32)>,
    /// `minecraft:base_color`: цвет основы знамени/щита (`DyeColor`).
    pub base_color: Option<i32>,
    /// Число страниц книги (для лектора): по [`Extra::book`] или по сырому патчу.
    pub book_pages: Option<i32>,
    /// `writable_book_content` или `written_book_content`.
    pub book: Option<Book>,
    pub lore: Vec<String>,
    /// Сырой патч компонентов с провода, если в нём было что-то кроме известных
    /// (зелья и прочее). Пишется как есть, чтобы клиент не терял состав.
    pub raw: Option<Vec<u8>>,
    /// Неразобранный хвост патча: байты от первого неизвестного компонента
    /// (включая его id) до конца списка добавленных и число компонентов.
    /// Позволяет переписать известные поля (например, книгу), не теряя
    /// неизвестные компоненты после них.
    pub raw_tail: Option<RawTail>,
    /// `custom_data`: сетевой NBT (безымянный корневой compound), в т. ч.
    /// `PublicBukkitValues` плагинов (`PersistentDataContainer`).
    pub custom_data: Option<Vec<u8>>,
    /// `minecraft:charged_projectiles`: чем заряжен арбалет.
    pub charged: Vec<Stack>,
    /// `minecraft:container`: содержимое шалкер-ящика по слотам. Шалкеры
    /// в шалкеры не кладутся, поэтому вложенность ограничена одним уровнем.
    pub container: Vec<Slot>,
    /// Хвост командного `item_stack`, который не лёг в известные поля
    /// (`minecraft:potion_contents` и прочее). В патч клиента не пишется:
    /// сырой `raw` заменил бы уже разобранные чары и имя.
    pub rest: Option<String>,
    /// `minecraft:map_id`: номер карты (`data/minecraft/maps/<id>.dat`).
    pub map_id: Option<i32>,
    /// `minecraft:map_post_processing` у результата стола картографа:
    /// 0 — `LOCK`, 1 — `SCALE`. Снимается, как только стопку забрали.
    pub map_post_processing: Option<u8>,
    /// `minecraft:dyed_color`: RGB кожи/брони.
    pub dyed_color: Option<i32>,
    /// `minecraft:item_name`: imya predmeta (text component).
    pub item_name: Option<String>,
    /// `minecraft:item_model`: model predmeta (resource location).
    pub item_model: Option<String>,
    /// `minecraft:tooltip_style`: stil podskazki.
    pub tooltip_style: Option<String>,
    /// `minecraft:note_block_sound`: звук головы над нотным блоком.
    pub note_block_sound: Option<String>,
    /// `minecraft:rarity`: 0 common, 1 uncommon, 2 rare, 3 epic.
    pub rarity: Option<u8>,
    /// `minecraft:lock`: `ItemPredicate` ключа в SNBT. Компонент не
    /// синхронизируется с клиентом, поэтому храним только на сервере.
    pub lock: Option<String>,
    /// `minecraft:container_loot`: `SeededContainerLoot` в SNBT
    /// (`{loot_table: "...", seed: N}`).
    pub container_loot: Option<String>,
    /// `minecraft:block_entity_data`: тип блок-сущности и NBT без `id`.
    pub block_entity_data: Option<BlockEntityData>,
    /// `minecraft:entity_data`: тип сущности и NBT без `id`.
    pub entity_data: Option<BlockEntityData>,
    /// `minecraft:hide_tooltip`: skryt podskazku.
    pub hide_tooltip: bool,
    /// `minecraft:tooltip_display.hidden_components`: id типов компонентов,
    /// которые клиент не показывает. Пустой список — прятать нечего.
    pub hidden_components: Vec<i32>,
    /// `minecraft:tooltip_display.split_lines` = false: не переносить длинные
    /// строки подсказки. Хранится отрицание, чтобы значение по умолчанию было 0.
    pub keep_long_lines: bool,
    /// `minecraft:enchantment_glint_override`: prinuditelnyy blesk.
    pub glint_override: Option<bool>,
    /// `minecraft:attribute_modifiers`: модификаторы атрибутов предмета.
    pub attribute_modifiers: Vec<AttributeModifier>,
    /// `minecraft:potion_contents.potion`: id в реестре зелий.
    pub potion: Option<i32>,
    /// `minecraft:potion_contents.custom_effects`: свои эффекты зелья.
    pub potion_effects: Vec<PotionEffect>,
    /// `minecraft:potion_contents.custom_color`: RGB, если задан вручную.
    pub potion_color: Option<i32>,
    /// `minecraft:suspicious_stew_effects`: эффекты подозрительного супа.
    pub suspicious: Vec<PotionEffect>,
    /// `minecraft:fireworks`: длительность полёта и взрывы.
    pub fireworks: Option<Fireworks>,
    /// `minecraft:firework_explosion`: взрыв звезды фейерверка.
    pub explosion: Option<Explosion>,
    /// `minecraft:instrument`: id инструмента (MusicInstrumentMeta).
    pub instrument: Option<i32>,
    /// `minecraft:custom_model_data`. Пустые списки не хранятся.
    pub custom_model_data: Option<CustomModelData>,
    /// `minecraft:unbreakable`: unit-компонент, важно только присутствие.
    pub unbreakable: bool,
    /// `minecraft:ominous_bottle_amplifier`: уровень Bad Omen, 0..=4.
    /// `None` — компонента нет; `Some(0)` — ванильный минимум.
    pub ominous_amplifier: Option<i32>,
    /// `minecraft:block_state`: свойства блока на предмете (`honey_level` → `"5"`).
    /// Ключи отсортированы. Пустой набор не хранится.
    pub block_state: Option<Vec<(String, String)>>,
    /// `minecraft:bees`: жильцы улья на предмете. Пустой список — компонента нет.
    pub bees: Vec<HiveBee>,
    /// `minecraft:sign_text_front`: лицевая сторона таблички на предмете.
    pub sign_front: Option<SignText>,
    /// `minecraft:sign_text_back`: оборотная сторона таблички на предмете.
    pub sign_back: Option<SignText>,
    /// `minecraft:bundle_contents`: стопки в мешке, с начала — самые новые.
    /// Пустой список — компонента нет. Выбранный индекс только на сервере
    /// (`-1` — ничего): в сеть и в JSON он не пишется.
    pub bundle: Vec<Stack>,
    pub bundle_selected: i32,
    /// `minecraft:recipes`: id рецептов на книге знаний. Пустой список — компонента нет.
    pub recipes: Vec<String>,
    /// `minecraft:profile`: чья голова. `None` — компонента нет.
    pub profile: Option<ItemProfile>,
    /// `minecraft:pot_decorations`: back, left, right, front.
    /// `None` у стороны — её нет. `None` у поля — компонента нет.
    pub pot_decorations: Option<[Option<i32>; 4]>,
    /// `minecraft:can_place_on`: на какие блоки предмет можно ставить в приключении.
    pub can_place_on: Option<AdventurePredicate>,
    /// `minecraft:can_break`: какие блоки можно ломать в приключении.
    pub can_break: Option<AdventurePredicate>,
    /// `minecraft:use_remainder`: что остаётся после использования вместо
    /// остатка из описания предмета. `None` — берётся описание.
    pub use_remainder: Option<Stack>,
    /// `minecraft:food`: сытость этой стопки вместо описания предмета.
    /// `None` — берётся описание, и без него предмет не еда.
    pub food: Option<FoodStats>,
    /// `minecraft:consumable`: время, анимация и эффекты этой стопки
    /// вместо описания. `None` — берётся описание.
    pub consumable: Option<Consumable>,
    /// `minecraft:use_cooldown`: перезарядка этой стопки вместо описания.
    /// `None` — берётся описание.
    pub use_cooldown: Option<UseCooldown>,
    /// `minecraft:death_protection`: эта стопка в руке спасает от смерти
    /// вместо описания. Пустой список эффектов тоже спасает. `None` — описание.
    pub death_protection: Option<Vec<ConsumeFx>>,
    /// `minecraft:tool`: скорость ломки, дроп и износ этой стопки вместо описания.
    /// `None` — берётся описание.
    pub tool: Option<ItemTool>,
    /// `minecraft:equippable`: слот и звук этой стопки вместо описания.
    /// `None` — берётся описание.
    pub equippable: Option<Equippable>,
    /// `minecraft:sulfur_cube_content`: проглоченный предмет в ведре куба.
    pub sulfur_content: Option<crate::inventory::Stack>,
    /// `minecraft:bucket_entity_data`: сетевой NBT (возраст и `age_locked`).
    pub bucket_entity: Option<Vec<u8>>,
    /// `minecraft:max_stack_size`: предел стопки вместо описания предмета.
    pub max_stack_size: Option<i32>,
    /// `minecraft:max_damage`: прочность вместо описания предмета.
    pub max_damage: Option<i32>,
    /// `minecraft:enchantable`: «зачаровываемость».
    pub enchantable: Option<i32>,
    /// `minecraft:glider`: unit-компонент (полёт как на элитрах).
    pub glider: bool,
    /// `minecraft:damage_resistant`: один тег `#…` или список типов урона.
    pub damage_resistant: Option<Vec<String>>,
    /// `minecraft:jukebox_playable`: ключ песни.
    pub jukebox_playable: Option<String>,
    /// `minecraft:lodestone_tracker`: компас на магнетит.
    pub lodestone: Option<Lodestone>,
    /// `minecraft:potion_contents.custom_name`.
    pub potion_name: Option<String>,
    /// Снятые компоненты предмета (`!minecraft:food`), по алфавиту.
    pub removed: Vec<String>,
    /// Компоненты, которых сервер не понимает: имя и SNBT значения, по имени.
    /// На диск и плагинам возвращаются как были.
    pub other: Vec<(String, String)>,
    /// Сетевой вид тех же компонентов: номер типа и тело.
    pub wire: Vec<(i32, Vec<u8>)>,
}

/// `LodestoneTracker`: цель (измерение и блок) и следить ли за магнетитом.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lodestone {
    pub target: Option<(String, [i32; 3])>,
    pub tracked: bool,
}

/// Предел стопки с учётом компонентов; `default` — из описания предмета.
pub fn max_stack(extra: u32, default: i32) -> i32 {
    if extra == 0 {
        return default;
    }
    let e = get(extra);
    e.max_stack_size.unwrap_or(
        if e.removed.iter().any(|n| n == "minecraft:max_stack_size") {
            1
        } else {
            default
        },
    )
}

/// Прочность с учётом компонентов; `default` — из описания предмета.
pub fn max_damage(extra: u32, default: i32) -> i32 {
    if extra == 0 {
        return default;
    }
    let e = get(extra);
    e.max_damage
        .unwrap_or(if e.removed.iter().any(|n| n == "minecraft:max_damage") {
            0
        } else {
            default
        })
}

/// `minecraft:food`. Насыщение хранится битами `f32`: `Extra` сравнивается по битам.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FoodStats {
    pub nutrition: i32,
    pub saturation_bits: u32,
    pub can_always_eat: bool,
}

impl FoodStats {
    pub fn saturation(self) -> f32 {
        f32::from_bits(self.saturation_bits)
    }
}

/// `minecraft:consumable`. Секунды — биты `f32`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Consumable {
    pub seconds_bits: u32,
    /// `ItemUseAnimation`: 0 none, 1 eat, 2 drink, … 11 spear.
    pub animation: u8,
    /// `None` — беззвучно.
    pub sound: Option<String>,
    pub particles: bool,
    pub effects: Vec<ConsumeFx>,
}

impl Consumable {
    pub const DEFAULT_SOUND: &'static str = "minecraft:entity.generic.eat";

    pub fn seconds(&self) -> f32 {
        f32::from_bits(self.seconds_bits)
    }

    /// Пустой составной тег: 1.6 с, анимация eat, частицы, без звука и эффектов.
    pub fn vanilla_default() -> Self {
        Self {
            seconds_bits: 1.6f32.to_bits(),
            animation: 1,
            sound: None,
            particles: true,
            effects: Vec::new(),
        }
    }
}

/// Один `on_consume_effects`. `kind` — protocol id типа.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConsumeFx {
    pub kind: u8,
    pub probability_bits: u32,
    pub apply: Vec<PotionEffect>,
    pub remove: Vec<String>,
    pub sound: Option<String>,
    pub diameter_bits: u32,
    pub directional: bool,
}

impl ConsumeFx {
    pub const APPLY: u8 = 0;
    pub const REMOVE: u8 = 1;
    pub const CLEAR: u8 = 2;
    pub const TELEPORT: u8 = 3;
    pub const SOUND: u8 = 4;

    pub fn probability(&self) -> f32 {
        f32::from_bits(self.probability_bits)
    }

    pub fn diameter(&self) -> f32 {
        f32::from_bits(self.diameter_bits)
    }
}

/// `minecraft:use_cooldown`. Секунды — биты `f32`. Группа `None` — id предмета.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UseCooldown {
    pub seconds_bits: u32,
    pub group: Option<String>,
}

impl UseCooldown {
    pub fn seconds(&self) -> f32 {
        f32::from_bits(self.seconds_bits)
    }

    /// `UseCooldown.ticks`: `(секунды * 20)` к нулю. Ноль — перезарядки нет.
    pub fn ticks(&self) -> Option<i32> {
        let ticks = (self.seconds() * 20.0) as i32;
        (ticks > 0).then_some(ticks)
    }
}

/// Свойство профиля (`textures` и подпись).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

/// `ResolvableProfile`: полное имя+uuid либо неполный профиль, плюс заплатка скина.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ItemProfile {
    pub name: Option<String>,
    pub id: Option<uuid::Uuid>,
    pub properties: Vec<ProfileProperty>,
    pub texture: Option<String>,
    pub cape: Option<String>,
    pub elytra: Option<String>,
    /// `true` — slim, `false` — wide. `None` — модель не задана.
    pub slim: Option<bool>,
}

/// Пчела внутри улья (`Bees.Bee`): данные сущности и сколько она уже сидит.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HiveBee {
    /// Сетевой номер вида сущности (`TypedEntityData.type`).
    pub kind: i32,
    /// Сетевой NBT `entity_data` без поля `id`: байт типа `10` и тело compound.
    pub entity: Vec<u8>,
    pub ticks_in_hive: i32,
    pub min_ticks_in_hive: i32,
}

/// ID `minecraft:dyed_color` в реестре компонентов; -1 — неизвестен.
pub static DYED_COLOR_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:pot_decorations` в реестре компонентов; -1 - неизвестен.
pub static POT_DECORATIONS_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:can_place_on` в реестре компонентов; -1 — неизвестен.
pub static CAN_PLACE_ON_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:can_break` в реестре компонентов; -1 — неизвестен.
pub static CAN_BREAK_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:use_remainder` в реестре компонентов; -1 — неизвестен.
pub static USE_REMAINDER_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:food` в реестре компонентов; -1 — неизвестен.
pub static FOOD_COMPONENT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:consumable` в реестре компонентов; -1 — неизвестен.
pub static CONSUMABLE_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:use_cooldown` в реестре компонентов; -1 — неизвестен.
pub static USE_COOLDOWN_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:death_protection` в реестре компонентов; -1 — неизвестен.
pub static DEATH_PROTECTION_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:tool` в реестре компонентов; -1 — неизвестен.
pub static TOOL_COMPONENT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// ID `minecraft:equippable` в реестре компонентов; -1 — неизвестен.
pub static EQUIPABLE_COMPONENT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);
/// `minecraft:sulfur_cube_content`.
pub static SULFUR_CUBE_CONTENT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:bucket_entity_data`.
pub static BUCKET_ENTITY_DATA_COMPONENT: AtomicI32 = AtomicI32::new(-1);

/// `minecraft:equippable`. `slot` — id `EquipmentSlot` на проводе.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Equippable {
    pub slot: u8,
    /// `None` — беззвучно.
    pub equip_sound: Option<String>,
    pub asset: Option<String>,
    pub camera_overlay: Option<String>,
    /// Набор типов сущностей: тег или список id.
    pub allowed: Option<BlockSet>,
    pub dispensable: bool,
    pub swappable: bool,
    pub damage_on_hurt: bool,
    pub equip_on_interact: bool,
    pub can_be_sheared: bool,
    /// `None` — беззвучно.
    pub shearing_sound: Option<String>,
}

impl Equippable {
    pub const DEFAULT_EQUIP_SOUND: &'static str = "minecraft:item.armor.equip_generic";
}

/// Id слота на проводе. Неизвестное имя — `None`.
pub fn equipment_slot_id(name: &str) -> Option<u8> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    Some(match name {
        "mainhand" => 0,
        "feet" => 1,
        "legs" => 2,
        "chest" => 3,
        "head" => 4,
        "offhand" => 5,
        "body" => 6,
        "saddle" => 7,
        _ => return None,
    })
}

/// Имя слота по id провода.
pub fn equipment_slot_name(id: u8) -> Option<&'static str> {
    Some(match id {
        0 => "mainhand",
        1 => "feet",
        2 => "legs",
        3 => "chest",
        4 => "head",
        5 => "offhand",
        6 => "body",
        7 => "saddle",
        _ => return None,
    })
}

/// Компонент заменяет описание. Неизвестный id слота ничего не надевает.
pub fn equip_slot_of(over: Option<u8>, defined: Option<&'static str>) -> Option<&'static str> {
    match over {
        Some(slot) => equipment_slot_name(slot),
        None => defined,
    }
}

/// `minecraft:tool`. Скорость — биты `f32`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemTool {
    pub default_speed_bits: u32,
    pub damage_per_block: i32,
    /// `can_destroy_blocks_in_creative`.
    pub creative: bool,
    pub rules: Vec<ItemToolRule>,
}

/// Одно правило `minecraft:tool`. `speed_bits` и `correct` — `None`, если поля нет.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemToolRule {
    pub blocks: BlockSet,
    pub speed_bits: Option<u32>,
    pub correct: Option<bool>,
}

/// Протокольные id блоков (`minecraft:stone` → id) для прямого `HolderSet`.
static BLOCK_PROTOCOL_IDS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, i32>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

static BLOCK_PROTOCOL_NAMES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<i32, String>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub fn set_block_protocol_ids(map: std::collections::HashMap<String, i32>) {
    let names = map.iter().map(|(name, id)| (*id, name.clone())).collect();
    if let Ok(mut guard) = BLOCK_PROTOCOL_IDS.lock() {
        *guard = map;
    }
    if let Ok(mut guard) = BLOCK_PROTOCOL_NAMES.lock() {
        *guard = names;
    }
}

pub fn block_protocol_id(name: &str) -> Option<i32> {
    BLOCK_PROTOCOL_IDS.lock().ok()?.get(name).copied()
}

pub fn block_protocol_name(id: i32) -> Option<String> {
    BLOCK_PROTOCOL_NAMES.lock().ok()?.get(&id).cloned()
}

/// `AdventureModePredicate`: список предикатов, достаточно одного совпадения.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AdventurePredicate {
    pub predicates: Vec<BlockExpect>,
}

/// Один `BlockPredicate` без NBT и компонентов: набор блоков и свойства.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockExpect {
    pub blocks: Option<BlockSet>,
    pub state: Vec<(String, StateExpect)>,
}

/// `HolderSet`: тег или прямой список блоков.
/// У блока с провода имя может быть пустым, id тогда уже известен.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BlockSet {
    Tag(String),
    Blocks(Vec<(String, i32)>),
}

/// Точное значение свойства или диапазон `min`/`max` (строки, как в кодеке).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StateExpect {
    Exact(String),
    Range(Option<String>, Option<String>),
}

/// `AdventureModePredicate.test`: любой предикат подходит.
/// Строка свойства живёт отдельно от имени ключа: её отдаёт мир, а не аргумент.
pub fn adventure_matches<'a>(
    pred: &AdventurePredicate,
    block: &str,
    block_id: Option<i32>,
    prop: impl Fn(&str) -> Option<&'a str>,
    in_tag: impl Fn(&str) -> bool,
) -> bool {
    pred.predicates
        .iter()
        .any(|expect| block_expect_matches(expect, block, block_id, &prop, &in_tag))
}

fn block_expect_matches<'a>(
    expect: &BlockExpect,
    block: &str,
    block_id: Option<i32>,
    prop: &impl Fn(&str) -> Option<&'a str>,
    in_tag: &impl Fn(&str) -> bool,
) -> bool {
    if let Some(set) = &expect.blocks {
        let hit = match set {
            BlockSet::Tag(tag) => in_tag(tag),
            BlockSet::Blocks(blocks) => blocks.iter().any(|(name, id)| {
                (!name.is_empty() && name == block) || (block_id.is_some_and(|have| *id == have))
            }),
        };
        if !hit {
            return false;
        }
    }
    expect.state.iter().all(|(key, expect)| {
        let Some(value) = prop(key) else {
            return false;
        };
        match expect {
            StateExpect::Exact(want) => value == want,
            StateExpect::Range(min, max) => in_state_range(value, min.as_deref(), max.as_deref()),
        }
    })
}

fn in_state_range(value: &str, min: Option<&str>, max: Option<&str>) -> bool {
    let below = |bound: &str| match (value.parse::<i64>(), bound.parse::<i64>()) {
        (Ok(value), Ok(bound)) => value < bound,
        _ => value < bound,
    };
    let above = |bound: &str| match (value.parse::<i64>(), bound.parse::<i64>()) {
        (Ok(value), Ok(bound)) => value > bound,
        _ => value > bound,
    };
    if min.is_some_and(below) {
        return false;
    }
    if max.is_some_and(above) {
        return false;
    }
    true
}

/// Строка с необязательной отфильтрованной версией (`Filterable<T>`).
/// `minecraft:fireworks`: длительность полёта и список взрывов.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Fireworks {
    pub flight: i32,
    pub explosions: Vec<Explosion>,
}

/// Один взрыв фейерверка (`FireworkExplosion`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Explosion {
    /// Позиция в enum `FireworkExplosion.Shape` 26.3: 0..4.
    pub shape: u8,
    pub colors: Vec<i32>,
    pub fade: Vec<i32>,
    pub trail: bool,
    pub twinkle: bool,
}

/// Свой эффект зелья (`MobEffectInstance` в `potion_contents`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PotionEffect {
    /// Сетевой id эффекта в реестре `mob_effect`.
    pub effect: i32,
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub show_particles: bool,
    pub show_icon: bool,
}

/// Модификатор атрибута (`AttributeModifier` в `attribute_modifiers`).
///
/// `amount_bits` — `f64::to_bits`: так `Extra` остаётся `Eq`/`Hash`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AttributeModifier {
    /// Ключ атрибута (`minecraft:generic.attack_damage`).
    pub attribute: String,
    /// Идентификатор модификатора (`minecraft:modifier` или UUID).
    pub id: String,
    pub amount_bits: u64,
    /// `add_value` / `add_multiplied_base` / `add_multiplied_total`.
    pub operation: String,
    /// Группа слотов (`mainhand`, `armor`, …); `None` — `any`.
    pub slot: Option<String>,
    /// Строка в подсказке.
    pub display: ModifierDisplay,
}

/// `ItemAttributeModifiers.Display`: что подсказка пишет о модификаторе.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModifierDisplay {
    #[default]
    Default,
    Hidden,
    /// Свой текст: компонент в JSON.
    Override(String),
}

pub type Filterable = (String, Option<String>);

/// `SignText`: четыре строки, необязательный фильтр, цвет красителя и свечение.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SignText {
    /// JSON текстового компонента, ровно четыре строки.
    pub messages: Vec<String>,
    /// `filtered_messages`, если отличаются от `messages`.
    pub filtered: Option<Vec<String>>,
    /// Имя из `DyeColor`, по умолчанию `black`.
    pub color: String,
    pub glowing: bool,
}

/// `minecraft:block_entity_data`: `TypedEntityData<BlockEntityType<?>>`.
/// `tag` — сетевой NBT compound без `id`, `kind` — id `block_entity_type`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockEntityData {
    pub kind: i32,
    pub tag: Vec<u8>,
}

/// Содержимое книги. У черновой (`writable_book_content`) страницы — простой
/// текст до 1024 символов, у подписанной (`written_book_content`) — текстовые
/// компоненты в JSON, плюс название, автор, поколение и флаг `resolved`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Book {
    pub written: bool,
    pub pages: Vec<Filterable>,
    pub title: Filterable,
    pub author: String,
    /// 0 — оригинал, 1 — копия, 2 — копия копии, 3 — потрёпанная.
    pub generation: i32,
    /// Компоненты страниц уже разрешены (`WrittenBookContent.resolveForItem`).
    pub resolved: bool,
}

impl Book {
    /// Черновик с этими страницами.
    pub fn writable(pages: Vec<Filterable>) -> Self {
        Book {
            pages,
            ..Book::default()
        }
    }

    /// Страниц для лектора: как у сырого патча, не меньше одной.
    pub fn page_count(&self) -> i32 {
        (self.pages.len().min(100) as i32).max(1)
    }
}

impl Extra {
    pub fn is_empty(&self) -> bool {
        self.enchantments.is_empty()
            && self.stored.is_empty()
            && self.custom_name.is_none()
            && self.repair_cost == 0
            && self.trim.is_none()
            && self.banner_patterns.is_empty()
            && self.base_color.is_none()
            && self.book_pages.is_none()
            && self.book.is_none()
            && self.lore.is_empty()
            && self.raw.is_none()
            && self.raw_tail.is_none()
            && self.custom_data.is_none()
            && self.charged.is_empty()
            && self.container.is_empty()
            && self.rest.is_none()
            && self.map_id.is_none()
            && self.map_post_processing.is_none()
            && self.dyed_color.is_none()
            && self.item_name.is_none()
            && self.item_model.is_none()
            && self.tooltip_style.is_none()
            && self.note_block_sound.is_none()
            && self.rarity.is_none()
            && self.lock.is_none()
            && self.container_loot.is_none()
            && self.block_entity_data.is_none()
            && self.entity_data.is_none()
            && !self.hide_tooltip
            && self.hidden_components.is_empty()
            && !self.keep_long_lines
            && self.glint_override.is_none()
            && self.attribute_modifiers.is_empty()
            && self.potion.is_none()
            && self.potion_effects.is_empty()
            && self.potion_color.is_none()
            && self.suspicious.is_empty()
            && self.fireworks.is_none()
            && self.explosion.is_none()
            && self.instrument.is_none()
            && self.custom_model_data.is_none()
            && !self.unbreakable
            && self.ominous_amplifier.is_none()
            && self.block_state.is_none()
            && self.bees.is_empty()
            && self.sign_front.is_none()
            && self.sign_back.is_none()
            && self.bundle.is_empty()
            && self.recipes.is_empty()
            && self.profile.is_none()
            && self.pot_decorations.is_none()
            && self.can_place_on.is_none()
            && self.can_break.is_none()
            && self.use_remainder.is_none()
            && self.food.is_none()
            && self.consumable.is_none()
            && self.use_cooldown.is_none()
            && self.death_protection.is_none()
            && self.tool.is_none()
            && self.equippable.is_none()
            && self.sulfur_content.is_none()
            && self.bucket_entity.is_none()
            && self.max_stack_size.is_none()
            && self.max_damage.is_none()
            && self.enchantable.is_none()
            && !self.glider
            && self.damage_resistant.is_none()
            && self.jukebox_playable.is_none()
            && self.lodestone.is_none()
            && self.potion_name.is_none()
            && self.removed.is_empty()
            && self.other.is_empty()
    }

    pub fn level(&self, enchantment: i32) -> i32 {
        self.enchantments
            .iter()
            .find(|e| e.0 == enchantment)
            .map_or(0, |e| e.1)
    }
}

#[derive(Default)]
struct Table {
    list: Vec<Arc<Extra>>,
    index: HashMap<Arc<Extra>, u32>,
}

fn table() -> &'static RwLock<Table> {
    static T: OnceLock<RwLock<Table>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// Номер набора компонентов (одинаковые наборы — один номер); пустой — 0.
pub fn intern(mut e: Extra) -> u32 {
    e.block_state = block_state_pairs(e.block_state.take().unwrap_or_default());
    if e.is_empty() {
        return 0;
    }
    // Один вид текста (ключи по порядку), чтобы одинаковые предметы складывались.
    let canon = |t: &mut String| {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
            *t = v.to_string();
        }
    };
    e.custom_name.iter_mut().for_each(canon);
    // `seed` у `SeededContainerLoot` — long и при 0 не пишется: вид один.
    e.container_loot
        .iter_mut()
        .for_each(crate::inventory::canon_container_loot);
    e.lore.iter_mut().for_each(canon);
    if let Some(book) = e.book.as_mut().filter(|b| b.written) {
        for (raw, filtered) in &mut book.pages {
            canon(raw);
            filtered.iter_mut().for_each(canon);
        }
    }
    e.enchantments.sort_unstable();
    e.stored.sort_unstable();
    e.removed.sort_unstable();
    e.removed.dedup();
    e.other.sort_unstable();
    e.wire.sort_unstable();
    while e.container.last() == Some(&None) {
        e.container.pop();
    }
    if let Some(&id) = table().read().unwrap().index.get(&e) {
        return id;
    }
    let mut t = table().write().unwrap();
    if let Some(&id) = t.index.get(&e) {
        return id;
    }
    let e = Arc::new(e);
    t.list.push(e.clone());
    let id = t.list.len() as u32;
    t.index.insert(e, id);
    id
}

/// Набор по номеру; для 0 — пустой.
pub fn get(id: u32) -> Arc<Extra> {
    if id == 0 {
        return Arc::default();
    }
    table()
        .read()
        .unwrap()
        .list
        .get(id as usize - 1)
        .cloned()
        .unwrap_or_default()
}

/// Номера компонентов в реестре `data_component_type` (ставятся при старте; -1 — нет).
pub static ENCHANTMENTS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static CUSTOM_NAME_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static LORE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static STORED_ENCHANTMENTS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static CUSTOM_DATA_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static CHARGED_PROJECTILES_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static CONTAINER_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static REPAIR_COST_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static TRIM_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static BANNER_PATTERNS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:base_color`: цвет основы знамени/щита.
pub static BASE_COLOR_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static WRITTEN_BOOK_CONTENT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static WRITABLE_BOOK_CONTENT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static FIREWORKS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static FIREWORK_EXPLOSION_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:sign_text_front` / `sign_text_back`.
pub static SIGN_TEXT_FRONT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static SIGN_TEXT_BACK_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:bundle_contents`.
pub static BUNDLE_CONTENTS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:recipes`: список рецептов на книге знаний.
pub static RECIPES_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:profile`: профиль головы игрока.
pub static PROFILE_COMPONENT: AtomicI32 = AtomicI32::new(-1);

/// Id рецепта с пространством имён. Без двоеточия — `minecraft:`.
pub fn recipe_id(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}
pub static MAP_ID_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static MAP_POST_PROCESSING_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:item_name`, `item_model`, `tooltip_style`, `hide_tooltip`,
/// `enchantment_glint_override`: компоненты внешнего вида предмета.
pub static ITEM_NAME_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static ITEM_MODEL_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static TOOLTIP_STYLE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:note_block_sound`: звук головы над нотным блоком.
pub static NOTE_BLOCK_SOUND_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:rarity`: редкость (цвет имени).
pub static RARITY_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static MAX_STACK_SIZE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static MAX_DAMAGE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static ENCHANTABLE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static GLIDER_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static DAMAGE_RESISTANT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static JUKEBOX_PLAYABLE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
pub static LODESTONE_TRACKER_COMPONENT: AtomicI32 = AtomicI32::new(-1);

static DAMAGE_TYPE_NAMES: OnceLock<Vec<String>> = OnceLock::new();
static JUKEBOX_SONG_NAMES: OnceLock<Vec<String>> = OnceLock::new();
static ITEM_TYPE_NAMES: OnceLock<Vec<String>> = OnceLock::new();

/// Синхронизируемый реестр `damage_type` по сетевому id.
pub fn set_damage_types(names: Vec<String>) {
    let _ = DAMAGE_TYPE_NAMES.set(names);
}

pub fn damage_type_name(id: i32) -> Option<&'static str> {
    let id = usize::try_from(id).ok()?;
    DAMAGE_TYPE_NAMES.get()?.get(id).map(String::as_str)
}

pub fn damage_type_id(name: &str) -> Option<i32> {
    Some(DAMAGE_TYPE_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

/// Синхронизируемый реестр `jukebox_song` по сетевому id.
pub fn set_jukebox_songs(names: Vec<String>) {
    let _ = JUKEBOX_SONG_NAMES.set(names);
}

pub fn jukebox_song_name(id: i32) -> Option<&'static str> {
    let id = usize::try_from(id).ok()?;
    JUKEBOX_SONG_NAMES.get()?.get(id).map(String::as_str)
}

pub fn jukebox_song_id(name: &str) -> Option<i32> {
    Some(JUKEBOX_SONG_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

/// Имена предметов по id: вложенным стопкам на диске.
pub fn set_item_types(names: Vec<String>) {
    let _ = ITEM_TYPE_NAMES.set(names);
}

pub fn item_type_name(id: i32) -> Option<&'static str> {
    let id = usize::try_from(id).ok()?;
    ITEM_TYPE_NAMES
        .get()?
        .get(id)
        .filter(|n| !n.is_empty())
        .map(String::as_str)
}

pub fn attribute_name(id: i32) -> Option<&'static str> {
    let id = usize::try_from(id).ok()?;
    ATTRIBUTE_NAMES
        .get()?
        .get(id)
        .filter(|n| !n.is_empty())
        .map(String::as_str)
}

/// `minecraft:block_entity_data`: NBT блок-сущности.
pub static BLOCK_ENTITY_DATA_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:entity_data`: NBT сущности.
pub static ENTITY_DATA_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// Имена `Rarity` по id (0 common … 3 epic).
pub const RARITY_NAMES: [&str; 4] = ["common", "uncommon", "rare", "epic"];
pub static TOOLTIP_DISPLAY_COMPONENT: AtomicI32 = AtomicI32::new(-1);

static COMPONENT_BY_NAME: OnceLock<HashMap<String, i32>> = OnceLock::new();
static COMPONENT_BY_ID: OnceLock<HashMap<i32, String>> = OnceLock::new();

/// Реестр `data_component_type`: имя → протокол id. Повторный вызов не затирает.
pub fn install_component_types(entries: &HashMap<String, i32>) {
    let mut by_id = HashMap::new();
    for (name, id) in entries {
        by_id.insert(*id, name.clone());
    }
    let _ = COMPONENT_BY_NAME.set(entries.clone());
    let _ = COMPONENT_BY_ID.set(by_id);
}

/// Протокол id типа компонента (`minecraft:enchantments`).
pub fn component_type_id(name: &str) -> Option<i32> {
    COMPONENT_BY_NAME.get()?.get(name).copied()
}

/// Имя типа компонента по протокол id.
pub fn component_type_name(id: i32) -> Option<&'static str> {
    COMPONENT_BY_ID.get()?.get(&id).map(String::as_str)
}

/// Множество `hidden_components`: отрицательные отбрасываются, порядок не важен.
pub fn hidden_component_ids(ids: impl IntoIterator<Item = i32>) -> Vec<i32> {
    let mut ids: Vec<i32> = ids.into_iter().filter(|id| *id >= 0).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
pub static GLINT_OVERRIDE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:custom_model_data`: целочисленный legacy-CMD (floats[0]).
pub static CUSTOM_MODEL_DATA_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:unbreakable`: unit-компонент, важно само наличие.
pub static UNBREAKABLE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:potion_contents` (PotionMeta) и имена ванильных зелий.
pub static POTION_CONTENTS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:suspicious_stew_effects`: эффект подозрительного супа.
pub static SUSPICIOUS_STEW_EFFECTS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:instrument` (MusicInstrumentMeta) и имена инструментов.
pub static INSTRUMENT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:attribute_modifiers`.
pub static ATTRIBUTE_MODIFIERS_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:container_loot`.
pub static CONTAINER_LOOT_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:ominous_bottle_amplifier`: VarInt 0..=4.
pub static OMINOUS_BOTTLE_AMPLIFIER_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:block_state`: карта имя свойства → строковое значение.
pub static BLOCK_STATE_COMPONENT: AtomicI32 = AtomicI32::new(-1);
/// `minecraft:bees`: список жильцов улья.
pub static BEES_COMPONENT: AtomicI32 = AtomicI32::new(-1);

/// Свойства `block_state`. Повтор ключа оставляет последнее значение.
/// Пустой набор — `None`, чтобы стопки без свойств складывались.
pub fn block_state_pairs(
    pairs: impl IntoIterator<Item = (String, String)>,
) -> Option<Vec<(String, String)>> {
    let mut map: Vec<(String, String)> = Vec::new();
    for (key, value) in pairs {
        if let Some(slot) = map.iter_mut().find(|(name, _)| name == &key) {
            slot.1 = value;
        } else {
            map.push((key, value));
        }
    }
    map.sort_by(|a, b| a.0.cmp(&b.0));
    (!map.is_empty()).then_some(map)
}
static ATTRIBUTE_NAMES: OnceLock<Vec<String>> = OnceLock::new();

/// Имена атрибутов по сетевому id. Повторный вызов после первого игнорируется.
pub fn set_attribute_names(entries: impl IntoIterator<Item = (String, i32)>) {
    let mut names = Vec::new();
    for (name, id) in entries {
        if id < 0 {
            continue;
        }
        let index = id as usize;
        if names.len() <= index {
            names.resize(index + 1, String::new());
        }
        names[index] = name;
    }
    let _ = ATTRIBUTE_NAMES.set(names);
}

/// Сетевой id атрибута. Имя без пространства дополняется до `minecraft:`.
pub fn attribute_id(name: &str) -> Option<i32> {
    let names = ATTRIBUTE_NAMES.get()?;
    let prefixed;
    let name = if name.contains(':') {
        name
    } else {
        prefixed = format!("minecraft:{name}");
        prefixed.as_str()
    };
    names
        .iter()
        .position(|entry| entry == name)
        .map(|i| i as i32)
}
static INSTRUMENT_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_instruments(names: Vec<String>) {
    let _ = INSTRUMENT_NAMES.set(names);
}

pub fn instrument_name(id: i32) -> Option<&'static str> {
    INSTRUMENT_NAMES
        .get()?
        .get(id.max(0) as usize)
        .map(String::as_str)
}

pub fn instrument_id(name: &str) -> Option<i32> {
    Some(INSTRUMENT_NAMES.get()?.iter().position(|n| n == name)? as i32)
}
static POTION_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_potions(names: Vec<String>) {
    let _ = POTION_NAMES.set(names);
}

pub fn potion_name(id: i32) -> Option<&'static str> {
    POTION_NAMES
        .get()?
        .get(id.max(0) as usize)
        .map(String::as_str)
}

pub fn potion_id(name: &str) -> Option<i32> {
    Some(POTION_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

static EFFECT_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_effects(names: Vec<String>) {
    let _ = EFFECT_NAMES.set(names);
}

pub fn effect_name(id: i32) -> Option<&'static str> {
    EFFECT_NAMES
        .get()?
        .get(id.max(0) as usize)
        .map(String::as_str)
}

pub fn effect_id(name: &str) -> Option<i32> {
    Some(EFFECT_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

static SOUND_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_sounds(names: Vec<String>) {
    let _ = SOUND_NAMES.set(names);
}

pub fn sound_name(id: i32) -> Option<&'static str> {
    SOUND_NAMES
        .get()?
        .get(id.max(0) as usize)
        .map(String::as_str)
}

pub fn sound_id(name: &str) -> Option<i32> {
    Some(SOUND_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

/// `minecraft:fireworks` ракеты из сырого патча: `(flight_duration, число
/// взрывов)`. Скрафченная ракета несёт в патче только этот компонент, и он
/// первый; за неизвестным компонентом длина тела неизвестна — тогда `None`,
/// и действует прототип предмета (полёт 1, без взрывов).
pub fn fireworks(extra: u32) -> Option<(i32, usize)> {
    let e = get(extra);
    if let Some(f) = &e.fireworks {
        return Some((f.flight, f.explosions.len()));
    }
    let raw = e.raw.as_deref()?;
    let mut r = crate::Reader::new(raw);
    let added = r.var_int().ok()?;
    let _removed = r.var_int().ok()?;
    if added < 1 || r.var_int().ok()? != id_of(&FIREWORKS_COMPONENT) {
        return None;
    }
    let flight = r.var_int().ok()?;
    let explosions = r.var_int().ok()?.max(0) as usize;
    Some((flight, explosions))
}

static TRIM_MATERIAL_NAMES: OnceLock<Vec<String>> = OnceLock::new();
static TRIM_PATTERN_NAMES: OnceLock<Vec<String>> = OnceLock::new();
static BANNER_PATTERN_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_banner_pattern_names(patterns: Vec<String>) {
    let _ = BANNER_PATTERN_NAMES.set(patterns);
}

pub fn banner_pattern_name(id: i32) -> Option<&'static str> {
    BANNER_PATTERN_NAMES
        .get()?
        .get(id as usize)
        .map(String::as_str)
}

pub fn banner_pattern_id(name: &str) -> Option<i32> {
    Some(BANNER_PATTERN_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

pub const DYE_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

pub fn set_trim_names(materials: Vec<String>, patterns: Vec<String>) {
    let _ = TRIM_MATERIAL_NAMES.set(materials);
    let _ = TRIM_PATTERN_NAMES.set(patterns);
}

pub fn trim_names(material: i32, pattern: i32) -> Option<(&'static str, &'static str)> {
    Some((
        TRIM_MATERIAL_NAMES.get()?.get(material as usize)?.as_str(),
        TRIM_PATTERN_NAMES.get()?.get(pattern as usize)?.as_str(),
    ))
}

/// Номер `trim_pattern` по имени.
pub fn trim_pattern_id(pattern: &str) -> Option<i32> {
    let names = TRIM_PATTERN_NAMES.get()?;
    Some(names.iter().position(|n| n == pattern)? as i32)
}

pub fn trim_ids(material: &str, pattern: &str) -> Option<(i32, i32)> {
    Some((
        TRIM_MATERIAL_NAMES
            .get()?
            .iter()
            .position(|n| n == material)? as i32,
        TRIM_PATTERN_NAMES
            .get()?
            .iter()
            .position(|n| n == pattern)? as i32,
    ))
}

pub(crate) fn id_of(c: &AtomicI32) -> i32 {
    c.load(Ordering::Relaxed)
}

/// Чары по сетевому ID (порядок синхронизируемого реестра `enchantment`).
/// `block_entity_type` по сетевому id (для `minecraft:block_entity_data`).
static BLOCK_ENTITY_TYPE_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_block_entity_types(names: Vec<String>) {
    let _ = BLOCK_ENTITY_TYPE_NAMES.set(names);
}

pub fn block_entity_type_name(id: i32) -> Option<&'static str> {
    BLOCK_ENTITY_TYPE_NAMES
        .get()?
        .get(id.max(0) as usize)
        .filter(|n| !n.is_empty())
        .map(String::as_str)
}

pub fn block_entity_type_id(name: &str) -> Option<i32> {
    Some(
        BLOCK_ENTITY_TYPE_NAMES
            .get()?
            .iter()
            .position(|n| n == name)? as i32,
    )
}

/// `entity_type` по сетевому id (для `minecraft:entity_data`).
static ENTITY_TYPE_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_entity_types(names: Vec<String>) {
    let _ = ENTITY_TYPE_NAMES.set(names);
}

pub fn entity_type_name(id: i32) -> Option<&'static str> {
    ENTITY_TYPE_NAMES
        .get()?
        .get(id.max(0) as usize)
        .filter(|n| !n.is_empty())
        .map(String::as_str)
}

pub fn entity_type_id(name: &str) -> Option<i32> {
    Some(ENTITY_TYPE_NAMES.get()?.iter().position(|n| n == name)? as i32)
}

static ENCHANTMENT_NAMES: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_enchantments(names: Vec<String>) {
    let _ = ENCHANTMENT_NAMES.set(names);
}

pub fn enchantment_name(id: i32) -> Option<&'static str> {
    ENCHANTMENT_NAMES
        .get()?
        .get(id as usize)
        .map(String::as_str)
}

/// Уровень чар `name` у стопки с компонентами `extra` (0 — нет).
pub fn stack_level(extra: u32, name: &str) -> i32 {
    if extra == 0 {
        return 0;
    }
    enchantment_id(name).map_or(0, |id| get(extra).level(id))
}

pub fn enchantment_id(name: &str) -> Option<i32> {
    // Имя без пространства — `minecraft:` (`enchantments={fortune:3}`).
    let bare = name.strip_prefix("minecraft:").unwrap_or(name);
    ENCHANTMENT_NAMES
        .get()?
        .iter()
        .position(|n| n.strip_prefix("minecraft:").unwrap_or(n) == bare)
        .map(|i| i as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intern_dedupes() {
        let e = Extra {
            enchantments: vec![(3, 5)],
            ..Default::default()
        };
        let a = intern(e.clone());
        assert_ne!(a, 0);
        assert_eq!(intern(e), a);
        assert_eq!(get(a).level(3), 5);
        assert_eq!(intern(Extra::default()), 0);
    }
}
