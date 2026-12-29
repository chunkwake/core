//! Блоки (`reports/blocks.json`) и типы измерений (`data/minecraft/dimension_type`).

use crate::DataError;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// `reports/light.csv` (выгрузка `ChunkwakeLight`): по id состояния
/// `(излучение, затухание, небесный свет проходит вниз)`.
pub fn load_light(root: &Path) -> Result<Vec<(u8, u8, bool)>, DataError> {
    let path = root.join("reports/light.csv");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            let mut f = line.split(',').map(|v| v.trim().parse::<u8>().ok());
            match (f.next().flatten(), f.next().flatten(), f.next().flatten()) {
                (Some(e), Some(d), Some(s)) => Ok((e, d, s != 0)),
                _ => Err(DataError::Format {
                    file: path.display().to_string(),
                    msg: format!("line {}: {line:?}", i + 1),
                }),
            }
        })
        .collect()
}

/// Все четыре колонки `light.csv` за одно чтение файла: строки выгрузки
/// `ChunkwakeLight` нужны серверу вместе, а файл весит полмегабайта.
pub struct LightRows {
    /// `(излучение, затухание, небесный свет проходит вниз)`.
    pub light: Vec<(u8, u8, bool)>,
    /// Твёрдость; -1 — неразрушимый.
    pub hardness: Vec<f32>,
    /// Прочные грани по битам низ, верх, север, юг, запад, восток; бит 6 —
    /// `BlockState.isSolid` (7-я колонка).
    pub sturdy: Vec<u8>,
    /// `requiresCorrectToolForDrops`.
    pub requires_tool: Vec<bool>,
}

/// Строки `reports/light.csv` одним проходом.
pub fn load_light_rows(root: &Path) -> Result<LightRows, DataError> {
    let path = root.join("reports/light.csv");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
    let bad = |i: usize, line: &str, msg: &str| DataError::Format {
        file: path.display().to_string(),
        msg: format!("line {}: {msg} {line:?}", i + 1),
    };
    let n = text.lines().count();
    let mut rows = LightRows {
        light: Vec::with_capacity(n),
        hardness: Vec::with_capacity(n),
        sturdy: Vec::with_capacity(n),
        requires_tool: Vec::with_capacity(n),
    };
    for (i, line) in text.lines().enumerate() {
        let mut f = line.split(',').map(str::trim);
        let emission = f
            .next()
            .and_then(|v| v.parse::<u8>().ok())
            .ok_or_else(|| bad(i, line, "no emission"))?;
        let dampening = f
            .next()
            .and_then(|v| v.parse::<u8>().ok())
            .ok_or_else(|| bad(i, line, "no dampening"))?;
        let down = f
            .next()
            .and_then(|v| v.parse::<u8>().ok())
            .ok_or_else(|| bad(i, line, "no skylight flag"))?;
        let hardness = f
            .next()
            .and_then(|v| v.parse::<f32>().ok())
            .ok_or_else(|| bad(i, line, "no hardness"))?;
        let requires_tool = match f.next() {
            Some("0") => false,
            Some("1") => true,
            _ => return Err(bad(i, line, "no requires-tool flag")),
        };
        let sturdy = f.next().and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) & 63;
        let solid = if f.next() == Some("1") { SOLID_BIT } else { 0 };
        let sturdy = sturdy | solid;
        rows.light.push((emission, dampening, down != 0));
        rows.hardness.push(hardness);
        rows.sturdy.push(sturdy);
        rows.requires_tool.push(requires_tool);
    }
    Ok(rows)
}

/// Бит `BlockState.isSolid` в байте прочных граней [`LightRows::sturdy`].
pub const SOLID_BIT: u8 = 1 << 6;

/// Твёрдость состояний блоков (4-я колонка `reports/light.csv`); -1 — неразрушимый.
pub fn load_hardness(root: &Path) -> Result<Vec<f32>, DataError> {
    Ok(load_light_rows(root)?.hardness)
}

/// Прочные грани состояний (6-я колонка `light.csv`): биты по граням низ, верх,
/// север, юг, запад, восток (`isFaceSturdy`), бит 6 — `isSolid` (7-я колонка).
pub fn load_sturdy(root: &Path) -> Result<Vec<u8>, DataError> {
    Ok(load_light_rows(root)?.sturdy)
}

/// Нужен ли инструмент для дропа (`requiresCorrectToolForDrops`, 5-я колонка `light.csv`).
pub fn load_requires_tool(root: &Path) -> Result<Vec<bool>, DataError> {
    Ok(load_light_rows(root)?.requires_tool)
}

/// Печи по порядку индексов в [`Fuel`]: обычная, доменная, коптильня.
pub const FURNACES: [&str; 3] = [
    "minecraft:furnace",
    "minecraft:blast_furnace",
    "minecraft:smoker",
];

/// Топливо (`minecraft:cooking_fuel`), вычисленное для каждой печи из [`FURNACES`]:
/// время горения в тиках и множитель скорости готовки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fuel {
    pub burn: [i32; 3],
    pub speed: [f32; 3],
}

/// Вычисляет `context_int_provider`/`context_float_provider` (число, ссылка,
/// `div`, `conditional`) для блока печи `block`.
fn eval_provider(
    root: &Path,
    v: &serde_json::Value,
    float: bool,
    block: &str,
    depth: u32,
) -> Option<f64> {
    if depth > 16 {
        return None;
    }
    let dir = if float {
        "context_float_provider"
    } else {
        "context_int_provider"
    };
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(id) => {
            let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
            let json = read_json(&root.join(format!("data/{ns}/{dir}/{path}.json"))).ok()?;
            eval_provider(root, &json, float, block, depth + 1)
        }
        serde_json::Value::Object(o) => match o.get("type")?.as_str()? {
            "minecraft:constant" => eval_provider(root, o.get("value")?, float, block, depth + 1),
            "minecraft:div" => {
                let l = eval_provider(root, o.get("left")?, float, block, depth + 1)?;
                let r = eval_provider(root, o.get("right")?, float, block, depth + 1)?;
                Some(match (float, r == 0.0) {
                    (_, true) => 0.0,
                    (true, _) => l / r,
                    (false, _) => (l as i64 / r as i64) as f64,
                })
            }
            "minecraft:conditional" => {
                let on = if block_predicate(root, o.get("condition")?, block)? {
                    "on_true"
                } else {
                    "on_false"
                };
                eval_provider(root, o.get(on)?, float, block, depth + 1)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Предикат блока: ссылка на `predicate/…` или `match_block`.
fn block_predicate(root: &Path, v: &serde_json::Value, block: &str) -> Option<bool> {
    match v {
        serde_json::Value::String(id) => {
            let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
            let json = read_json(&root.join(format!("data/{ns}/predicate/{path}.json"))).ok()?;
            block_predicate(root, &json, block)
        }
        serde_json::Value::Object(o) if o.get("type")?.as_str()? == "minecraft:match_block" => {
            Some(
                o.get("blocks")?
                    .as_array()?
                    .iter()
                    .any(|b| b.as_str() == Some(block)),
            )
        }
        _ => None,
    }
}

fn parse_fuel(root: &Path, c: &serde_json::Value) -> Option<Fuel> {
    let f = c.get("minecraft:cooking_fuel")?;
    let mut fuel = Fuel {
        burn: [0; 3],
        speed: [1.0; 3],
    };
    for (i, block) in FURNACES.iter().enumerate() {
        fuel.burn[i] = eval_provider(root, f.get("burn_time")?, false, block, 0)? as i32;
        if let Some(s) = f.get("speed_multiplier") {
            fuel.speed[i] = eval_provider(root, s, true, block, 0)? as f32;
        }
    }
    Some(fuel)
}

/// Еда: компонент `minecraft:food` и время поедания из `minecraft:consumable`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Food {
    pub nutrition: i32,
    pub saturation: f32,
    pub can_always_eat: bool,
    pub seconds: f32,
    /// ID `minecraft:use_remainder`; `-1` — миска или бутылка не остаётся.
    pub remainder: i32,
}

/// Что делает `minecraft:consumable.on_consume_effects`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsumeKind {
    Apply,
    Clear,
    Remove,
    Sound,
    Teleport,
}

/// Один эффект поедания или питья.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConsumeEffect {
    pub kind: ConsumeKind,
    /// `apply_effects`: шанс на весь список. `1` — всегда.
    pub probability: f32,
    pub effects: &'static [DeathEffectInfo],
    /// `remove_effects`: id или тег `#…`.
    pub remove: &'static [&'static str],
    pub sound: Option<&'static str>,
    /// `teleport_randomly`, по умолчанию 16.
    pub diameter: f32,
}

/// Питьё без сытости (`minecraft:potion`): секунды и ID остатка (`-1` — ничего).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drink {
    pub seconds: f32,
    /// ID предмета `minecraft:use_remainder`; `-1` — остатка нет.
    pub remainder: i32,
}

/// `minecraft:use_cooldown`: секунды и необязательная группа.
/// Без группы сервер и клиент берут id предмета.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseCooldown {
    pub seconds: f32,
    pub group: Option<&'static str>,
}

/// Свойства предмета, нужные выживанию.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemInfo {
    pub max_stack: u8,
    pub food: Option<Food>,
    /// Питьё без `food`: зелье, зловещая бутылка или молоко.
    pub drink: Option<Drink>,
    /// `on_consume_effects` еды и питья. Пустой срез — эффектов нет.
    pub consume: &'static [ConsumeEffect],
    /// Слот `minecraft:equippable`: `head`, `chest`, `legs`, `feet`, `offhand`…
    pub equip: Option<&'static str>,
    /// `equippable.equip_sound`; `None` — беззвучно.
    pub equip_sound: Option<&'static str>,
    /// `minecraft:max_damage` (0 — предмет не изнашивается).
    pub max_damage: i32,
    pub fuel: Option<Fuel>,
    /// Сумма `minecraft:armor` (`add_value`).
    pub armor: f32,
    /// Сумма `minecraft:armor_toughness` (`add_value`).
    pub toughness: f32,
    /// Добавка к урону `minecraft:attack_damage` (к базовым 1 игрока).
    pub attack: f32,
    /// Добавка к `minecraft:attack_speed` (к базовым 4 игрока).
    pub attack_speed: f32,
    /// `minecraft:attack_animation`: вид (`none` 0, `whack` 1, `stab` 2) и
    /// длительность в тиках; без компонента — `SwingAnimation.DEFAULT`.
    pub swing: (u8, u8),
    /// `minecraft:rarity` по порядку: `common`, `uncommon`, `rare`, `epic`.
    pub rarity: u8,
    /// `minecraft:attack_range`; `None` — `AttackRange.defaultFor`.
    pub attack_range: Option<AttackRangeInfo>,
    /// `minecraft:kinetic_weapon`: урон копья по скорости.
    pub kinetic: Option<KineticWeaponInfo>,
    /// `minecraft:piercing_weapon`: обычный удар копьём.
    pub piercing: Option<PiercingWeaponInfo>,
    /// `minecraft:blocks_attacks`: блокировка щитом.
    pub blocks: Option<BlocksAttacksInfo>,
    /// `minecraft:death_protection`: тотем бессмертия.
    pub death_protection: Option<DeathProtectionInfo>,
    /// `minecraft:weapon`: износ за удар и отключение щита.
    pub weapon: Option<WeaponInfo>,
    /// `minecraft:use_cooldown`. `None` — перезарядки нет.
    pub use_cooldown: Option<UseCooldown>,
    /// `minecraft:compostable`: шанс слоя в процентах, 0 — не компост.
    pub compost: u8,
}

impl Default for ItemInfo {
    fn default() -> Self {
        Self {
            max_stack: 64,
            food: None,
            drink: None,
            consume: &[],
            equip: None,
            equip_sound: None,
            max_damage: 0,
            fuel: None,
            armor: 0.0,
            toughness: 0.0,
            attack: 0.0,
            attack_speed: 0.0,
            swing: DEFAULT_SWING,
            rarity: 0,
            attack_range: None,
            kinetic: None,
            piercing: None,
            blocks: None,
            death_protection: None,
            weapon: None,
            use_cooldown: None,
            compost: 0,
        }
    }
}

/// `minecraft:attack_range` (`AttackRange`): дальность удара предмета.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttackRangeInfo {
    pub min_reach: f32,
    pub max_reach: f32,
    pub min_creative_reach: f32,
    pub max_creative_reach: f32,
    pub hitbox_margin: f32,
    pub mob_factor: f32,
}

impl AttackRangeInfo {
    /// `AttackRange.defaultFor`: без компонента — дальность взаимодействия 3.0.
    pub const ENTITY: Self = Self {
        min_reach: 0.0,
        max_reach: 3.0,
        min_creative_reach: 0.0,
        max_creative_reach: 3.0,
        hitbox_margin: 0.0,
        mob_factor: 1.0,
    };

    /// `effectiveMinRange`: у творческого — `min_creative_reach`, у моба — с `mob_factor`.
    pub fn effective_min(self, creative: bool, mob: bool) -> f32 {
        if mob {
            self.min_reach * self.mob_factor
        } else if creative {
            self.min_creative_reach
        } else {
            self.min_reach
        }
    }

    pub fn effective_max(self, creative: bool, mob: bool) -> f32 {
        if mob {
            self.max_reach * self.mob_factor
        } else if creative {
            self.max_creative_reach
        } else {
            self.max_reach
        }
    }
}

impl Default for AttackRangeInfo {
    fn default() -> Self {
        Self::ENTITY
    }
}

/// Одно условие `KineticWeapon.Condition`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KineticCondition {
    pub max_duration_ticks: i32,
    pub min_speed: f32,
    pub min_relative_speed: f32,
}

impl KineticCondition {
    /// `Condition.test`: тики использования, скорость атакующего и относительная.
    pub fn test(self, ticks_used: i32, speed: f64, relative: f64, factor: f64) -> bool {
        ticks_used <= self.max_duration_ticks
            && speed >= f64::from(self.min_speed) * factor
            && relative >= f64::from(self.min_relative_speed) * factor
    }

    fn max_duration(self) -> i32 {
        self.max_duration_ticks
    }
}

/// `minecraft:kinetic_weapon` (`KineticWeapon`): урон по скорости при удержании.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KineticWeaponInfo {
    pub contact_cooldown_ticks: i32,
    pub delay_ticks: i32,
    pub dismount: Option<KineticCondition>,
    pub knockback: Option<KineticCondition>,
    pub damage: Option<KineticCondition>,
    pub forward_movement: f32,
    pub damage_multiplier: f32,
    pub sound: Option<&'static str>,
    pub hit_sound: Option<&'static str>,
}

impl KineticWeaponInfo {
    /// `computeDamageUseDuration`: задержка плюс окно урона.
    pub fn use_duration(self) -> i32 {
        self.delay_ticks + self.damage.map_or(0, KineticCondition::max_duration)
    }
}

/// `minecraft:piercing_weapon` (`PiercingWeapon`): обычный удар копьём.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PiercingWeaponInfo {
    pub deals_knockback: bool,
    pub dismounts: bool,
    pub sound: Option<&'static str>,
    pub hit_sound: Option<&'static str>,
}

/// Одно правило `BlocksAttacks.DamageReduction`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockDamageReduction {
    pub angle_deg: f32,
    /// `None` — любой тип урона; иначе `#тег` или имя `damage_type`.
    pub kind: Option<&'static str>,
    pub base: f32,
    pub factor: f32,
}

impl BlockDamageReduction {
    /// `DamageReduction.resolve`: угол, тип и `base + factor × урон`.
    pub fn resolve(self, damage: f32, angle: f64, damage_type: &str, tags: &TagMap) -> f32 {
        if angle > f64::from(self.angle_deg).to_radians() {
            return 0.0;
        }
        if let Some(kind) = self.kind {
            let ok = if let Some(tag) = kind.strip_prefix('#') {
                tags.get(tag).is_some_and(|set| set.contains(damage_type))
            } else {
                kind == damage_type
            };
            if !ok {
                return 0.0;
            }
        }
        (self.base + self.factor * damage).clamp(0.0, damage)
    }
}

/// `minecraft:blocks_attacks` (`BlocksAttacks`): блокировка щитом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlocksAttacksInfo {
    /// `blockDelayTicks`: сколько тиков щит поднимается.
    pub block_delay_ticks: i32,
    /// `damageReductions`; пусто — правило по умолчанию (90°, все типы).
    pub reductions: &'static [BlockDamageReduction],
    pub item_damage_threshold: f32,
    pub item_damage_base: f32,
    pub item_damage_factor: f32,
    /// `bypassed_by`: `#тег` типов, которые щит не блокирует.
    pub bypassed_by: Option<&'static str>,
    pub block_sound: Option<&'static str>,
    pub disable_sound: Option<&'static str>,
}

impl BlocksAttacksInfo {
    /// `ItemDamageFunction.apply`: износ щита за заблокированный урон.
    pub fn item_damage(self, blocked: f32) -> i32 {
        if blocked < self.item_damage_threshold {
            return 0;
        }
        (self.item_damage_base + self.item_damage_factor * blocked).floor() as i32
    }

    /// `resolveBlockedDamage`: сумма правил, не больше самого урона.
    pub fn resolve_blocked(self, damage: f32, angle: f64, damage_type: &str, tags: &TagMap) -> f32 {
        self.reductions
            .iter()
            .map(|r| r.resolve(damage, angle, damage_type, tags))
            .sum::<f32>()
            .clamp(0.0, damage)
    }

    /// `bypassedBy.contains(source.typeHolder())`.
    pub fn bypasses(self, damage_type: &str, tags: &TagMap) -> bool {
        self.bypassed_by.is_some_and(|kind| {
            if let Some(tag) = kind.strip_prefix('#') {
                tags.get(tag).is_some_and(|set| set.contains(damage_type))
            } else {
                kind == damage_type
            }
        })
    }
}

/// Один эффект `death_protection`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeathEffectInfo {
    pub id: &'static str,
    pub amplifier: u8,
    pub duration: i32,
}

/// `minecraft:death_protection`: тотем бессмертия.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeathProtectionInfo {
    pub clear_all: bool,
    pub effects: &'static [DeathEffectInfo],
}

/// `minecraft:weapon` (`Weapon`): износ за удар и отключение щита.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponInfo {
    pub item_damage_per_attack: i32,
    pub disable_blocking_for_seconds: f32,
}

/// `SwingAnimation.DEFAULT`: `whack` на 6 тиков.
pub const DEFAULT_SWING: (u8, u8) = (1, 6);

/// `minecraft:attack_animation` из текста отчёта предмета. Компонент есть у
/// каждого предмета, но непустой только у копий (`stab`), поэтому JSON
/// целиком не разбирается: берётся объект сразу за ключом.
fn parse_swing(text: &str) -> (u8, u8) {
    let Some((_, rest)) = text.split_once("\"minecraft:attack_animation\":") else {
        return DEFAULT_SWING;
    };
    let body = rest.split_once('}').map_or("", |(b, _)| b);
    let field = |key: &str| {
        body.split_once(key).map(|(_, v)| {
            v.trim_start_matches([':', ' ', '"'])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect::<String>()
        })
    };
    let kind = match field("\"type\"").as_deref() {
        Some("none") => 0,
        Some("stab") => 2,
        _ => DEFAULT_SWING.0,
    };
    let duration = field("\"duration\"")
        .and_then(|d| d.parse().ok())
        .unwrap_or(DEFAULT_SWING.1);
    (kind, duration)
}

fn parse_rarity(text: &str) -> u8 {
    let name = text
        .split_once("\"minecraft:rarity\":")
        .and_then(|(_, rest)| rest.split('"').nth(1));
    match name {
        Some("uncommon") => 1,
        Some("rare") => 2,
        Some("epic") => 3,
        _ => 0,
    }
}

/// Время поедания по умолчанию (`Consumable.DEFAULT_CONSUME_SECONDS`).
const DEFAULT_CONSUME_SECONDS: f32 = 1.6;

/// Свойства предметов по ID (`reports/minecraft/components/item`); без отчёта —
/// стопка 64 и не еда.
pub fn load_items(root: &Path, items: &HashMap<String, i32>) -> Result<Vec<ItemInfo>, DataError> {
    let dir = root.join("reports/minecraft/components/item");
    let mut out = vec![ItemInfo::default(); items.values().max().map_or(0, |&m| m as usize + 1)];
    for (name, &id) in items {
        let file = dir.join(format!("{}.json", name.trim_start_matches("minecraft:")));
        if !file.is_file() {
            continue;
        }
        // Файлы большие (атрибуты, еда, ...), а нужно одно число: ищем ключ в тексте.
        let text = std::fs::read_to_string(&file)
            .map_err(|e| DataError::Io(format!("read {}: {e}", file.display())))?;
        if let Some(n) = text
            .split_once("\"minecraft:max_stack_size\":")
            .and_then(|(_, rest)| {
                let digits: String = rest
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse::<u64>().ok()
            })
        {
            out[id as usize].max_stack = n.clamp(1, 99) as u8;
        }
        if let Some(n) = text
            .split_once("\"minecraft:max_damage\":")
            .and_then(|(_, rest)| {
                let digits: String = rest
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse::<i32>().ok()
            })
        {
            out[id as usize].max_damage = n;
        }
        out[id as usize].swing = parse_swing(&text);
        out[id as usize].rarity = parse_rarity(&text);
        out[id as usize].compost = parse_compost(&text);
        // Еды, зелий и копий немного: такие файлы разбираем целиком.
        if text.contains("\"minecraft:food\"")
            || text.contains("\"minecraft:potion_contents\"")
            || text.contains("\"minecraft:ominous_bottle_amplifier\"")
            || text.contains("\"on_consume_effects\"")
            || text.contains("\"minecraft:equippable\"")
            || text.contains("\"minecraft:cooking_fuel\"")
            || text.contains("attack_damage")
            || text.contains("\"minecraft:attack_range\"")
            || text.contains("\"minecraft:kinetic_weapon\"")
            || text.contains("\"minecraft:piercing_weapon\"")
            || text.contains("\"minecraft:blocks_attacks\"")
            || text.contains("\"minecraft:death_protection\"")
            || text.contains("\"minecraft:weapon\"")
            || text.contains("\"minecraft:use_cooldown\"")
        {
            let json: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| DataError::Format {
                    file: file.display().to_string(),
                    msg: e.to_string(),
                })?;
            let c = &json["components"];
            out[id as usize].food = parse_food(c, items);
            out[id as usize].drink = parse_drink(c, items);
            out[id as usize].consume = parse_consume(c);
            out[id as usize].fuel = parse_fuel(root, c);
            out[id as usize].equip = c["minecraft:equippable"]["slot"]
                .as_str()
                .and_then(equip_slot);
            out[id as usize].equip_sound = parse_sound(&c["minecraft:equippable"]["equip_sound"]);
            let (armor, toughness) = parse_armor(c);
            out[id as usize].armor = armor;
            out[id as usize].toughness = toughness;
            out[id as usize].attack = attr_add(c, "attack_damage");
            out[id as usize].attack_speed = attr_add(c, "attack_speed");
            out[id as usize].attack_range = parse_attack_range(c);
            out[id as usize].kinetic = parse_kinetic(c);
            out[id as usize].piercing = parse_piercing(c);
            out[id as usize].blocks = parse_blocks(c);
            out[id as usize].death_protection = parse_death_protection(c);
            out[id as usize].weapon = parse_weapon(c);
            out[id as usize].use_cooldown = parse_use_cooldown(c);
        }
    }
    Ok(out)
}

/// Строка на всё время работы: компоненты предметов читаются один раз.
pub(crate) fn leak_str(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Имя звука из компонента (`SoundEvent` — строка или `{sound_id: …}`).
fn parse_sound(v: &serde_json::Value) -> Option<&'static str> {
    let name = v
        .as_str()
        .or_else(|| v.get("sound_id").and_then(|s| s.as_str()))
        .or_else(|| v.get("id").and_then(|s| s.as_str()))?;
    Some(leak_str(name.to_owned()))
}

fn parse_attack_range(c: &serde_json::Value) -> Option<AttackRangeInfo> {
    let v = c.get("minecraft:attack_range")?;
    let number = |key: &str, fallback: f32| {
        v.get(key)
            .and_then(|n| n.as_f64())
            .map_or(fallback, |n| n as f32)
    };
    Some(AttackRangeInfo {
        min_reach: number("min_reach", 0.0),
        max_reach: number("max_reach", 3.0),
        min_creative_reach: number("min_creative_reach", 0.0),
        max_creative_reach: number("max_creative_reach", 5.0),
        hitbox_margin: number("hitbox_margin", 0.3),
        mob_factor: number("mob_factor", 1.0),
    })
}

/// `KineticWeapon.Condition`: `max_duration_ticks` обязателен.
fn parse_condition(v: &serde_json::Value) -> Option<KineticCondition> {
    Some(KineticCondition {
        max_duration_ticks: v.get("max_duration_ticks")?.as_i64()? as i32,
        min_speed: v.get("min_speed").and_then(|n| n.as_f64()).unwrap_or(0.0) as f32,
        min_relative_speed: v
            .get("min_relative_speed")
            .and_then(|n| n.as_f64())
            .unwrap_or(0.0) as f32,
    })
}

fn parse_kinetic(c: &serde_json::Value) -> Option<KineticWeaponInfo> {
    let v = c.get("minecraft:kinetic_weapon")?;
    let int = |key: &str, fallback: i32| {
        v.get(key)
            .and_then(|n| n.as_i64())
            .map_or(fallback, |n| n.max(0) as i32)
    };
    Some(KineticWeaponInfo {
        contact_cooldown_ticks: int("contact_cooldown_ticks", 10),
        delay_ticks: int("delay_ticks", 0),
        dismount: v.get("dismount_conditions").and_then(parse_condition),
        knockback: v.get("knockback_conditions").and_then(parse_condition),
        damage: v.get("damage_conditions").and_then(parse_condition),
        forward_movement: v
            .get("forward_movement")
            .and_then(|n| n.as_f64())
            .unwrap_or(0.0) as f32,
        damage_multiplier: v
            .get("damage_multiplier")
            .and_then(|n| n.as_f64())
            .unwrap_or(1.0) as f32,
        sound: v.get("sound").and_then(parse_sound),
        hit_sound: v.get("hit_sound").and_then(parse_sound),
    })
}

fn parse_piercing(c: &serde_json::Value) -> Option<PiercingWeaponInfo> {
    let v = c.get("minecraft:piercing_weapon")?;
    Some(PiercingWeaponInfo {
        deals_knockback: v
            .get("deals_knockback")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
        dismounts: v
            .get("dismounts")
            .and_then(|b| b.as_bool())
            .unwrap_or(false),
        sound: v.get("sound").and_then(parse_sound),
        hit_sound: v.get("hit_sound").and_then(parse_sound),
    })
}

/// `HolderSet<DamageType>` из отчёта: строка, `{tag: …}`, `{id: …}` или первый
/// элемент списка.
fn parse_damage_kind(v: &serde_json::Value) -> Option<&'static str> {
    let name = v
        .as_str()
        .or_else(|| v.get("tag").and_then(|s| s.as_str()))
        .or_else(|| v.get("id").and_then(|s| s.as_str()))
        .or_else(|| v.as_array()?.first()?.as_str())?;
    Some(leak_str(if name.starts_with('#') || name.contains(':') {
        name.to_owned()
    } else {
        format!("#minecraft:{name}")
    }))
}

fn parse_blocks(c: &serde_json::Value) -> Option<BlocksAttacksInfo> {
    let v = c.get("minecraft:blocks_attacks")?;
    let number = |obj: Option<&serde_json::Value>, key: &str, fallback: f32| {
        obj.and_then(|o| o.get(key))
            .and_then(|n| n.as_f64())
            .map_or(fallback, |n| n as f32)
    };
    let items = v.get("item_damage");
    let reductions = match v.get("damage_reductions") {
        None => {
            const DEFAULT: &[BlockDamageReduction] = &[BlockDamageReduction {
                angle_deg: 90.0,
                kind: None,
                base: 0.0,
                factor: 1.0,
            }];
            DEFAULT
        }
        Some(serde_json::Value::Array(list)) => {
            let parsed: Vec<BlockDamageReduction> = list
                .iter()
                .filter_map(|r| {
                    Some(BlockDamageReduction {
                        angle_deg: number(Some(r), "horizontal_blocking_angle", 90.0),
                        kind: r.get("type").and_then(parse_damage_kind),
                        base: r.get("base").and_then(|n| n.as_f64())? as f32,
                        factor: r.get("factor").and_then(|n| n.as_f64())? as f32,
                    })
                })
                .collect();
            Box::leak(parsed.into_boxed_slice())
        }
        Some(_) => &[],
    };
    Some(BlocksAttacksInfo {
        block_delay_ticks: (number(Some(v), "block_delay_seconds", 0.0) * 20.0).round() as i32,
        reductions,
        item_damage_threshold: number(items, "threshold", 1.0),
        item_damage_base: number(items, "base", 0.0),
        item_damage_factor: number(items, "factor", 1.0),
        bypassed_by: v.get("bypassed_by").and_then(parse_damage_kind),
        block_sound: v.get("block_sound").and_then(parse_sound),
        disable_sound: v.get("disabled_sound").and_then(parse_sound),
    })
}

fn parse_death_protection(c: &serde_json::Value) -> Option<DeathProtectionInfo> {
    let v = c.get("minecraft:death_protection")?;
    let mut clear_all = false;
    let mut effects = Vec::new();
    for entry in v
        .get("death_effects")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
    {
        let kind = entry.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match kind.strip_prefix("minecraft:").unwrap_or(kind) {
            "clear_all_effects" => clear_all = true,
            "apply_effects" => {
                for effect in entry
                    .get("effects")
                    .and_then(|e| e.as_array())
                    .into_iter()
                    .flatten()
                {
                    let Some(id) = effect.get("id").and_then(|s| s.as_str()) else {
                        continue;
                    };
                    effects.push(DeathEffectInfo {
                        id: leak_str(id.to_owned()),
                        amplifier: effect
                            .get("amplifier")
                            .and_then(|n| n.as_i64())
                            .unwrap_or(0)
                            .clamp(0, 255) as u8,
                        duration: effect.get("duration").and_then(|n| n.as_i64()).unwrap_or(0)
                            as i32,
                    });
                }
            }
            _ => {}
        }
    }
    Some(DeathProtectionInfo {
        clear_all,
        effects: Box::leak(effects.into_boxed_slice()),
    })
}

/// `UseCooldown`: `seconds` обязательны, `cooldown_group` — нет.
/// `minecraft:compostable`: ссылка на `context_int_provider/compostable/*`.
fn parse_compost(text: &str) -> u8 {
    let Some((_, rest)) = text.split_once("\"minecraft:compostable\"") else {
        return 0;
    };
    match rest
        .split_once("minecraft:compostable/")
        .and_then(|(_, r)| r.split('"').next())
    {
        Some("low") => 30,
        Some("low_medium") => 50,
        Some("medium") => 65,
        Some("medium_high") => 85,
        Some("always_add_one") => 100,
        _ => 0,
    }
}

fn parse_use_cooldown(c: &serde_json::Value) -> Option<UseCooldown> {
    let v = c.get("minecraft:use_cooldown")?;
    let seconds = v.get("seconds").and_then(|n| n.as_f64())? as f32;
    let group = v
        .get("cooldown_group")
        .and_then(|s| s.as_str())
        .map(|s| leak_str(s.to_owned()));
    Some(UseCooldown { seconds, group })
}

fn parse_weapon(c: &serde_json::Value) -> Option<WeaponInfo> {
    let v = c.get("minecraft:weapon")?;
    Some(WeaponInfo {
        item_damage_per_attack: v
            .get("item_damage_per_attack")
            .and_then(|n| n.as_i64())
            .unwrap_or(1)
            .max(0) as i32,
        disable_blocking_for_seconds: v
            .get("disable_blocking_for_seconds")
            .and_then(|n| n.as_f64())
            .unwrap_or(0.0) as f32,
    })
}

/// Питьё: `consumable` без `food`. Зелье, зловещая бутылка или молоко
/// (`on_consume_effects`). Еда идёт своим путём.
fn parse_drink(c: &serde_json::Value, items: &HashMap<String, i32>) -> Option<Drink> {
    let effects = c
        .pointer("/minecraft:consumable/on_consume_effects")
        .and_then(|v| v.as_array())
        .is_some_and(|list| !list.is_empty());
    if c.get("minecraft:food").is_some()
        || (c.get("minecraft:potion_contents").is_none()
            && c.get("minecraft:ominous_bottle_amplifier").is_none()
            && !effects)
    {
        return None;
    }
    let cons = c.get("minecraft:consumable")?;
    let seconds = cons
        .get("consume_seconds")
        .and_then(|v| v.as_f64())
        .map_or(DEFAULT_CONSUME_SECONDS, |s| s as f32);
    let remainder = c
        .pointer("/minecraft:use_remainder/id")
        .and_then(|v| v.as_str())
        .and_then(|n| items.get(n).copied())
        .unwrap_or(-1);
    Some(Drink { seconds, remainder })
}

/// Сумма модификаторов `add_value` атрибута `name` (`minecraft:<name>`).
fn attr_add(c: &serde_json::Value, name: &str) -> f32 {
    let raw = &c["minecraft:attribute_modifiers"];
    let Some(list) = raw
        .as_array()
        .or_else(|| raw.get("modifiers").and_then(|m| m.as_array()))
    else {
        return 0.0;
    };
    list.iter()
        .filter(|m| {
            let ty = m
                .get("type")
                .or_else(|| m.get("attribute"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let op = m
                .get("operation")
                .and_then(|v| v.as_str())
                .unwrap_or("add_value");
            ty.rsplit([':', '.']).next() == Some(name) && (op == "add_value" || op == "add")
        })
        .filter_map(|m| m.get("amount").and_then(|v| v.as_f64()))
        .sum::<f64>() as f32
}

/// Очки брони и прочность из `attribute_modifiers` (массив или `{modifiers: [...]}`).
fn parse_armor(c: &serde_json::Value) -> (f32, f32) {
    let raw = &c["minecraft:attribute_modifiers"];
    let Some(list) = raw
        .as_array()
        .or_else(|| raw.get("modifiers").and_then(|m| m.as_array()))
    else {
        return (0.0, 0.0);
    };
    let mut armor = 0.0;
    let mut toughness = 0.0;
    for m in list {
        let ty = m
            .get("type")
            .or_else(|| m.get("attribute"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let amount = m.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let op = m
            .get("operation")
            .and_then(|v| v.as_str())
            .unwrap_or("add_value");
        if op != "add_value" && op != "add" {
            continue;
        }
        if ty.ends_with("armor_toughness") || ty.ends_with("generic.armor_toughness") {
            toughness += amount;
        } else if ty.ends_with(":armor") || ty.ends_with("generic.armor") || ty == "armor" {
            armor += amount;
        }
    }
    (armor, toughness)
}

fn parse_food(c: &serde_json::Value, items: &HashMap<String, i32>) -> Option<Food> {
    let f = c.get("minecraft:food")?;
    Some(Food {
        nutrition: f.get("nutrition")?.as_i64()? as i32,
        saturation: f.get("saturation")?.as_f64()? as f32,
        can_always_eat: f
            .get("can_always_eat")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        seconds: c
            .pointer("/minecraft:consumable/consume_seconds")
            .and_then(|v| v.as_f64())
            .map_or(DEFAULT_CONSUME_SECONDS, |s| s as f32),
        remainder: remainder_id(c, items),
    })
}

fn remainder_id(c: &serde_json::Value, items: &HashMap<String, i32>) -> i32 {
    c.pointer("/minecraft:use_remainder/id")
        .and_then(|v| v.as_str())
        .and_then(|n| items.get(n).copied())
        .unwrap_or(-1)
}

fn parse_consume(c: &serde_json::Value) -> &'static [ConsumeEffect] {
    let Some(list) = c
        .pointer("/minecraft:consumable/on_consume_effects")
        .and_then(|v| v.as_array())
    else {
        return &[];
    };
    let mut out = Vec::new();
    for entry in list {
        let kind_name = entry.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let bare = kind_name.strip_prefix("minecraft:").unwrap_or(kind_name);
        let probability = entry
            .get("probability")
            .and_then(|n| n.as_f64())
            .map_or(1.0, |n| n as f32);
        match bare {
            "apply_effects" => {
                let mut effects = Vec::new();
                for effect in entry
                    .get("effects")
                    .and_then(|e| e.as_array())
                    .into_iter()
                    .flatten()
                {
                    let Some(id) = effect.get("id").and_then(|s| s.as_str()) else {
                        continue;
                    };
                    effects.push(DeathEffectInfo {
                        id: leak_str(id.to_owned()),
                        amplifier: effect
                            .get("amplifier")
                            .and_then(|n| n.as_i64())
                            .unwrap_or(0)
                            .clamp(0, 255) as u8,
                        duration: effect.get("duration").and_then(|n| n.as_i64()).unwrap_or(0)
                            as i32,
                    });
                }
                out.push(ConsumeEffect {
                    kind: ConsumeKind::Apply,
                    probability,
                    effects: leak_effects(&effects),
                    remove: &[],
                    sound: None,
                    diameter: 16.0,
                });
            }
            "clear_all_effects" => out.push(ConsumeEffect {
                kind: ConsumeKind::Clear,
                probability,
                effects: &[],
                remove: &[],
                sound: None,
                diameter: 16.0,
            }),
            "remove_effects" => out.push(ConsumeEffect {
                kind: ConsumeKind::Remove,
                probability,
                effects: &[],
                remove: leak_name_list(entry.get("effects")),
                sound: None,
                diameter: 16.0,
            }),
            "play_sound" => out.push(ConsumeEffect {
                kind: ConsumeKind::Sound,
                probability,
                effects: &[],
                remove: &[],
                sound: entry.get("sound").and_then(parse_sound),
                diameter: 16.0,
            }),
            "teleport_randomly" => out.push(ConsumeEffect {
                kind: ConsumeKind::Teleport,
                probability,
                effects: &[],
                remove: &[],
                sound: None,
                diameter: entry
                    .get("diameter")
                    .and_then(|n| n.as_f64())
                    .map_or(16.0, |n| n as f32),
            }),
            _ => {}
        }
    }
    if out.is_empty() {
        &[]
    } else {
        Box::leak(out.into_boxed_slice())
    }
}

fn leak_effects(effects: &[DeathEffectInfo]) -> &'static [DeathEffectInfo] {
    if effects.is_empty() {
        &[]
    } else {
        Box::leak(effects.to_vec().into_boxed_slice())
    }
}

fn leak_name_list(value: Option<&serde_json::Value>) -> &'static [&'static str] {
    let Some(value) = value else {
        return &[];
    };
    let mut names = Vec::new();
    match value {
        serde_json::Value::String(text) => names.push(leak_str(text.clone())),
        serde_json::Value::Array(list) => {
            for entry in list {
                if let Some(text) = entry.as_str() {
                    names.push(leak_str(text.to_owned()));
                }
            }
        }
        _ => {}
    }
    if names.is_empty() {
        &[]
    } else {
        Box::leak(names.into_boxed_slice())
    }
}

pub fn read_json(path: &Path) -> Result<serde_json::Value, DataError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| DataError::Format {
        file: path.display().to_string(),
        msg: e.to_string(),
    })
}

/// Свойства состояния блока: пары `(ключ, значение)`, отсортированные по ключу.
/// Одинаковые наборы общие ([`intern_props`]): на 38 тысяч состояний их 6,5.
pub type Properties = &'static [(&'static str, &'static str)];
/// Имя блока и свойства состояния.
pub type BlockState = (&'static str, Properties);

/// Общая строка на всё время работы.
///
/// Имена блоков и свойства — словарь в пару тысяч слов, а состояний 35 тысяч:
/// своя копия у каждого стоила бы сотен тысяч мелких выделений. Строки не
/// освобождаются, поэтому сюда идут только слова из данных игры.
pub fn intern(text: &str) -> &'static str {
    static WORDS: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
        std::sync::Mutex::new(None);
    let mut words = WORDS.lock().unwrap_or_else(|e| e.into_inner());
    let words = words.get_or_insert_default();
    if let Some(known) = words.get(text) {
        return known;
    }
    let word: &'static str = Box::leak(text.into());
    words.insert(word);
    word
}

/// Общий набор свойств; живёт до конца работы, как и строки [`intern`].
pub fn intern_props(props: &[(&'static str, &'static str)]) -> Properties {
    static SETS: std::sync::Mutex<Option<std::collections::HashSet<Properties>>> =
        std::sync::Mutex::new(None);
    let mut sets = SETS.lock().unwrap_or_else(|e| e.into_inner());
    let sets = sets.get_or_insert_default();
    if let Some(known) = sets.get(props) {
        return known;
    }
    let set: Properties = Box::leak(props.into());
    sets.insert(set);
    set
}

/// Множество записей тега: строки общие на все теги одного реестра.
pub type TagSet = std::collections::HashSet<std::sync::Arc<str>>;
/// Карта тегов реестра (`имя тега → записи`).
pub type TagMap = std::collections::HashMap<String, TagSet>;

/// ID состояний блоков по умолчанию: `minecraft:stone` → сетевой ID.
#[derive(Debug, Default)]
pub struct Blocks {
    defaults: HashMap<String, i32>,
    max_id: i64,
    /// ID состояния → имя блока и свойства (отсортированы по ключу).
    states: Arc<Vec<Option<BlockState>>>,
    /// Обратный индекс: хеш имени и свойств → ID, по возрастанию хеша. Строится
    /// при первом запросе.
    by_key: std::sync::OnceLock<Box<[(u64, u32)]>>,
}

/// Обратный индекс — производное значение, поэтому сравнивается только содержимое.
impl PartialEq for Blocks {
    fn eq(&self, other: &Self) -> bool {
        self.max_id == other.max_id
            && self.defaults == other.defaults
            && self.states == other.states
    }
}

impl Blocks {
    pub fn load(root: &Path) -> Result<Self, DataError> {
        let path = root.join("reports/blocks.json");
        Self::parse(&read_json(&path)?).map_err(|msg| DataError::Format {
            file: path.display().to_string(),
            msg,
        })
    }

    pub fn parse(json: &serde_json::Value) -> Result<Self, String> {
        let obj = json.as_object().ok_or("expected object")?;
        let mut defaults = HashMap::with_capacity(obj.len());
        let mut max_id = 0;
        let mut states = Vec::new();
        for (name, block) in obj {
            for s in block["states"].as_array().into_iter().flatten() {
                let id = s["id"]
                    .as_i64()
                    .ok_or_else(|| format!("{name}: state without id"))?;
                max_id = max_id.max(id);
                let mut props: Vec<(&'static str, &'static str)> = s["properties"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| (intern(k), intern(v.as_str().unwrap_or_default())))
                    .collect();
                props.sort_unstable();
                if states.len() <= id as usize {
                    states.resize(id as usize + 1, None);
                }
                states[id as usize] = Some((intern(name), intern_props(&props)));
            }
            let state = block["states"]
                .as_array()
                .and_then(|s| s.iter().find(|s| s["default"] == true))
                .ok_or_else(|| format!("{name}: no default state"))?;
            let id = state["id"]
                .as_i64()
                .ok_or_else(|| format!("{name}: no id"))?;
            defaults.insert(name.clone(), id as i32);
        }
        Ok(Self {
            defaults,
            max_id,
            states: Arc::new(states),
            by_key: std::sync::OnceLock::new(),
        })
    }

    /// Общее число состояний (бит прямой палитры = ceil(log2(n))).
    pub fn state_count(&self) -> usize {
        self.max_id as usize + 1
    }

    /// Имя блока и его свойства для ID состояния.
    pub fn state(&self, id: u32) -> Option<BlockState> {
        self.states.get(id as usize)?.as_ref().copied()
    }

    /// ID состояния по имени и свойствам (порядок свойств не важен).
    /// Чего нет в списке или что блоку не подходит, остаётся по умолчанию:
    /// 26.3 не пишет в файл свойства с обычным значением (`BlockState.CODEC`).
    pub fn state_id(&self, name: &str, props: &[(String, String)]) -> Option<u32> {
        let given: Vec<(&str, &str)> = props.iter().map(|(k, v)| (&**k, &**v)).collect();
        if let Some(id) = self.exact_state(name, given.clone()) {
            return Some(id);
        }
        let default = *self.defaults.get(name)? as u32;
        let mut full = self.state(default)?.1.to_vec();
        // Состояния одного блока идут подряд: дальше его границ не ходим.
        let own = |id: &u32| self.state(*id).is_some_and(|(n, _)| n == name);
        for (key, value) in given {
            let fits = (default..)
                .take_while(own)
                .chain((0..default).rev().take_while(own))
                .filter_map(|id| self.state(id))
                .any(|(_, p)| p.contains(&(key, value)));
            if let Some(slot) = full.iter_mut().find(|(k, _)| fits && *k == key) {
                slot.1 = intern(value);
            }
        }
        self.exact_state(name, full).or(Some(default))
    }

    fn exact_state(&self, name: &str, mut props: Vec<(&str, &str)>) -> Option<u32> {
        props.sort_unstable();
        let index = self.by_key();
        let hash = state_hash(name, &props);
        let from = index.partition_point(|&(h, _)| h < hash);
        index[from..]
            .iter()
            .take_while(|&&(h, _)| h == hash)
            .find(|&&(_, id)| self.state(id).is_some_and(|(n, p)| n == name && p == props))
            .map(|&(_, id)| id)
    }

    /// Обратный индекс строится при первом обращении: серверу он нужен
    /// для сохранённых чанков, а не для запуска.
    fn by_key(&self) -> &[(u64, u32)] {
        self.by_key.get_or_init(|| {
            let known = self.states.iter().enumerate();
            let mut index: Vec<_> = known
                .filter_map(|(id, s)| {
                    let (name, props) = s.as_ref()?;
                    Some((state_hash(name, props), id as u32))
                })
                .collect();
            index.sort_unstable();
            index.into()
        })
    }

    /// Устойчивый взгляд на содержимое для образа запуска.
    pub fn parts(&self) -> (&HashMap<String, i32>, i64, &[Option<BlockState>]) {
        (&self.defaults, self.max_id, &self.states)
    }

    /// Общий список состояний: `Placement` берёт его без копии.
    pub fn states(&self) -> Arc<Vec<Option<BlockState>>> {
        self.states.clone()
    }

    /// Обратно из [`Self::parts`]: обратный индекс строится при первом запросе.
    pub fn from_parts(
        defaults: HashMap<String, i32>,
        max_id: i64,
        states: Vec<Option<BlockState>>,
    ) -> Self {
        Self {
            defaults,
            max_id,
            states: Arc::new(states),
            by_key: std::sync::OnceLock::new(),
        }
    }

    pub fn default_state(&self, name: &str) -> Result<i32, DataError> {
        self.defaults
            .get(name)
            .copied()
            .ok_or_else(|| DataError::Io(format!("unknown block {name}")))
    }

    /// Состояние по умолчанию для каждого имени блока (для `Block.setType`).
    pub fn defaults(&self) -> HashMap<String, u32> {
        self.defaults
            .iter()
            .map(|(name, id)| (name.clone(), *id as u32))
            .collect()
    }
}

/// `props` отсортированы по ключу.
fn state_hash(name: &str, props: &[(&str, &str)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    (name, props).hash(&mut hasher);
    hasher.finish()
}

/// Параметры измерения, нужные для кодирования чанков.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimensionType {
    pub min_y: i32,
    pub height: i32,
    pub has_skylight: bool,
}

impl DimensionType {
    /// `name` — `overworld`, `minecraft:overworld` или `ns:path`.
    pub fn load(root: &Path, id: &str) -> Result<Self, DataError> {
        let (ns, name) = id.split_once(':').unwrap_or(("minecraft", id));
        let path = root
            .join("data")
            .join(ns)
            .join("dimension_type")
            .join(format!("{name}.json"));
        if !valid_resource_part(ns, false) || !valid_resource_part(name, true) {
            return Err(DataError::Format {
                file: path.display().to_string(),
                msg: format!("invalid dimension type id '{id}'"),
            });
        }
        let json = read_json(&path)?;
        let int = |k: &str| {
            json[k]
                .as_i64()
                .map(|v| v as i32)
                .ok_or_else(|| DataError::Format {
                    file: path.display().to_string(),
                    msg: format!("no {k}"),
                })
        };
        Ok(Self {
            min_y: int("min_y")?,
            height: int("height")?,
            has_skylight: json["has_skylight"].as_bool().unwrap_or(false),
        })
    }

    pub fn sections(&self) -> usize {
        (self.height / 16) as usize
    }
}

/// Часть `ResourceLocation`: строчные символы Minecraft, путь через `/` без
/// пустых сегментов и `.`/`..` (иначе id из датапака выводил бы путь из `data/`).
fn valid_resource_part(part: &str, slash: bool) -> bool {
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

/// Сводка из тысяч мелких файлов (лут, компоненты предметов) в одном файле
/// рядом с данными: при первом запуске собирается, дальше читается только она.
/// На холодном диске под антивирусом это секунды вместо десятков.
const DERIVED_DIR: &str = "chunkwake-derived-v1";

pub(crate) fn derived(root: &Path, file: &str) -> std::path::PathBuf {
    root.join(DERIVED_DIR).join(file)
}

/// Пишет файл через временный: оборванная запись не оставит битую сводку.
pub(crate) fn write_derived(path: &Path, text: &str) -> Result<(), DataError> {
    write_atomic(path, text.as_bytes())
}

/// То же для двоичного образа.
pub(crate) fn write_derived_bytes(path: &Path, bytes: &[u8]) -> Result<(), DataError> {
    write_atomic(path, bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), DataError> {
    let io = |e: std::io::Error| DataError::Io(format!("write {}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

/// Таблицы лута (`loot_table/**`) и именованные условия (`predicate/**`,
/// на них ссылаются строкой, например `minecraft:tool/can_silk_touch`).
///
/// Ключ таблицы — путь от `loot_table` без расширения: `minecraft:blocks/stone`,
/// `minecraft:entities/zombie`, `minecraft:chests/abandoned_mineshaft`.
/// `/loot` берёт таблицу по этому же ключу.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BlockLoot {
    pub tables: HashMap<String, LazyJson>,
    pub predicates: HashMap<String, LazyJson>,
    /// Реестр `trial_spawner` (`trial_chamber/breeze/normal` и т. п.): лежит
    /// здесь, потому что грузится и кешируется вместе с лутом.
    #[serde(default)]
    pub trial_spawners: HashMap<String, LazyJson>,
}

/// JSON, разбираемый при первом чтении: таблиц добычи полторы тысячи, и
/// разобранными они занимали 7 МБ, а миру нужны десятки.
#[derive(Clone, Debug)]
pub struct LazyJson {
    text: Box<serde_json::value::RawValue>,
    value: std::sync::OnceLock<serde_json::Value>,
}

impl std::ops::Deref for LazyJson {
    type Target = serde_json::Value;

    fn deref(&self) -> &serde_json::Value {
        // `RawValue` уже проверен разбором файла.
        self.value
            .get_or_init(|| serde_json::from_str(self.text.get()).unwrap_or_default())
    }
}

impl From<serde_json::Value> for LazyJson {
    fn from(value: serde_json::Value) -> Self {
        let text = serde_json::value::to_raw_value(&value).unwrap_or_default();
        Self {
            text,
            value: std::sync::OnceLock::new(),
        }
    }
}

impl serde::Serialize for LazyJson {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.text.serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for LazyJson {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self {
            text: serde::Deserialize::deserialize(d)?,
            value: std::sync::OnceLock::new(),
        })
    }
}

impl BlockLoot {
    /// Таблица по ключу. Старые ключи блоков без `blocks/` тоже понимаются:
    /// так их видел дроп блоков до появления `/loot`.
    pub fn table(&self, name: &str) -> Option<&serde_json::Value> {
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        let found = self.tables.get(&name).or_else(|| {
            let path = name.strip_prefix("minecraft:")?;
            self.tables.get(&format!("minecraft:blocks/{path}"))
        });
        found.map(|json| &**json)
    }
}

/// Лут через сводку `loot.json`.
pub fn load_block_loot_cached(root: &Path) -> Result<BlockLoot, DataError> {
    // v3: ключом стала полная дорожка таблицы, а не одно имя файла.
    let path = derived(root, "loot.v4.json");
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(loot) = serde_json::from_str(&text)
    {
        return Ok(loot);
    }
    let mut loot = BlockLoot::default();
    let base = root.join("data/minecraft");
    let mut files = Vec::new();
    let tables = base.join("loot_table");
    collect_json(&tables, &mut files);
    for p in files.drain(..) {
        // Путь как он записан в моде и в `/loot`: `chests/village/...`,
        // `entities/zombie`, `blocks/stone`.
        let stem = p.with_extension("");
        let Ok(rel) = stem.strip_prefix(&tables) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        loot.tables
            .insert(format!("minecraft:{rel}"), read_json(&p)?.into());
    }
    let pred = base.join("predicate");
    collect_json(&pred, &mut files);
    for p in files {
        if let Ok(rel) = p.with_extension("").strip_prefix(&pred) {
            let id = rel.to_string_lossy().replace('\\', "/");
            loot.predicates
                .insert(format!("minecraft:{id}"), read_json(&p)?.into());
        }
    }
    let trials = base.join("trial_spawner");
    let mut files = Vec::new();
    collect_json(&trials, &mut files);
    for p in files {
        if let Ok(rel) = p.with_extension("").strip_prefix(&trials) {
            let id = rel.to_string_lossy().replace('\\', "/");
            loot.trial_spawners
                .insert(format!("minecraft:{id}"), read_json(&p)?.into());
        }
    }
    let text = serde_json::to_string(&loot).map_err(|e| DataError::Io(e.to_string()))?;
    write_derived(&path, &text)?;
    Ok(loot)
}

fn collect_json(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_json(&p, out);
        } else if p.extension().is_some_and(|x| x == "json") {
            out.push(p);
        }
    }
}

/// Лут, разбираемый в фоне: сервер принимает игроков, не дожидаясь таблиц,
/// а первый дроп ждёт готовности.
pub struct LootSource {
    /// Корень данных для отложенной загрузки при первом обращении.
    root: std::sync::Mutex<Option<std::path::PathBuf>>,
    value: std::sync::OnceLock<BlockLoot>,
    ready: std::sync::Mutex<bool>,
    signal: std::sync::Condvar,
}

impl std::fmt::Debug for LootSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LootSource")
            .field("ready", &self.value.get().is_some())
            .finish()
    }
}

impl Default for LootSource {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for LootSource {
    type Target = BlockLoot;

    /// Ждёт разбора, если он ещё идёт: несколько десятков миллисекунд.
    fn deref(&self) -> &BlockLoot {
        if let Some(v) = self.value.get() {
            return v;
        }
        self.ensure_loaded();
        if let Some(v) = self.value.get() {
            return v;
        }
        let mut ready = self.ready.lock().unwrap();
        while !*ready {
            ready = self.signal.wait(ready).unwrap();
        }
        drop(ready);
        // Готовность выставлена уже после заполнения.
        self.value.get().expect("loot is ready")
    }
}

impl LootSource {
    pub fn new() -> Self {
        Self {
            root: std::sync::Mutex::new(None),
            value: std::sync::OnceLock::new(),
            ready: std::sync::Mutex::new(false),
            signal: std::sync::Condvar::new(),
        }
    }

    /// Таблицы лута грузятся при первом обращении: до первого дропа блока или
    /// команды `/loot` они не занимают память (разобранный JSON — мегабайты).
    pub fn lazy(root: &Path) -> Arc<Self> {
        Arc::new(Self {
            root: std::sync::Mutex::new(Some(root.to_path_buf())),
            value: std::sync::OnceLock::new(),
            ready: std::sync::Mutex::new(false),
            signal: std::sync::Condvar::new(),
        })
    }

    fn ensure_loaded(&self) {
        let root = self.root.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(root) = root else { return };
        let loot = load_block_loot_cached(&root).unwrap_or_else(|error| {
            tracing::warn!("loot tables: {error}");
            BlockLoot::default()
        });
        let _ = self.value.set(loot);
        *self.ready.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.signal.notify_all();
    }

    /// Загружает таблицы на своём потоке; ошибки уходят в лог, лут остаётся пустым.
    /// Готовность выставляется всегда: падение потока не должно подвесить дроп.
    pub fn load_in_background(root: &Path) -> Arc<Self> {
        let source = Arc::new(Self::new());
        let this = source.clone();
        let root = root.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("loot".into())
            .spawn(move || {
                // Отметка на случай паники: `Deref` ждёт именно её.
                let _ready = MarkReady(this.clone());
                let loot = load_block_loot_cached(&root).unwrap_or_else(|error| {
                    tracing::warn!("loot tables: {error}");
                    BlockLoot::default()
                });
                this.set(loot);
            });
        if let Err(error) = spawned {
            tracing::warn!("loot tables: cannot start loader: {error}");
            source.set(BlockLoot::default());
        }
        source
    }

    pub fn set(&self, loot: BlockLoot) {
        let _ = self.value.set(loot);
        *self.ready.lock().unwrap() = true;
        self.signal.notify_all();
    }
}

/// Отмечает готовность при выходе из области видимости, включая панику.
struct MarkReady(Arc<LootSource>);

impl Drop for MarkReady {
    fn drop(&mut self) {
        if self.0.value.get().is_none() {
            self.0.set(BlockLoot::default());
        }
    }
}

/// `load_items` через сводку `items.v12.tsv`: имя, стопка, питьё, броня, урон, копья, щит, тотем, оружие, эффекты поедания, перезарядка и для еды — сытость.
pub fn load_items_cached(
    root: &Path,
    items: &HashMap<String, i32>,
) -> Result<Vec<ItemInfo>, DataError> {
    let path = derived(root, "items.v12.tsv");
    let len = items.values().max().map_or(0, |&m| m as usize + 1);
    if let Ok(text) = std::fs::read_to_string(&path) {
        let mut out = vec![ItemInfo::default(); len];
        // Строка другой версии — сводка чужая: предмет без свойств хуже
        // повторного чтения отчётов.
        let whole = text.lines().all(|line| {
            let parsed = parse_item_line(line, items);
            if let Some((id, info)) = parsed {
                out[id] = info;
                return true;
            }
            line.split('\t')
                .next()
                .is_some_and(|n| !items.contains_key(n))
        });
        if whole {
            return Ok(out);
        }
    }
    let out = load_items(root, items)?;
    let mut lines: Vec<String> = items
        .iter()
        .map(|(name, &id)| item_line(name, &out[id as usize]))
        .collect();
    lines.sort();
    write_derived(&path, &(lines.join("\n") + "\n"))?;
    Ok(out)
}

/// Слот экипировки (`EquipmentSlot`) по имени.
fn equip_slot(name: &str) -> Option<&'static str> {
    [
        "mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle",
    ]
    .into_iter()
    .find(|s| *s == name)
}

/// `name, max_stack, equip (-), max_damage, fuel, секунды питья (-), остаток (-),
/// броня, прочность брони, урон, скорость атаки, взмах (вид,тики)`
/// и для еды — сытость, насыщение, можно ли всегда, секунды. Поля через табуляцию.
fn item_line(name: &str, i: &ItemInfo) -> String {
    let fuel = i.fuel.map_or("-".to_owned(), |f| {
        format!(
            "{},{},{};{},{},{}",
            f.burn[0], f.burn[1], f.burn[2], f.speed[0], f.speed[1], f.speed[2]
        )
    });
    let drink = match i.drink {
        Some(d) => format!(
            "{}\t{}",
            d.seconds,
            if d.remainder < 0 {
                "-".to_owned()
            } else {
                d.remainder.to_string()
            }
        ),
        None => "-\t-".to_owned(),
    };
    let range = i.attack_range.map_or("-".to_owned(), |a| {
        format!(
            "{},{},{},{},{},{}",
            a.min_reach,
            a.max_reach,
            a.min_creative_reach,
            a.max_creative_reach,
            a.hitbox_margin,
            a.mob_factor
        )
    });
    let cond = |c: Option<KineticCondition>| {
        c.map_or("-".to_owned(), |c| {
            format!(
                "{},{},{}",
                c.max_duration_ticks, c.min_speed, c.min_relative_speed
            )
        })
    };
    let kinetic = i.kinetic.map_or("-".to_owned(), |k| {
        format!(
            "{};{};{};{};{};{};{};{};{}",
            k.contact_cooldown_ticks,
            k.delay_ticks,
            k.forward_movement,
            k.damage_multiplier,
            cond(k.dismount),
            cond(k.knockback),
            cond(k.damage),
            k.sound.unwrap_or("-"),
            k.hit_sound.unwrap_or("-")
        )
    });
    let piercing = i.piercing.map_or("-".to_owned(), |p| {
        format!(
            "{};{};{};{}",
            u8::from(p.deals_knockback),
            u8::from(p.dismounts),
            p.sound.unwrap_or("-"),
            p.hit_sound.unwrap_or("-")
        )
    });
    let blocks = i.blocks.map_or("-".to_owned(), |b| {
        let reductions = b
            .reductions
            .iter()
            .map(|r| {
                format!(
                    "{},{},{},{}",
                    r.angle_deg,
                    r.kind.unwrap_or("-"),
                    r.base,
                    r.factor
                )
            })
            .collect::<Vec<_>>()
            .join(">");
        format!(
            "{};{};{};{};{};{};{};{}",
            b.block_delay_ticks,
            b.item_damage_threshold,
            b.item_damage_base,
            b.item_damage_factor,
            b.bypassed_by.unwrap_or("-"),
            b.block_sound.unwrap_or("-"),
            b.disable_sound.unwrap_or("-"),
            reductions
        )
    });
    let death = i.death_protection.map_or("-".to_owned(), |d| {
        let effects = d
            .effects
            .iter()
            .map(|e| format!("{},{},{}", e.id, e.amplifier, e.duration))
            .collect::<Vec<_>>()
            .join(">");
        format!("{};{}", u8::from(d.clear_all), effects)
    });
    let weapon = i.weapon.map_or("-".to_owned(), |w| {
        format!(
            "{};{}",
            w.item_damage_per_attack, w.disable_blocking_for_seconds
        )
    });
    let cooldown = i.use_cooldown.map_or("-".to_owned(), |c| match c.group {
        None => c.seconds.to_string(),
        Some(group) => format!("{},{group}", c.seconds),
    });
    let head = format!(
        "{name}\t{}\t{}\t{}\t{fuel}\t{drink}\t{}\t{}\t{}\t{}\t{},{},{}",
        i.max_stack,
        format_args!(
            "{};{}",
            i.equip.unwrap_or("-"),
            i.equip_sound.unwrap_or_default()
        ),
        i.max_damage,
        i.armor,
        i.toughness,
        i.attack,
        i.attack_speed,
        i.swing.0,
        i.swing.1,
        i.rarity
    );
    let head = format!(
        "{head}\t{range}\t{kinetic}\t{piercing}\t{blocks}\t{death}\t{weapon}\t{}\t{cooldown}\t{}",
        consume_line(i.consume),
        i.compost
    );
    match i.food {
        Some(f) => format!(
            "{head}\t{}\t{}\t{}\t{}\t{}",
            f.nutrition, f.saturation, f.can_always_eat, f.seconds, f.remainder
        ),
        None => head,
    }
}

fn consume_line(effects: &[ConsumeEffect]) -> String {
    if effects.is_empty() {
        return "-".to_owned();
    }
    effects
        .iter()
        .map(|effect| match effect.kind {
            ConsumeKind::Clear => "clear".to_owned(),
            ConsumeKind::Teleport => format!("teleport,{}", effect.diameter),
            ConsumeKind::Sound => format!("sound,{}", effect.sound.unwrap_or("")),
            ConsumeKind::Remove => format!("remove,{}", effect.remove.join(">")),
            ConsumeKind::Apply => {
                let body = effect
                    .effects
                    .iter()
                    .map(|e| format!("{},{},{}", e.id, e.amplifier, e.duration))
                    .collect::<Vec<_>>()
                    .join(">");
                format!("apply,{},{body}", effect.probability)
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn parse_consume_line(text: &str) -> Option<&'static [ConsumeEffect]> {
    if text == "-" {
        return Some(&[]);
    }
    let mut out = Vec::new();
    for part in text.split(';') {
        let mut bits = part.split(',');
        match bits.next()? {
            "clear" => out.push(ConsumeEffect {
                kind: ConsumeKind::Clear,
                probability: 1.0,
                effects: &[],
                remove: &[],
                sound: None,
                diameter: 16.0,
            }),
            "teleport" => out.push(ConsumeEffect {
                kind: ConsumeKind::Teleport,
                probability: 1.0,
                effects: &[],
                remove: &[],
                sound: None,
                diameter: bits.next()?.parse().ok()?,
            }),
            "sound" => out.push(ConsumeEffect {
                kind: ConsumeKind::Sound,
                probability: 1.0,
                effects: &[],
                remove: &[],
                sound: Some(leak_str(bits.next()?.to_owned())),
                diameter: 16.0,
            }),
            "remove" => {
                let names = bits
                    .next()?
                    .split('>')
                    .filter(|n| !n.is_empty())
                    .map(|n| leak_str(n.to_owned()))
                    .collect::<Vec<_>>();
                out.push(ConsumeEffect {
                    kind: ConsumeKind::Remove,
                    probability: 1.0,
                    effects: &[],
                    remove: Box::leak(names.into_boxed_slice()),
                    sound: None,
                    diameter: 16.0,
                });
            }
            "apply" => {
                let probability = bits.next()?.parse().ok()?;
                let rest = bits.collect::<Vec<_>>().join(",");
                let mut effects = Vec::new();
                if !rest.is_empty() {
                    for one in rest.split('>') {
                        let mut f = one.split(',');
                        effects.push(DeathEffectInfo {
                            id: leak_str(f.next()?.to_owned()),
                            amplifier: f.next()?.parse().ok()?,
                            duration: f.next()?.parse().ok()?,
                        });
                    }
                }
                out.push(ConsumeEffect {
                    kind: ConsumeKind::Apply,
                    probability,
                    effects: leak_effects(&effects),
                    remove: &[],
                    sound: None,
                    diameter: 16.0,
                });
            }
            _ => return None,
        }
    }
    Some(Box::leak(out.into_boxed_slice()))
}

fn parse_item_line(line: &str, items: &HashMap<String, i32>) -> Option<(usize, ItemInfo)> {
    let mut f = line.split('\t');
    let id = *items.get(f.next()?)? as usize;
    let max_stack = f.next()?.parse().ok()?;
    let (equip, equip_sound) = f.next()?.split_once(';')?;
    let equip = equip_slot(equip);
    let equip_sound = (!equip_sound.is_empty()).then(|| leak_str(equip_sound.to_owned()));
    let max_damage = f.next()?.parse().ok()?;
    let fuel = match f.next()? {
        "-" => None,
        s => {
            let (b, sp) = s.split_once(';')?;
            let b: Vec<i32> = b
                .split(',')
                .map(|x| x.parse().ok())
                .collect::<Option<_>>()?;
            let sp: Vec<f32> = sp
                .split(',')
                .map(|x| x.parse().ok())
                .collect::<Option<_>>()?;
            Some(Fuel {
                burn: b.try_into().ok()?,
                speed: sp.try_into().ok()?,
            })
        }
    };
    let drink_seconds = f.next()?;
    let drink_rest = f.next()?;
    let drink = if drink_seconds == "-" {
        None
    } else {
        Some(Drink {
            seconds: drink_seconds.parse().ok()?,
            remainder: if drink_rest == "-" {
                -1
            } else {
                drink_rest.parse().ok()?
            },
        })
    };
    let armor = f.next()?.parse().ok()?;
    let toughness = f.next()?.parse().ok()?;
    let attack = f.next()?.parse().ok()?;
    let attack_speed = f.next()?.parse().ok()?;
    let (kind, duration) = f.next()?.split_once(',')?;
    let (duration, rarity) = duration.split_once(',')?;
    let swing = (kind.parse().ok()?, duration.parse().ok()?);
    let rarity = rarity.parse().ok()?;
    let attack_range = match f.next()? {
        "-" => None,
        s => {
            let values: Vec<f32> = s
                .split(',')
                .map(|x| x.parse().ok())
                .collect::<Option<_>>()?;
            let [
                min_reach,
                max_reach,
                min_creative_reach,
                max_creative_reach,
                hitbox_margin,
                mob_factor,
            ] = <[f32; 6]>::try_from(values).ok()?;
            Some(AttackRangeInfo {
                min_reach,
                max_reach,
                min_creative_reach,
                max_creative_reach,
                hitbox_margin,
                mob_factor,
            })
        }
    };
    let parse_cond = |s: &str| -> Option<Option<KineticCondition>> {
        if s == "-" {
            return Some(None);
        }
        let v: Vec<&str> = s.split(',').collect();
        if v.len() != 3 {
            return None;
        }
        Some(Some(KineticCondition {
            max_duration_ticks: v[0].parse().ok()?,
            min_speed: v[1].parse().ok()?,
            min_relative_speed: v[2].parse().ok()?,
        }))
    };
    let kinetic = match f.next()? {
        "-" => None,
        s => {
            let v: Vec<&str> = s.split(';').collect();
            if v.len() != 9 {
                return None;
            }
            Some(KineticWeaponInfo {
                contact_cooldown_ticks: v[0].parse().ok()?,
                delay_ticks: v[1].parse().ok()?,
                forward_movement: v[2].parse().ok()?,
                damage_multiplier: v[3].parse().ok()?,
                dismount: parse_cond(v[4])?,
                knockback: parse_cond(v[5])?,
                damage: parse_cond(v[6])?,
                sound: (v[7] != "-").then(|| leak_str(v[7].to_owned())),
                hit_sound: (v[8] != "-").then(|| leak_str(v[8].to_owned())),
            })
        }
    };
    let piercing = match f.next()? {
        "-" => None,
        s => {
            let v: Vec<&str> = s.split(';').collect();
            if v.len() != 4 {
                return None;
            }
            Some(PiercingWeaponInfo {
                deals_knockback: v[0] != "0",
                dismounts: v[1] != "0",
                sound: (v[2] != "-").then(|| leak_str(v[2].to_owned())),
                hit_sound: (v[3] != "-").then(|| leak_str(v[3].to_owned())),
            })
        }
    };
    let blocks = match f.next()? {
        "-" => None,
        s => {
            let v: Vec<&str> = s.split(';').collect();
            if v.len() != 8 {
                return None;
            }
            let reduction = |s: &str| -> Option<BlockDamageReduction> {
                let p: Vec<&str> = s.split(',').collect();
                if p.len() != 4 {
                    return None;
                }
                Some(BlockDamageReduction {
                    angle_deg: p[0].parse().ok()?,
                    kind: (p[1] != "-").then(|| leak_str(p[1].to_owned())),
                    base: p[2].parse().ok()?,
                    factor: p[3].parse().ok()?,
                })
            };
            let reductions: Vec<BlockDamageReduction> = v[7]
                .split('>')
                .filter(|r| !r.is_empty())
                .map(reduction)
                .collect::<Option<_>>()?;
            Some(BlocksAttacksInfo {
                block_delay_ticks: v[0].parse().ok()?,
                reductions: Box::leak(reductions.into_boxed_slice()),
                item_damage_threshold: v[1].parse().ok()?,
                item_damage_base: v[2].parse().ok()?,
                item_damage_factor: v[3].parse().ok()?,
                bypassed_by: (v[4] != "-").then(|| leak_str(v[4].to_owned())),
                block_sound: (v[5] != "-").then(|| leak_str(v[5].to_owned())),
                disable_sound: (v[6] != "-").then(|| leak_str(v[6].to_owned())),
            })
        }
    };
    let death_protection = match f.next()? {
        "-" => None,
        s => {
            let v: Vec<&str> = s.split(';').collect();
            if v.len() != 2 {
                return None;
            }
            let effect = |s: &str| -> Option<DeathEffectInfo> {
                let p: Vec<&str> = s.split(',').collect();
                if p.len() != 3 {
                    return None;
                }
                Some(DeathEffectInfo {
                    id: leak_str(p[0].to_owned()),
                    amplifier: p[1].parse().ok()?,
                    duration: p[2].parse().ok()?,
                })
            };
            let effects: Vec<DeathEffectInfo> = v[1]
                .split('>')
                .filter(|e| !e.is_empty())
                .map(effect)
                .collect::<Option<_>>()?;
            Some(DeathProtectionInfo {
                clear_all: v[0] != "0",
                effects: Box::leak(effects.into_boxed_slice()),
            })
        }
    };
    let weapon = match f.next()? {
        "-" => None,
        s => {
            let v: Vec<&str> = s.split(';').collect();
            if v.len() != 2 {
                return None;
            }
            Some(WeaponInfo {
                item_damage_per_attack: v[0].parse().ok()?,
                disable_blocking_for_seconds: v[1].parse().ok()?,
            })
        }
    };
    let consume = parse_consume_line(f.next()?)?;
    let use_cooldown = match f.next()? {
        "-" => None,
        s => {
            let (seconds, group) = match s.split_once(',') {
                Some((seconds, group)) => (seconds, Some(leak_str(group.to_owned()))),
                None => (s, None),
            };
            Some(UseCooldown {
                seconds: seconds.parse().ok()?,
                group,
            })
        }
    };
    let compost = f.next()?.parse().ok()?;
    let food = match (f.next(), f.next(), f.next(), f.next(), f.next()) {
        (Some(n), Some(s), Some(a), Some(sec), Some(rest)) => Some(Food {
            nutrition: n.parse().ok()?,
            saturation: s.parse().ok()?,
            can_always_eat: a.parse().ok()?,
            seconds: sec.parse().ok()?,
            remainder: rest.parse().ok()?,
        }),
        _ => None,
    };
    Some((
        id,
        ItemInfo {
            max_stack,
            food,
            drink,
            consume,
            equip,
            equip_sound,
            max_damage,
            fuel,
            armor,
            toughness,
            attack,
            attack_speed,
            swing,
            rarity,
            attack_range,
            kinetic,
            piercing,
            blocks,
            death_protection,
            weapon,
            use_cooldown,
            compost,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_source_waits_for_background_parse() {
        let dir = std::env::temp_dir().join(format!("chunkwake-loot-{}", std::process::id()));
        let base = dir.join("data/minecraft");
        std::fs::create_dir_all(base.join("loot_table/blocks")).unwrap();
        std::fs::write(
            base.join("loot_table/blocks/stone.json"),
            r#"{"pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:stone"}]}]}"#,
        )
        .unwrap();
        let source = LootSource::load_in_background(&dir);
        // Первое обращение ждёт разбора, а не отдаёт пустые таблицы.
        assert!(source.tables.contains_key("minecraft:blocks/stone"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dimension_type_loads_from_custom_namespace() {
        let dir =
            std::env::temp_dir().join(format!("chunkwake-dimension-type-{}", std::process::id()));
        let path = dir.join("data/custom/dimension_type/deep.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"min_y":-128,"height":256,"has_skylight":false}"#).unwrap();
        let kind = DimensionType::load(&dir, "custom:deep").unwrap();
        assert_eq!(
            (kind.min_y, kind.height, kind.has_skylight),
            (-128, 256, false)
        );
        for bad in [
            "../escape",
            "custom:../escape",
            "a/../../escape",
            "/abs",
            "custom:a//b",
            "custom:Upper",
            "custom:pack.",
        ] {
            assert!(DimensionType::load(&dir, bad).is_err(), "{bad:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn light_rows_are_one_pass() {
        let dir = std::env::temp_dir().join(format!("chunkwake-light-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("reports")).unwrap();
        std::fs::write(
            dir.join("reports/light.csv"),
            "0,15,1,-1.0,0,0\n15,0,0,1.5,1,63\n",
        )
        .unwrap();
        let rows = load_light_rows(&dir).unwrap();
        assert_eq!(rows.light, vec![(0, 15, true), (15, 0, false)]);
        assert_eq!(rows.hardness, vec![-1.0, 1.5]);
        assert_eq!(rows.sturdy, vec![0, 63]);
        assert_eq!(rows.requires_tool, vec![false, true]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Ваниль 26.3 пишет `{id: furnace, properties: {lit: "true"}}`: без
    /// дополнения умолчаниями такой блок загрузился бы воздухом.
    #[test]
    fn partial_properties_take_defaults() {
        let b = Blocks::parse(&serde_json::json!({
            "minecraft:furnace": { "states": [
                { "id": 1, "properties": { "facing": "north", "lit": "true" } },
                { "default": true, "id": 2, "properties": { "facing": "north", "lit": "false" } },
                { "id": 3, "properties": { "facing": "south", "lit": "true" } },
                { "id": 4, "properties": { "facing": "south", "lit": "false" } }
            ] }
        }))
        .unwrap();
        let id = |p: &[(&str, &str)]| {
            let p: Vec<_> = p
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            b.state_id("minecraft:furnace", &p)
        };
        assert_eq!(id(&[]), Some(2));
        assert_eq!(id(&[("lit", "true")]), Some(1));
        assert_eq!(id(&[("facing", "south")]), Some(4));
        assert_eq!(id(&[("lit", "true"), ("facing", "south")]), Some(3));
        // Чужое свойство или значение не портит остальные.
        assert_eq!(
            id(&[("facing", "up"), ("lit", "true"), ("x", "1")]),
            Some(1)
        );
        assert_eq!(b.state_id("minecraft:nope", &[]), None);
    }

    #[test]
    fn default_states() {
        let json = serde_json::json!({
            "minecraft:grass_block": { "states": [
                { "id": 8, "properties": { "snowy": "true" } },
                { "default": true, "id": 9, "properties": { "snowy": "false" } }
            ]}
        });
        let b = Blocks::parse(&json).unwrap();
        assert_eq!(b.default_state("minecraft:grass_block").unwrap(), 9);
        assert_eq!(
            b.state(8),
            Some(("minecraft:grass_block", &[("snowy", "true")][..]))
        );
        assert_eq!(
            b.state_id("minecraft:grass_block", &[("snowy".into(), "false".into())]),
            Some(9)
        );
        assert!(b.default_state("minecraft:nope").is_err());
    }
}

#[cfg(test)]
mod loot_tests {
    use super::*;

    #[test]
    fn food_component() {
        let c = serde_json::json!({"minecraft:food": {"nutrition": 5, "saturation": 6.0}, "minecraft:consumable": {}});
        let items = HashMap::new();
        let f = parse_food(&c, &items).unwrap();
        assert_eq!(
            (
                f.nutrition,
                f.saturation,
                f.can_always_eat,
                f.seconds,
                f.remainder
            ),
            (5, 6.0, false, 1.6, -1)
        );
        let c = serde_json::json!({"minecraft:food": {"nutrition": 6, "saturation": 1.2, "can_always_eat": true},
            "minecraft:consumable": {"consume_seconds": 2.0}});
        let f = parse_food(&c, &items).unwrap();
        assert!(f.can_always_eat);
        assert_eq!(f.seconds, 2.0);
        assert_eq!(parse_food(&serde_json::json!({}), &items), None);
    }

    #[test]
    fn potion_is_a_drink() {
        let items = HashMap::from([("minecraft:glass_bottle".to_string(), 4)]);
        let c = serde_json::json!({
            "minecraft:consumable": {"animation": "drink"},
            "minecraft:potion_contents": {},
            "minecraft:use_remainder": {"id": "minecraft:glass_bottle"}
        });
        let d = parse_drink(&c, &items).unwrap();
        assert_eq!((d.seconds, d.remainder), (1.6, 4));
        let food = serde_json::json!({
            "minecraft:food": {"nutrition": 1, "saturation": 1.0},
            "minecraft:potion_contents": {}
        });
        assert!(parse_drink(&food, &items).is_none());
    }

    #[test]
    fn ominous_bottle_is_a_drink_and_milk_is_not() {
        let items = HashMap::from([("minecraft:bucket".to_owned(), 9)]);
        let bottle = serde_json::json!({
            "minecraft:consumable": {"animation": "drink"},
            "minecraft:ominous_bottle_amplifier": 0
        });
        let d = parse_drink(&bottle, &items).unwrap();
        assert_eq!((d.seconds, d.remainder), (1.6, -1));
        let milk = serde_json::json!({
            "minecraft:consumable": {
                "animation": "drink",
                "on_consume_effects": [{"type": "minecraft:clear_all_effects"}]
            },
            "minecraft:use_remainder": {"id": "minecraft:bucket"}
        });
        let milk_drink = parse_drink(&milk, &items).unwrap();
        assert_eq!(milk_drink.remainder, 9);
        assert_eq!(parse_consume(&milk)[0].kind, ConsumeKind::Clear);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/vanilla-cache/26.4.1");
        let file = root.join("reports/minecraft/components/item/ominous_bottle.json");
        if !file.is_file() {
            return;
        }
        let named = HashMap::from([
            ("minecraft:ominous_bottle".to_owned(), 1),
            ("minecraft:potion".to_owned(), 2),
            ("minecraft:milk_bucket".to_owned(), 3),
            ("minecraft:honey_bottle".to_owned(), 4),
            ("minecraft:glass_bottle".to_owned(), 5),
            ("minecraft:bucket".to_owned(), 6),
            ("minecraft:chicken".to_owned(), 7),
            ("minecraft:chorus_fruit".to_owned(), 8),
            ("minecraft:ender_pearl".to_owned(), 9),
            ("minecraft:wind_charge".to_owned(), 10),
        ]);
        let loaded = load_items(&root, &named).expect("предметы");
        let bottle = loaded[1].drink.expect("зловещая бутылка пьётся");
        assert_eq!((bottle.seconds, bottle.remainder), (1.6, -1));
        assert_eq!(loaded[1].consume[0].kind, ConsumeKind::Sound);
        assert_eq!(loaded[2].drink.expect("зелье").remainder, 5);
        let milk = loaded[3].drink.expect("молоко пьётся");
        assert_eq!(milk.remainder, 6);
        assert_eq!(loaded[3].consume[0].kind, ConsumeKind::Clear);
        let honey = loaded[4].food.expect("мёд — еда");
        assert!(loaded[4].drink.is_none());
        assert_eq!((honey.seconds, honey.remainder), (2.0, 5));
        assert_eq!(loaded[4].consume[0].kind, ConsumeKind::Remove);
        assert_eq!(loaded[4].consume[0].remove, ["minecraft:poison"]);
        assert!((loaded[7].consume[0].probability - 0.3).abs() < 0.001);
        assert_eq!(loaded[8].consume[0].kind, ConsumeKind::Teleport);
        assert_eq!(loaded[8].consume[0].diameter, 16.0);
        let chorus = loaded[8].use_cooldown.expect("хорус");
        assert!(chorus.group.is_none());
        assert!((chorus.seconds - 1.0).abs() < 0.001);
        let pearl = loaded[9].use_cooldown.expect("жемчуг");
        assert!(pearl.group.is_none());
        assert!((pearl.seconds - 1.0).abs() < 0.001);
        let wind = loaded[10].use_cooldown.expect("заряд ветра");
        assert!(wind.group.is_none());
        assert!((wind.seconds - 0.5).abs() < 0.001);
    }

    #[test]
    fn use_cooldown_group_is_optional() {
        let plain = serde_json::json!({"minecraft:use_cooldown": {"seconds": 0.5}});
        let cool = parse_use_cooldown(&plain).unwrap();
        assert_eq!(cool.seconds, 0.5);
        assert!(cool.group.is_none());
        let grouped = serde_json::json!({
            "minecraft:use_cooldown": {
                "seconds": 1.0,
                "cooldown_group": "minecraft:ender_pearl"
            }
        });
        assert_eq!(
            parse_use_cooldown(&grouped).unwrap().group,
            Some("minecraft:ender_pearl")
        );
        assert!(parse_use_cooldown(&serde_json::json!({})).is_none());
    }

    #[test]
    fn armor_modifiers_sum() {
        let list = serde_json::json!({
            "minecraft:attribute_modifiers": {
                "modifiers": [
                    {"type": "minecraft:armor", "amount": 8.0, "operation": "add_value"},
                    {"type": "minecraft:armor_toughness", "amount": 2.0, "operation": "add_value"},
                    {"type": "minecraft:armor", "amount": 1.0, "operation": "add_multiplied_base"}
                ]
            }
        });
        assert_eq!(parse_armor(&list), (8.0, 2.0));
        let flat = serde_json::json!({
            "minecraft:attribute_modifiers": [
                {"attribute": "minecraft:generic.armor", "amount": 3, "operation": "add"}
            ]
        });
        assert_eq!(parse_armor(&flat), (3.0, 0.0));
    }

    #[test]
    fn item_line_round_trip() {
        let items = HashMap::from([("minecraft:bread".to_string(), 3)]);
        let food = Food {
            nutrition: 5,
            saturation: 6.0,
            can_always_eat: false,
            seconds: 1.6,
            remainder: -1,
        };
        for info in [
            ItemInfo {
                max_stack: 64,
                food: Some(food),
                drink: Some(Drink {
                    seconds: 1.6,
                    remainder: 12,
                }),
                consume: &[],
                equip: Some("head"),
                equip_sound: Some("minecraft:item.armor.equip_turtle"),
                max_damage: 165,
                fuel: Some(Fuel {
                    burn: [1600, 800, 800],
                    speed: [1.0, 2.0, 2.0],
                }),
                armor: 8.0,
                toughness: 2.0,
                attack: 5.0,
                attack_speed: -2.4,
                swing: (2, 13),
                rarity: 3,
                attack_range: None,
                kinetic: None,
                piercing: None,
                blocks: None,
                death_protection: None,
                weapon: None,
                use_cooldown: Some(UseCooldown {
                    seconds: 1.0,
                    group: Some("minecraft:ender_pearl"),
                }),
                compost: 85,
            },
            ItemInfo {
                max_stack: 16,
                food: None,
                ..Default::default()
            },
        ] {
            let line = item_line("minecraft:bread", &info);
            assert_eq!(parse_item_line(&line, &items), Some((3, info)));
        }
    }

    /// Взмах копья из отчёта 26.3 и умолчание у пустого компонента.
    #[test]
    fn swing_from_report() {
        let spear = r##"{"components":{"minecraft:attack_animation":{"type":"stab","duration":13},"minecraft:attack_range":{}}}"##;
        assert_eq!(parse_swing(spear), (2, 13));
        let pretty =
            "\"minecraft:attack_animation\": {\n  \"type\": \"stab\",\n  \"duration\": 21\n},";
        assert_eq!(parse_swing(pretty), (2, 21));
        assert_eq!(
            parse_swing(r#"{"minecraft:attack_animation":{},"x":{"duration":9}}"#),
            DEFAULT_SWING
        );
        assert_eq!(parse_swing("{}"), DEFAULT_SWING);
    }

    /// Копьё 26.3: `attack_range`, `kinetic_weapon` и `piercing_weapon`.
    #[test]
    fn parses_spear_components() {
        let json: serde_json::Value = serde_json::from_str(
            r##"{"components":{
              "minecraft:attack_range":{"hitbox_margin":0.125,"max_creative_reach":6.5,"max_reach":4.5,"min_creative_reach":2.0,"min_reach":2.0,"mob_factor":0.5},
              "minecraft:kinetic_weapon":{"damage_conditions":{"max_duration_ticks":225,"min_relative_speed":4.6},"damage_multiplier":0.95,"delay_ticks":12,"dismount_conditions":{"max_duration_ticks":50,"min_speed":11.0},"forward_movement":0.38,"hit_sound":"minecraft:item.spear.hit","knockback_conditions":{"max_duration_ticks":135,"min_speed":5.1},"sound":"minecraft:item.spear.use"},
              "minecraft:piercing_weapon":{"hit_sound":"minecraft:item.spear.hit","sound":"minecraft:item.spear.attack"}
            }}"##,
        )
        .unwrap();
        let c = &json["components"];
        let range = parse_attack_range(c).unwrap();
        assert_eq!(range.max_reach, 4.5);
        assert_eq!(range.hitbox_margin, 0.125);
        assert_eq!(range.effective_min(false, false), 2.0);
        assert_eq!(range.effective_max(true, false), 6.5);
        assert_eq!(range.effective_max(false, true), 2.25);
        let kinetic = parse_kinetic(c).unwrap();
        assert_eq!(kinetic.delay_ticks, 12);
        assert_eq!(kinetic.use_duration(), 237);
        let damage = kinetic.damage.unwrap();
        assert_eq!(damage.min_relative_speed, 4.6);
        assert!(damage.test(225, 0.0, 4.6, 1.0));
        assert!(!damage.test(226, 0.0, 4.6, 1.0));
        // У моба скорость и относительная скорость масштабируются на 0.2.
        assert!(!damage.test(10, 0.0, 0.9, 0.2));
        assert!(damage.test(10, 0.0, 0.92, 0.2));
        let piercing = parse_piercing(c).unwrap();
        assert!(piercing.deals_knockback);
        assert!(!piercing.dismounts);
        assert_eq!(piercing.sound, Some("minecraft:item.spear.attack"));
    }

    /// Сводка со строками старого вида пересобирается, а не даёт пустые предметы.
    #[test]
    fn stale_item_lines_rebuild_the_cache() {
        let root = std::env::temp_dir().join(format!("chunkwake-stale-{}", std::process::id()));
        let reports = root.join("reports/minecraft/components/item");
        std::fs::create_dir_all(&reports).unwrap();
        let report = r#"{"components": {"minecraft:max_damage": 1561}}"#;
        std::fs::write(reports.join("diamond_pickaxe.json"), report).unwrap();
        let items = HashMap::from([("minecraft:diamond_pickaxe".to_owned(), 0)]);
        let cache = derived(&root, "items.v12.tsv");
        std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
        std::fs::write(&cache, "minecraft:diamond_pickaxe\t1\t-\t1561\n").unwrap();
        let loaded = load_items_cached(&root, &items).unwrap();
        assert_eq!(loaded[0].max_damage, 1561);
        assert_ne!(
            std::fs::read_to_string(&cache).unwrap(),
            "minecraft:diamond_pickaxe\t1\t-\t1561\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Сводка `items.v6.tsv` сохраняет компоненты копья.
    #[test]
    fn item_line_keeps_spear_components() {
        let items = HashMap::from([("minecraft:iron_spear".to_string(), 5)]);
        let info = ItemInfo {
            attack: 2.0,
            attack_speed: -2.947_368_4,
            swing: (2, 19),
            rarity: 0,
            attack_range: Some(AttackRangeInfo {
                min_reach: 2.0,
                max_reach: 4.5,
                min_creative_reach: 2.0,
                max_creative_reach: 6.5,
                hitbox_margin: 0.125,
                mob_factor: 0.5,
            }),
            kinetic: Some(KineticWeaponInfo {
                contact_cooldown_ticks: 10,
                delay_ticks: 12,
                dismount: Some(KineticCondition {
                    max_duration_ticks: 50,
                    min_speed: 11.0,
                    min_relative_speed: 0.0,
                }),
                knockback: None,
                damage: Some(KineticCondition {
                    max_duration_ticks: 225,
                    min_speed: 0.0,
                    min_relative_speed: 4.6,
                }),
                forward_movement: 0.38,
                damage_multiplier: 0.95,
                sound: Some("minecraft:item.spear.use"),
                hit_sound: Some("minecraft:item.spear.hit"),
            }),
            piercing: Some(PiercingWeaponInfo {
                deals_knockback: true,
                dismounts: false,
                sound: Some("minecraft:item.spear.attack"),
                hit_sound: Some("minecraft:item.spear.hit"),
            }),
            ..Default::default()
        };
        let line = item_line("minecraft:iron_spear", &info);
        assert_eq!(parse_item_line(&line, &items), Some((5, info)));
    }

    /// Щит и тотем: разбор компонентов 26.3 и сводка предметов.
    #[test]
    fn parses_shield_and_totem() {
        let json: serde_json::Value = serde_json::from_str(
            r##"{"components":{
              "minecraft:blocks_attacks":{"block_delay_seconds":0.25,"block_sound":"minecraft:item.shield.block","bypassed_by":"#minecraft:bypasses_shield","disabled_sound":"minecraft:item.shield.break","item_damage":{"base":1.0,"factor":1.0,"threshold":3.0}},
              "minecraft:death_protection":{"death_effects":[{"type":"minecraft:clear_all_effects"},{"type":"minecraft:apply_effects","effects":[{"amplifier":1,"duration":900,"id":"minecraft:regeneration","show_icon":true},{"duration":800,"id":"minecraft:fire_resistance","show_icon":true}]}]},
              "minecraft:weapon":{"disable_blocking_for_seconds":5.0,"item_damage_per_attack":2}
            }}"##,
        )
        .unwrap();
        let c = &json["components"];
        let blocks = parse_blocks(c).unwrap();
        assert_eq!(blocks.block_delay_ticks, 5);
        assert_eq!(blocks.item_damage(2.9), 0);
        assert_eq!(blocks.item_damage(6.0), 7);
        assert_eq!(blocks.reductions.len(), 1);
        let tags = HashMap::from([(
            "minecraft:bypasses_shield".to_owned(),
            TagSet::from([std::sync::Arc::from("minecraft:on_fire")]),
        )]);
        assert!(blocks.bypasses("minecraft:on_fire", &tags));
        assert!(!blocks.bypasses("minecraft:mob_attack", &tags));
        assert_eq!(
            blocks.resolve_blocked(10.0, 0.0, "minecraft:mob_attack", &tags),
            10.0
        );
        assert_eq!(
            blocks.resolve_blocked(10.0, std::f64::consts::PI, "minecraft:mob_attack", &tags),
            0.0
        );
        let death = parse_death_protection(c).unwrap();
        assert!(death.clear_all);
        assert_eq!(death.effects.len(), 2);
        assert_eq!(death.effects[0].id, "minecraft:regeneration");
        assert_eq!(
            (death.effects[0].amplifier, death.effects[0].duration),
            (1, 900)
        );
        assert_eq!(death.effects[1].id, "minecraft:fire_resistance");
        assert_eq!(death.effects[1].duration, 800);
        let weapon = parse_weapon(c).unwrap();
        assert_eq!(weapon.item_damage_per_attack, 2);
        assert_eq!(weapon.disable_blocking_for_seconds, 5.0);
    }

    #[test]
    fn item_line_keeps_shield_and_totem() {
        let items = HashMap::from([("minecraft:shield".to_string(), 7)]);
        let info = ItemInfo {
            max_damage: 336,
            blocks: Some(BlocksAttacksInfo {
                block_delay_ticks: 5,
                reductions: &[BlockDamageReduction {
                    angle_deg: 90.0,
                    kind: None,
                    base: 0.0,
                    factor: 1.0,
                }],
                item_damage_threshold: 3.0,
                item_damage_base: 1.0,
                item_damage_factor: 1.0,
                bypassed_by: Some("#minecraft:bypasses_shield"),
                block_sound: Some("minecraft:item.shield.block"),
                disable_sound: Some("minecraft:item.shield.break"),
            }),
            death_protection: Some(DeathProtectionInfo {
                clear_all: true,
                effects: &[DeathEffectInfo {
                    id: "minecraft:regeneration",
                    amplifier: 1,
                    duration: 900,
                }],
            }),
            weapon: Some(WeaponInfo {
                item_damage_per_attack: 2,
                disable_blocking_for_seconds: 5.0,
            }),
            ..Default::default()
        };
        let line = item_line("minecraft:shield", &info);
        assert_eq!(parse_item_line(&line, &items), Some((7, info)));
    }
}

/// Цвет на карте (`MapColor.id`) по id состояния из `reports/map_colors.csv`
/// (выгрузка `ChunkwakeMapColors`): строки `имя;цвет` или `имя[k=v,...];цвет`.
///
/// Файла может не быть (кэш до выгрузки): тогда список пуст и карты не рисуют.
pub fn load_map_colors(root: &Path, blocks: &Blocks) -> Result<Vec<u8>, DataError> {
    let path = root.join("reports/map_colors.csv");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(DataError::Io(format!("read {}: {e}", path.display()))),
    };
    let mut by_key: HashMap<&str, u8> = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        let parsed = line
            .rsplit_once(';')
            .and_then(|(k, c)| Some((k, c.trim().parse::<u8>().ok()?)));
        let Some((key, color)) = parsed else {
            return Err(DataError::Format {
                file: path.display().to_string(),
                msg: format!("line {}: {line:?}", i + 1),
            });
        };
        by_key.insert(key, color);
    }
    let states = blocks.states();
    Ok(states
        .iter()
        .map(|s| {
            s.as_ref().map_or(0, |(name, props)| {
                let list: Vec<_> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
                by_key
                    .get(format!("{name}[{}]", list.join(",")).as_str())
                    .or_else(|| by_key.get(name))
                    .copied()
                    .unwrap_or(0)
            })
        })
        .collect())
}

/// Физика состояний блоков из `reports/shapes.csv` (выгрузка `ChunkwakeShapes`).
#[derive(Debug, Clone, Default)]
pub struct BlockPhysics {
    /// `Block.getFriction` по id состояния.
    pub friction: Vec<f32>,
    /// `getSpeedFactor` (душевой песок, мёд).
    pub speed: Vec<f32>,
    /// `getJumpFactor` (мёд).
    pub jump: Vec<f32>,
    /// Индекс формы в `boxes` по id состояния.
    pub shape: Vec<u32>,
    /// Разные формы коллизии: коробки `x0 y0 z0 x1 y1 z1` в долях блока.
    pub boxes: Vec<Vec<[f64; 6]>>,
    /// `reports/block_traits.csv` по id состояния (строки для API плагинов,
    /// формат — `ChunkwakeBlockTraits`); пусто — старый кэш.
    pub traits: Vec<&'static str>,
    /// Группы звуков из того же файла (`S …`).
    pub sounds: Vec<String>,
}

impl BlockPhysics {
    /// Коробки коллизии состояния; неизвестное — полный куб.
    pub fn boxes_of(&self, state: u32) -> &[[f64; 6]] {
        const FULL: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        self.shape
            .get(state as usize)
            .map_or(FULL, |&i| self.boxes[i as usize].as_slice())
    }
}

/// Строки `reports/shapes.csv`: `трение,скорость,прыжок,коробки через |`.
pub fn load_physics(root: &Path) -> Result<BlockPhysics, DataError> {
    let path = root.join("reports/shapes.csv");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
    let bad = |i: usize, line: &str| DataError::Format {
        file: path.display().to_string(),
        msg: format!("line {}: {line:?}", i + 1),
    };
    let mut out = BlockPhysics::default();
    let traits = std::fs::read_to_string(root.join("reports/block_traits.csv")).unwrap_or_default();
    for line in traits.lines() {
        match line.strip_prefix("S ") {
            Some(sound) => out.sounds.push(sound.to_owned()),
            None => out.traits.push(intern(line)),
        }
    }
    let mut seen: HashMap<String, u32> = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        let mut f = line.splitn(4, ',');
        let mut num = || f.next().and_then(|v| v.trim().parse::<f32>().ok());
        let (Some(fr), Some(sp), Some(ju)) = (num(), num(), num()) else {
            return Err(bad(i, line));
        };
        let shape = f.next().unwrap_or("").trim();
        let next = seen.len() as u32;
        let idx = match seen.get(shape) {
            Some(&k) => k,
            None => {
                let mut boxes = Vec::new();
                for b in shape.split('|').filter(|b| !b.is_empty()) {
                    let v: Vec<f64> = b.split(' ').filter_map(|x| x.parse().ok()).collect();
                    let a: [f64; 6] = v.try_into().map_err(|_| bad(i, line))?;
                    boxes.push(a);
                }
                out.boxes.push(boxes);
                seen.insert(shape.to_string(), next);
                next
            }
        };
        out.friction.push(fr);
        out.speed.push(sp);
        out.jump.push(ju);
        out.shape.push(idx);
    }
    Ok(out)
}

/// Инструмент нотного блока по имени блока (`reports/instruments.csv`).
///
/// Инструмент задаётся свойством блока (`instrument(...)` в
/// `BlockBehaviour.Properties`), поэтому одно значение на блок, а не на
/// состояние. Строки есть только для нестандартных: остальные — `harp`.
#[derive(Debug, Clone, Default)]
pub struct Instruments {
    kinds: HashMap<String, NoteInstrument>,
}

/// Инструменты `NoteBlockInstrument` в порядке, в котором их знает ванила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteInstrument {
    Harp,
    BaseDrum,
    Snare,
    Hat,
    Bass,
    Flute,
    Bell,
    Guitar,
    Chime,
    Xylophone,
    IronXylophone,
    CowBell,
    Didgeridoo,
    Bit,
    Banjo,
    Pling,
    Trumpet,
    TrumpetExposed,
    TrumpetOxidized,
    TrumpetWeathered,
    Zombie,
    Skeleton,
    Creeper,
    Dragon,
    WitherSkeleton,
    Piglin,
    CustomHead,
}

impl NoteInstrument {
    /// `getSerializedName()` — то, что лежит в отчёте и в свойстве блока.
    pub fn name(self) -> &'static str {
        match self {
            Self::Harp => "harp",
            Self::BaseDrum => "basedrum",
            Self::Snare => "snare",
            Self::Hat => "hat",
            Self::Bass => "bass",
            Self::Flute => "flute",
            Self::Bell => "bell",
            Self::Guitar => "guitar",
            Self::Chime => "chime",
            Self::Xylophone => "xylophone",
            Self::IronXylophone => "iron_xylophone",
            Self::CowBell => "cow_bell",
            Self::Didgeridoo => "didgeridoo",
            Self::Bit => "bit",
            Self::Banjo => "banjo",
            Self::Pling => "pling",
            Self::Trumpet => "trumpet",
            Self::TrumpetExposed => "trumpet_exposed",
            Self::TrumpetOxidized => "trumpet_oxidized",
            Self::TrumpetWeathered => "trumpet_weathered",
            Self::Zombie => "zombie",
            Self::Skeleton => "skeleton",
            Self::Creeper => "creeper",
            Self::Dragon => "dragon",
            Self::WitherSkeleton => "wither_skeleton",
            Self::Piglin => "piglin",
            Self::CustomHead => "custom_head",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.trim() {
            "harp" => Self::Harp,
            "basedrum" => Self::BaseDrum,
            "snare" => Self::Snare,
            "hat" => Self::Hat,
            "bass" => Self::Bass,
            "flute" => Self::Flute,
            "bell" => Self::Bell,
            "guitar" => Self::Guitar,
            "chime" => Self::Chime,
            "xylophone" => Self::Xylophone,
            "iron_xylophone" => Self::IronXylophone,
            "cow_bell" => Self::CowBell,
            "didgeridoo" => Self::Didgeridoo,
            "bit" => Self::Bit,
            "banjo" => Self::Banjo,
            "pling" => Self::Pling,
            "trumpet" => Self::Trumpet,
            "trumpet_exposed" => Self::TrumpetExposed,
            "trumpet_oxidized" => Self::TrumpetOxidized,
            "trumpet_weathered" => Self::TrumpetWeathered,
            "zombie" => Self::Zombie,
            "skeleton" => Self::Skeleton,
            "creeper" => Self::Creeper,
            "dragon" => Self::Dragon,
            "wither_skeleton" => Self::WitherSkeleton,
            "piglin" => Self::Piglin,
            "custom_head" => Self::CustomHead,
            _ => return None,
        })
    }

    /// `isTunable()`: `BASE_BLOCK` — звук зависит от `note`.
    pub fn tunable(self) -> bool {
        !matches!(
            self,
            Self::Zombie
                | Self::Skeleton
                | Self::Creeper
                | Self::Dragon
                | Self::WitherSkeleton
                | Self::Piglin
                | Self::CustomHead
        )
    }

    /// `worksAboveNoteBlock()`: блок над нотным блоком задаёт инструмент.
    pub fn works_above(self) -> bool {
        !self.tunable()
    }

    /// `hasCustomSound()`: у головы игрока звук берётся из её блок-сущности.
    pub fn custom_sound(self) -> bool {
        self == Self::CustomHead
    }

    /// `instrument.getSoundEvent()` — идентификатор звука.
    pub fn sound(self) -> &'static str {
        match self {
            Self::Harp => "minecraft:block.note_block.harp",
            Self::BaseDrum => "minecraft:block.note_block.basedrum",
            Self::Snare => "minecraft:block.note_block.snare",
            Self::Hat => "minecraft:block.note_block.hat",
            Self::Bass => "minecraft:block.note_block.bass",
            Self::Flute => "minecraft:block.note_block.flute",
            Self::Bell => "minecraft:block.note_block.bell",
            Self::Guitar => "minecraft:block.note_block.guitar",
            Self::Chime => "minecraft:block.note_block.chime",
            Self::Xylophone => "minecraft:block.note_block.xylophone",
            Self::IronXylophone => "minecraft:block.note_block.iron_xylophone",
            Self::CowBell => "minecraft:block.note_block.cow_bell",
            Self::Didgeridoo => "minecraft:block.note_block.didgeridoo",
            Self::Bit => "minecraft:block.note_block.bit",
            Self::Banjo => "minecraft:block.note_block.banjo",
            Self::Pling => "minecraft:block.note_block.pling",
            Self::Trumpet => "minecraft:block.note_block.trumpet",
            Self::TrumpetExposed => "minecraft:block.note_block.trumpet_exposed",
            Self::TrumpetOxidized => "minecraft:block.note_block.trumpet_oxidized",
            Self::TrumpetWeathered => "minecraft:block.note_block.trumpet_weathered",
            Self::Zombie => "minecraft:block.note_block.imitate.zombie",
            Self::Skeleton => "minecraft:block.note_block.imitate.skeleton",
            Self::Creeper => "minecraft:block.note_block.imitate.creeper",
            Self::Dragon => "minecraft:block.note_block.imitate.ender_dragon",
            Self::WitherSkeleton => "minecraft:block.note_block.imitate.wither_skeleton",
            Self::Piglin => "minecraft:block.note_block.imitate.piglin",
            Self::CustomHead => "minecraft:ui.button.click",
        }
    }
}

impl Instruments {
    /// Инструмент блока по имени; неизвестное — `harp`.
    pub fn of(&self, block: &str) -> NoteInstrument {
        self.kinds
            .get(block)
            .copied()
            .unwrap_or(NoteInstrument::Harp)
    }
}

/// Строки `reports/instruments.csv`: `имя блока,инструмент`.
///
/// Файла может не быть: кэш, собранный до появления выгрузки, остаётся
/// годным — тогда все блоки звучат как `harp`.
pub fn load_instruments(root: &Path) -> Result<Instruments, DataError> {
    let path = root.join("reports/instruments.csv");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Instruments::default()),
        Err(e) => return Err(DataError::Io(format!("read {}: {e}", path.display()))),
    };
    let mut out = Instruments::default();
    for (i, line) in text.lines().enumerate() {
        let Some((name, kind)) = line.split_once(',') else {
            return Err(DataError::Format {
                file: path.display().to_string(),
                msg: format!("line {}: {line:?}", i + 1),
            });
        };
        let kind = NoteInstrument::parse(kind).ok_or_else(|| DataError::Format {
            file: path.display().to_string(),
            msg: format!("line {}: неизвестный инструмент {kind:?}", i + 1),
        })?;
        out.kinds.insert(name.trim().to_owned(), kind);
    }
    Ok(out)
}

/// Песня проигрывателя (`JukeboxSong`) из `data/minecraft/jukebox_song`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JukeboxSong {
    /// Сетевой ID в реестре `jukebox_song`: данные события 1010.
    pub id: i32,
    /// `comparator_output`.
    pub comparator: i32,
    /// `lengthInTicks`: `ceil(length_in_seconds · 20)`.
    pub ticks: i64,
}

/// Пластинки: ID предмета → песня (`minecraft:jukebox_playable`).
///
/// Для песни `<имя>` смотрим компоненты предмета `music_disc_<имя>` и берём
/// его, только если `jukebox_playable` действительно указывает на эту песню:
/// так не нужно читать отчёты всех предметов на старте.
pub fn load_jukebox_songs(
    root: &Path,
    items: &HashMap<String, i32>,
    registries: &crate::registries::RegistryData,
) -> Result<HashMap<i32, JukeboxSong>, DataError> {
    let dir = root.join("data/minecraft/jukebox_song");
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(out);
    };
    for e in entries.flatten() {
        let path = e.path();
        let Some(name) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        let key = format!("minecraft:{name}");
        let Ok(id) = registries.network_id("jukebox_song", &key) else {
            continue;
        };
        let song = read_json(&path)?;
        let item = format!("minecraft:music_disc_{name}");
        let Some(&item_id) = items.get(&item) else {
            continue;
        };
        let report = root.join(format!(
            "reports/minecraft/components/item/music_disc_{name}.json"
        ));
        let playable = std::fs::read_to_string(&report)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|j| {
                j["components"]["minecraft:jukebox_playable"]
                    .as_str()
                    .map(str::to_owned)
            });
        if playable.as_deref() != Some(key.as_str()) {
            continue;
        }
        let seconds = song["length_in_seconds"].as_f64().unwrap_or(0.0) as f32;
        out.insert(
            item_id,
            JukeboxSong {
                id,
                comparator: song["comparator_output"].as_i64().unwrap_or(0) as i32,
                ticks: (seconds * 20.0).ceil() as i64,
            },
        );
    }
    Ok(out)
}

/// Тип сущности из `reports/entities.csv` (выгрузка `ChunkwakeEntities`).
#[derive(Clone, Debug, PartialEq)]
pub struct EntityTypeInfo {
    pub name: String,
    /// `EntityType.clientTrackingRange`, в чанках: слежение — ×16 блоков.
    pub tracking_range: i32,
    /// `EntityType.updateInterval`: тики между рассылками `ServerEntity`.
    pub update_interval: i32,
    pub width: f32,
    pub height: f32,
    /// `MobCategory.getName()`: `monster`, `creature`, `misc`…
    pub category: String,
    pub fire_immune: bool,
    /// `EntityDimensions.eyeHeight`.
    pub eye_height: f32,
    /// Базовые атрибуты (`DefaultAttributes`); `None` — тип не живой.
    pub attributes: Option<DefaultAttributes>,
}

/// Базовые значения атрибутов живого типа.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefaultAttributes {
    pub max_health: f64,
    pub movement_speed: f64,
    pub follow_range: f64,
    /// Есть не у всех: у животных атрибута `attack_damage` нет.
    pub attack_damage: Option<f64>,
    pub armor: f64,
    pub knockback_resistance: f64,
    pub step_height: f64,
    pub safe_fall_distance: f64,
}

/// Строки `имя;дальность;интервал;ширина;высота;категория;fireImmune;глаза;`
/// и восемь атрибутов (пустые у неживых): `max_health;movement_speed;`
/// `follow_range;attack_damage;armor;knockback_resistance;step_height;`
/// `safe_fall_distance`.
fn parse_entity_line(line: &str) -> Option<EntityTypeInfo> {
    let f: Vec<&str> = line.split(';').collect();
    if f.len() != 16 {
        return None;
    }
    let opt = |s: &str| -> Option<Option<f64>> {
        if s.is_empty() {
            Some(None)
        } else {
            s.parse().ok().map(Some)
        }
    };
    let a: Vec<Option<f64>> = f[8..].iter().map(|s| opt(s)).collect::<Option<_>>()?;
    let attributes = a[0].map(|max_health| DefaultAttributes {
        max_health,
        // Нет атрибута у типа (стойка для брони без `follow_range`) —
        // значение по умолчанию `Attributes`.
        movement_speed: a[1].unwrap_or(0.7),
        follow_range: a[2].unwrap_or(32.0),
        attack_damage: a[3],
        armor: a[4].unwrap_or(0.0),
        knockback_resistance: a[5].unwrap_or(0.0),
        step_height: a[6].unwrap_or(0.6),
        safe_fall_distance: a[7].unwrap_or(3.0),
    });
    Some(EntityTypeInfo {
        name: f[0].to_owned(),
        tracking_range: f[1].parse().ok()?,
        update_interval: f[2].parse().ok()?,
        width: f[3].parse().ok()?,
        height: f[4].parse().ok()?,
        category: f[5].to_owned(),
        fire_immune: f[6].parse().ok()?,
        eye_height: f[7].parse().ok()?,
        attributes,
    })
}

/// Типы сущностей в порядке реестра. Файла может не быть (кэш до выгрузки):
/// тогда список пуст и дальности берутся по умолчанию.
pub fn load_entity_types(root: &Path) -> Result<Vec<EntityTypeInfo>, DataError> {
    let path = root.join("reports/entities.csv");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(DataError::Io(format!("read {}: {e}", path.display()))),
    };
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            parse_entity_line(line).ok_or_else(|| DataError::Format {
                file: path.display().to_string(),
                msg: format!("line {}: {line:?}", i + 1),
            })
        })
        .collect()
}

#[cfg(test)]
mod entity_tests {
    use super::*;

    #[test]
    fn entity_line() {
        let z = parse_entity_line(
            "minecraft:zombie;8;3;0.6;1.95;monster;false;1.74;20.0;0.23000000417232513;35.0;3.0;2.0;0.0;0.6;3.0",
        )
        .unwrap();
        assert_eq!(z.name, "minecraft:zombie");
        assert_eq!((z.tracking_range, z.update_interval), (8, 3));
        assert_eq!((z.width, z.height), (0.6, 1.95));
        assert_eq!(z.category, "monster");
        assert!(!z.fire_immune);
        assert_eq!(z.eye_height, 1.74);
        let a = z.attributes.unwrap();
        assert_eq!((a.max_health, a.follow_range, a.armor), (20.0, 35.0, 2.0));
        // Живой тип без части атрибутов: значения `Attributes` по умолчанию.
        let stand = parse_entity_line(
            "minecraft:armor_stand;10;3;0.5;1.975;misc;false;1.7775;20.0;0.7;;;0.0;0.0;0.0;3.0",
        )
        .unwrap();
        assert_eq!(stand.attributes.unwrap().follow_range, 32.0);
        assert_eq!(a.attack_damage, Some(3.0));
        assert_eq!(a.movement_speed as f32, 0.23);
        // Корова: без `attack_damage`; предмет: не живой.
        let cow = parse_entity_line(
            "minecraft:cow;10;3;0.9;1.4;creature;false;1.3;10.0;0.2;16.0;;0.0;0.0;0.6;3.0",
        )
        .unwrap();
        assert_eq!(cow.attributes.unwrap().attack_damage, None);
        let item =
            parse_entity_line("minecraft:item;6;20;0.25;0.25;misc;false;0.2125;;;;;;;;").unwrap();
        assert!(item.attributes.is_none());
        assert!(parse_entity_line("minecraft:zombie;8;3").is_none());
        assert!(
            parse_entity_line("minecraft:zombie;8;3;0.6;1.95;monster;false;x;;;;;;;;").is_none()
        );
    }
}
