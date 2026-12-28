//! Достижения (`Advancement`): загрузка данных, прогресс, `update_advancements`
//! и триггеры (`villager_trade`, `fishing_rod_hooked`, `consume_item`).
//!
//! Определения читаются из `data/minecraft/advancement/**/*.json` при старте.
//! Прогресс хранится по игроку (advancement → критерий → время получения) и
//! пишется в `advancements/<uuid>.json`.

use super::*;
use std::path::Path;

/// `ItemPredicate` из предиката сущности: предметы и `components`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemPred {
    /// `items`: id или `#тег` (пусто - любой предмет).
    pub items: Vec<String>,
    /// `components.minecraft:damage` (точное значение; `None` - не проверять).
    pub damage: Option<i32>,
}

/// `BlockPredicate` в точке со смещением (`LocationCheck.offsetX/Y/Z`).
#[derive(Clone, Debug, PartialEq)]
pub enum BlockCheck {
    Block {
        offset: [i32; 3],
        blocks: Vec<String>,
        state: Vec<(String, Vec<String>)>,
        nbt: Option<Tag>,
    },
    AllOf(Vec<BlockCheck>),
    AnyOf(Vec<BlockCheck>),
}

/// `EntityPredicate` из JSON (`conditions.player`/`conditions.entity`).
#[derive(Clone, Debug)]
pub enum EntityPred {
    Inverted(Box<EntityPred>),
    AnyOf(Vec<EntityPred>),
    AllOf(Vec<EntityPred>),
    /// `entity_properties` с поддержанными полями.
    Properties {
        equipment: Vec<(String, ItemPred)>,
        entities: Vec<String>,
        baby: Option<bool>,
        /// `type_specific/player.looking_at`: предикат сущности, на которую
        /// смотрит игрок (`PlayerPredicate.lookingAt`).
        looking_at: Option<Box<EntityPred>>,
    },
}

#[derive(Clone, Debug)]
pub struct AdvancementCriterion {
    pub name: String,
    pub trigger: String,
    /// `conditions.item.items`: какие предметы закрывают критерий.
    pub items: Vec<String>,
    /// `conditions.items` из нескольких предикатов (`inventory_changed`): в
    /// инвентаре должны лежать все сразу — четыре части незеритовой брони.
    pub item_sets: Vec<Vec<String>>,
    /// `conditions.entity.predicate.minecraft:entity_type`.
    pub entities: Vec<String>,
    /// `conditions.recipes` (для `recipe_unlocked`).
    pub recipes: Vec<String>,
    /// `conditions.location.*.blocks` (для `placed_block`).
    pub blocks: Vec<String>,
    /// `location.block.state`: свойства блока (имя -> допустимые значения).
    pub block_state: Vec<(String, Vec<String>)>,
    /// `location.block.nbt` (`NbtPredicate`): частичное совпадение NBT
    /// блок-сущности в точке проверки.
    pub block_nbt: Option<Tag>,
    /// `conditions.location` (`item_used_on_block`/`placed_block`) —
    /// дерево блок-проверок со смещениями (`location_check.offsetX/Y/Z`).
    pub item_location: Option<BlockCheck>,
    /// `conditions.from`/`to` (для `changed_dimension`).
    pub from_dims: Vec<String>,
    pub to_dims: Vec<String>,
    /// `conditions.potion` (для `brewed_potion`).
    pub potions: Vec<String>,
    /// `conditions.distance` (для `used_ender_eye`, по квадрату расстояния).
    pub distance: Option<(f64, f64)>,
    /// `conditions.levels` (для `enchanted_item`).
    pub levels: Option<(i32, i32)>,
    /// `conditions.signal_strength` (для `target_hit`).
    pub signal_strength: Option<(i32, i32)>,
    /// `conditions.projectile.predicate.minecraft:distance.horizontal`.
    pub proj_distance: Option<(f64, f64)>,
    /// `conditions.damage.type.direct_entity.minecraft:entity_type`.
    pub direct_entities: Vec<String>,
    /// `conditions.damage.type.tags` с `expected: true`.
    pub damage_tags_req: Vec<String>,
    /// `conditions.damage.blocked`.
    pub blocked: Option<bool>,
    /// `conditions.victims[].predicate.minecraft:entity_type` (`channeled_lightning`).
    pub victims: Vec<String>,
    /// `conditions.distance.horizontal` (`nether_travel`).
    pub travel_distance: Option<(f64, f64)>,
    /// `conditions.child`/`parent`/`partner` (`bred_animals`).
    pub child_entities: Vec<String>,
    pub parent_entities: Vec<String>,
    pub partner_entities: Vec<String>,
    /// `conditions.ingredients` (`recipe_crafted`): список предикатов.
    pub ingredients: Vec<Vec<String>>,
    /// `conditions.player.predicate.minecraft:location.biomes` (`location`).
    pub biomes: Vec<String>,
    /// `conditions.player.predicate.minecraft:location.structures`.
    pub structures: Vec<String>,
    /// `conditions.player.predicate.minecraft:location.position`: ось и
    /// границы (включительно), например `x` -> `(1.0, 2.0)`.
    pub position: Vec<(String, (f64, f64))>,
    /// `...location.dimension` (`minecraft:overworld` и т.п.).
    pub dimension: Option<String>,
    /// `...location.smokey`: дым от зажжённого костра под точкой.
    pub smokey: Option<bool>,
    /// `...location.light.light`: границы яркости (`getMaxLocalRawBrightness`).
    pub light: Option<(i32, i32)>,
    /// `...location.block.blocks`.
    pub block: Option<Vec<String>>,
    /// `...location.block` содержит `state`/`nbt`.
    pub block_unsupported: bool,
    /// `...location.fluid.fluid`.
    pub fluid: Option<Vec<String>>,
    /// `...location.fluid` содержит что-то кроме `fluid`.
    pub fluid_unsupported: bool,
    /// `...location.can_see_sky`.
    pub can_see_sky: Option<bool>,
    /// `conditions.player.predicate.minecraft:stepping_on.block.blocks`.
    pub stepping_on: Vec<String>,
    /// `stepping_on` содержит неподдержанные части предиката.
    pub stepping_on_unsupported: bool,
    /// `conditions.player.predicate.minecraft:equipment`: слот и предметы.
    pub equipment: Vec<(String, Vec<String>)>,
    /// `equipment` содержит неподдержанные части (`count`, `components`, ...).
    pub equipment_unsupported: bool,
    /// Предикат `location` содержит то, что мы не умеем проверять
    /// (`position`, `light`, ...).
    pub unsupported_location: bool,
    /// `conditions.effects` (`effects_changed`): имя и требуемый уровень.
    pub effects_req: Vec<(String, Option<i32>)>,
    /// `conditions.source.predicate.minecraft:entity_type`.
    pub source_entities: Vec<String>,
    /// В `conditions.effects`/`source` есть то, что мы не умеем проверять.
    pub unsupported_effects: bool,
    /// `conditions.loot_tables` (`player_generates_container_loot`).
    pub loot_tables: Vec<String>,
    /// `conditions.entity.predicate.minecraft:flags.is_baby`.
    pub entity_baby: Option<bool>,
    /// `conditions.entity.predicate.minecraft:distance.horizontal`
    /// (`player_killed_entity`): расстояние жертвы до игрока.
    pub victim_distance: Option<(f64, f64)>,
    /// В предикате жертвы есть неподдержанные поля.
    pub victim_unsupported: bool,
    /// Жертва в зловещем знамени (`equipment.head` у `voluntary_exile`).
    pub victim_captain: bool,
    /// `conditions.killing_blow.tags` (id без `#`, только `expected: true`).
    pub killing_blow_tags: Vec<String>,
    /// `conditions.killing_blow` содержит неподдержанные поля.
    pub killing_blow_unsupported: bool,
    /// `conditions.location` (`item_used_on_block`) содержит неподдержанные
    /// поля `location_check`.
    pub item_location_unsupported: bool,
    /// `conditions.entity.predicate.minecraft:equipment` (экипировка цели).
    pub target_equipment: Vec<(String, ItemPred)>,
    /// В предикате цели есть неподдержанные поля (компоненты, nbt, ...).
    pub target_unsupported: bool,
    /// `conditions.victims` (`killed_by_arrow`): предикаты жертв.
    pub arrow_victims: Vec<EntityPred>,
    /// Предикаты жертв содержат неподдержанные поля.
    pub arrow_victims_unsupported: bool,
    /// `conditions.fired_from_weapon` (`killed_by_arrow`).
    pub fired_from_weapon: Option<ItemPred>,
    /// `conditions.unique_entity_types` (`killed_by_arrow`).
    pub unique_entity_types: Option<(i32, i32)>,
    /// `conditions.player` (`player_interacted_with_entity`).
    pub player_pred: Option<EntityPred>,
    /// `conditions.player` содержит неподдержанные узлы.
    pub player_pred_unsupported: bool,
}

#[derive(Clone, Debug)]
pub struct AdvancementDisplay {
    pub title: serde_json::Value,
    pub description: serde_json::Value,
    pub icon: String,
    /// `AdvancementType.id`: task=0, challenge=1, goal=2.
    pub frame: i32,
    pub background: Option<String>,
    pub show_toast: bool,
    pub announce: bool,
    pub hidden: bool,
}

/// `Advancement.decorateName`: название в скобках цвета рамки, а при наведении —
/// оно же и описание.
fn decorated_name(display: &AdvancementDisplay) -> serde_json::Value {
    let color = if display.frame == 1 {
        "dark_purple"
    } else {
        "green"
    };
    let component = |v: &serde_json::Value| match v {
        serde_json::Value::Object(_) => v.clone(),
        text => serde_json::json!({ "text": text }),
    };
    let mut title = component(&display.title);
    let mut tooltip = title.clone();
    if tooltip.get("color").is_none() {
        tooltip["color"] = color.into();
    }
    let mut lines = match tooltip["extra"].take() {
        serde_json::Value::Array(lines) => lines,
        _ => Vec::new(),
    };
    lines.extend(["\n".into(), display.description.clone()]);
    tooltip["extra"] = lines.into();
    title["hover_event"] = serde_json::json!({"action": "show_text", "value": tooltip});
    serde_json::json!({
        "translate": "chat.square_brackets",
        "with": [title],
        "color": color,
    })
}

#[derive(Clone, Debug)]
pub struct AdvancementDef {
    pub id: String,
    pub parent: Option<String>,
    pub display: Option<AdvancementDisplay>,
    pub requirements: Vec<Vec<String>>,
    pub criteria: Vec<AdvancementCriterion>,
    pub x: f32,
    pub y: f32,
}

fn short(id: &str) -> &str {
    id.trim_start_matches("minecraft:")
}

/// `NbtPredicate`: строка SNBT с компаундом; иначе `None` (неподдержано).
fn parse_nbt_predicate(v: &serde_json::Value) -> Option<Tag> {
    let tag = crate::play::commands::snbt::parse_value(v.as_str()?)?;
    matches!(tag, Tag::Compound(_)).then_some(tag)
}

/// `NbtUtils.compareNbt(expected, actual, true)`: компаунды сравниваются по
/// подмножеству, списки — по вхождению элементов, остальное — точно.
fn nbt_matches(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(a), Tag::Compound(b)) => {
            a.len() <= b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|bv| nbt_matches(v, bv)))
        }
        (Tag::List(a), Tag::List(b)) => {
            if a.is_empty() {
                return b.is_empty();
            }
            a.len() <= b.len() && a.iter().all(|v| b.iter().any(|bv| nbt_matches(v, bv)))
        }
        _ => expected == actual,
    }
}

/// То же для компаунда из команды.
pub(crate) fn compare_nbt(expected: &Compound, actual: &Tag) -> bool {
    let Tag::Compound(held) = actual else {
        return false;
    };
    expected.len() <= held.len()
        && expected
            .iter()
            .all(|(k, v)| held.get(k).is_some_and(|h| nbt_matches(v, h)))
}

/// `StatePropertiesPredicate`: свойство -> список значений. Числовые
/// диапазоны (`min`/`max`) не поддержаны (`None`).
fn parse_block_states(v: &serde_json::Value) -> Option<Vec<(String, Vec<String>)>> {
    let mut out = Vec::new();
    for (prop, want) in v.as_object()? {
        let values = match want {
            serde_json::Value::String(s) => vec![s.clone()],
            serde_json::Value::Array(a) => a
                .iter()
                .map(|x| x.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        if values.is_empty() {
            return None;
        }
        out.push((prop.clone(), values));
    }
    Some(out)
}

/// `ItemPredicate`: `items` (id/тег) и `components.minecraft:damage`.
/// Прочие поля и компоненты - неподдержаны (`None`).
fn parse_item_pred(v: &serde_json::Value) -> Option<ItemPred> {
    let items = v.get("items").map(string_or_list)?;
    if items.is_empty() {
        return None;
    }
    let mut damage = None;
    if let Some(map) = v.as_object() {
        for (key, value) in map {
            match key.as_str() {
                "items" => {}
                "components" => {
                    let comps = value.as_object()?;
                    for (name, comp) in comps {
                        if name == "minecraft:damage" {
                            damage = Some(comp.as_i64()? as i32);
                        } else {
                            return None;
                        }
                    }
                }
                _ => return None,
            }
        }
    }
    Some(ItemPred { items, damage })
}

/// Поля `EntityPredicate` (`entity_properties.predicate` и `looking_at`).
fn parse_property_map(
    map: &serde_json::Map<String, serde_json::Value>,
    ok: &mut bool,
) -> Option<EntityPred> {
    let mut equipment = Vec::new();
    let mut entities = Vec::new();
    let mut baby = None;
    let mut looking_at = None;
    for (key, value) in map {
        match key.as_str() {
            "minecraft:entity_type" => entities = string_or_list(value),
            "minecraft:flags" => {
                if let Some(flag) = value.get("is_baby") {
                    match flag.as_bool() {
                        Some(b) => baby = Some(b),
                        None => *ok = false,
                    }
                }
                if value
                    .as_object()
                    .is_some_and(|o| o.keys().any(|k| k != "is_baby"))
                {
                    *ok = false;
                }
            }
            "minecraft:equipment" => {
                let Some(slots) = value.as_object() else {
                    *ok = false;
                    continue;
                };
                for (slot, item) in slots {
                    match parse_item_pred(item) {
                        Some(pred) if equipment_slot(slot, 0).is_some() => {
                            equipment.push((slot.clone(), pred));
                        }
                        _ => *ok = false,
                    }
                }
            }
            "minecraft:type_specific/player" => {
                let Some(player) = value.as_object() else {
                    *ok = false;
                    continue;
                };
                for (name, look) in player {
                    if name != "looking_at" {
                        *ok = false;
                        continue;
                    }
                    let Some(look) = look.as_object() else {
                        *ok = false;
                        continue;
                    };
                    match parse_property_map(look, ok) {
                        Some(pred) => looking_at = Some(Box::new(pred)),
                        None => *ok = false,
                    }
                }
            }
            _ => *ok = false,
        }
    }
    Some(EntityPred::Properties {
        equipment,
        entities,
        baby,
        looking_at,
    })
}

/// Разбор `EntityPredicate` (`player`/`entity`): `inverted`, `any_of`,
/// `all_of` и `entity_properties` с `entity_type`/`flags.is_baby`/`equipment`.
/// Неподдержанные узлы помечают `ok = false`.
fn parse_entity_pred(v: &serde_json::Value, ok: &mut bool) -> Option<EntityPred> {
    let typ = v.get("type").and_then(|t| t.as_str())?;
    match typ {
        "minecraft:inverted" => {
            let term = parse_entity_pred(v.get("term")?, ok)?;
            Some(EntityPred::Inverted(Box::new(term)))
        }
        "minecraft:any_of" | "minecraft:all_of" => {
            let terms = v.get("terms")?.as_array()?;
            let mut list = Vec::with_capacity(terms.len());
            for term in terms {
                list.push(parse_entity_pred(term, ok)?);
            }
            Some(if typ == "minecraft:any_of" {
                EntityPred::AnyOf(list)
            } else {
                EntityPred::AllOf(list)
            })
        }
        "minecraft:entity_properties" => {
            if v.get("entity").and_then(|e| e.as_str()) != Some("this") {
                *ok = false;
            }
            let map = v.get("predicate")?.as_object()?;
            parse_property_map(map, ok)
        }
        _ => {
            *ok = false;
            None
        }
    }
}

#[own_unit]
impl AdvancementCriterion {
    /// `LocationPredicate.position` в точке игрока.
    fn position_ok(&self, pos: [f64; 3]) -> bool {
        self.position.iter().all(|(axis, (min, max))| {
            let v = match axis.as_str() {
                "x" => pos[0],
                "y" => pos[1],
                _ => pos[2],
            };
            v >= *min && v <= *max
        })
    }

    /// `LocationPredicate.dimension`.
    fn dimension_ok(&self, dim: &str) -> bool {
        self.dimension
            .as_ref()
            .is_none_or(|want| short(want) == short(dim))
    }
}

/// Пересечение AABB с положительным объёмом (`Shapes.joinIsNotEmpty`).
fn box_overlaps(a: [f64; 6], b: [f64; 6]) -> bool {
    a[0] < b[3] && a[3] > b[0] && a[1] < b[4] && a[4] > b[1] && a[2] < b[5] && a[5] > b[2]
}

/// Слот экипировки (`EquipmentSlot`) в `Inventory.slots`.
fn equipment_slot(slot: &str, selected: usize) -> Option<usize> {
    use crate::survival::{CHEST, FEET, HEAD, HOTBAR, LEGS, OFFHAND};
    match slot {
        "head" => Some(HEAD),
        "chest" => Some(CHEST),
        "legs" => Some(LEGS),
        "feet" => Some(FEET),
        "mainhand" => Some(HOTBAR + selected.min(8)),
        "offhand" => Some(OFFHAND),
        _ => None,
    }
}

fn json_string_list(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// Собрать `blocks` из дерева block predicate (`match_block`, `location_check`,
/// `all_of`/`any_of`).
fn collect_blocks(v: &serde_json::Value, out: &mut Vec<String>) {
    if let Some(b) = v.get("blocks") {
        out.extend(json_string_list(b));
    }
    if let Some(block) = v.get("predicate").and_then(|p| p.get("block")) {
        collect_blocks(block, out);
    }
    if let Some(terms) = v.get("terms").and_then(|t| t.as_array()) {
        for term in terms {
            collect_blocks(term, out);
        }
    }
}

/// `conditions.location` (`item_used_on_block`/`placed_block`): дерево
/// `LootItemCondition` над блоком. Поддержаны `location_check` (включая
/// `offsetX/Y/Z` и `smokey`), `match_block`, `all_of`/`any_of`; всё прочее —
/// `None` (неподдержано).
/// `match_tool` в списке loot-условий: к блоку не относится.
fn is_match_tool(v: &serde_json::Value) -> bool {
    v.get("type").and_then(|t| t.as_str()) == Some("minecraft:match_tool")
}

fn parse_block_conditions(v: &serde_json::Value, smokey: &mut Option<bool>) -> Option<BlockCheck> {
    if let Some(list) = v.as_array() {
        let mut terms = Vec::with_capacity(list.len());
        for term in list {
            // `match_tool` относится к предмету (`collect_location_items`),
            // а не к блоку.
            if is_match_tool(term) {
                continue;
            }
            terms.push(parse_block_conditions(term, smokey)?);
        }
        return Some(BlockCheck::AllOf(terms));
    }
    let typ = v.get("type")?.as_str()?;
    match typ {
        "minecraft:match_block" => {
            if v.as_object().is_some_and(|o| {
                o.keys()
                    .any(|k| !matches!(k.as_str(), "type" | "blocks" | "state" | "nbt"))
            }) {
                return None;
            }
            let blocks = v.get("blocks").map(string_or_list).unwrap_or_default();
            let state = match v.get("state") {
                Some(state) => parse_block_states(state)?,
                None => Vec::new(),
            };
            let nbt = match v.get("nbt") {
                Some(raw) => Some(parse_nbt_predicate(raw)?),
                None => None,
            };
            Some(BlockCheck::Block {
                offset: [0, 0, 0],
                blocks,
                state,
                nbt,
            })
        }
        "minecraft:location_check" => {
            if v.as_object().is_some_and(|o| {
                o.keys().any(|k| {
                    !matches!(
                        k.as_str(),
                        "type" | "predicate" | "offsetX" | "offsetY" | "offsetZ"
                    )
                })
            }) {
                return None;
            }
            let offset = ["offsetX", "offsetY", "offsetZ"].map(|key| match v.get(key) {
                Some(n) => n.as_i64().map(|n| n as i32),
                None => Some(0),
            });
            let offset = [offset[0]?, offset[1]?, offset[2]?];
            let pred = v.get("predicate")?.as_object()?;
            let mut blocks = Vec::new();
            let mut state = Vec::new();
            let mut nbt = None;
            for (key, value) in pred {
                match key.as_str() {
                    "smokey" => {
                        let flag = value.as_bool()?;
                        if smokey.is_some_and(|old| old != flag) {
                            return None;
                        }
                        *smokey = Some(flag);
                    }
                    "block" => {
                        if value.as_object().is_some_and(|o| {
                            o.keys()
                                .any(|k| !matches!(k.as_str(), "blocks" | "state" | "nbt"))
                        }) {
                            return None;
                        }
                        blocks = value.get("blocks").map(string_or_list).unwrap_or_default();
                        if let Some(state_v) = value.get("state") {
                            state = parse_block_states(state_v)?;
                        }
                        if let Some(raw) = value.get("nbt") {
                            nbt = Some(parse_nbt_predicate(raw)?);
                        }
                    }
                    _ => return None,
                }
            }
            Some(BlockCheck::Block {
                offset,
                blocks,
                state,
                nbt,
            })
        }
        "minecraft:all_of" | "minecraft:any_of" => {
            if v.as_object()
                .is_some_and(|o| o.keys().any(|k| k != "type" && k != "terms"))
            {
                return None;
            }
            let mut terms = Vec::new();
            for term in v.get("terms")?.as_array()? {
                if typ == "minecraft:all_of" && is_match_tool(term) {
                    continue;
                }
                terms.push(parse_block_conditions(term, smokey)?);
            }
            Some(if typ == "minecraft:all_of" {
                BlockCheck::AllOf(terms)
            } else {
                BlockCheck::AnyOf(terms)
            })
        }
        _ => None,
    }
}

fn collect_location_items(v: &serde_json::Value, out: &mut Vec<String>) {
    if let Some(items) = v.get("predicate").and_then(|p| p.get("items")) {
        out.extend(json_string_list(items));
    }
    if let Some(terms) = v.get("terms").and_then(|t| t.as_array()) {
        for term in terms {
            collect_location_items(term, out);
        }
    }
}

/// Строка или список строк в JSON.
fn string_or_list(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn bounds_f64(v: &serde_json::Value) -> Option<(f64, f64)> {
    match v {
        serde_json::Value::Number(n) => {
            let x = n.as_f64()?;
            Some((x, x))
        }
        serde_json::Value::Object(o) => Some((
            o.get("min")
                .and_then(|x| x.as_f64())
                .unwrap_or(f64::NEG_INFINITY),
            o.get("max")
                .and_then(|x| x.as_f64())
                .unwrap_or(f64::INFINITY),
        )),
        _ => None,
    }
}

fn bounds_i32(v: &serde_json::Value) -> Option<(i32, i32)> {
    match v {
        serde_json::Value::Number(n) => {
            let x = n.as_i64()? as i32;
            Some((x, x))
        }
        serde_json::Value::Object(o) => Some((
            o.get("min")
                .and_then(|x| x.as_i64())
                .map_or(i32::MIN, |x| x as i32),
            o.get("max")
                .and_then(|x| x.as_i64())
                .map_or(i32::MAX, |x| x as i32),
        )),
        _ => None,
    }
}

fn parse_display(v: &serde_json::Value) -> Option<AdvancementDisplay> {
    let d = v.get("display")?;
    let icon = d
        .get("icon")
        .and_then(|i| i.get("id").or_else(|| i.get("item")))
        .and_then(|i| i.as_str())?
        .to_owned();
    let frame = match d.get("frame").and_then(|f| f.as_str()) {
        Some("challenge") => 1,
        Some("goal") => 2,
        _ => 0,
    };
    Some(AdvancementDisplay {
        title: d
            .get("title")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({"text": ""})),
        description: d
            .get("description")
            .cloned()
            .unwrap_or(serde_json::Value::String(String::new())),
        icon,
        frame,
        background: d
            .get("background")
            .and_then(|b| b.as_str())
            .map(str::to_owned),
        show_toast: d
            .get("show_toast")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
        announce: d
            .get("announce_to_chat")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
        hidden: d.get("hidden").and_then(|b| b.as_bool()).unwrap_or(false),
    })
}

fn parse_advancement(id: &str, json: &serde_json::Value) -> Option<AdvancementDef> {
    let parent = json
        .get("parent")
        .and_then(|p| p.as_str())
        .map(short)
        .map(str::to_owned);
    let display = parse_display(json);
    let mut criteria = Vec::new();
    if let Some(map) = json.get("criteria").and_then(|c| c.as_object()) {
        for (name, c) in map {
            let trigger = c
                .get("trigger")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_owned();
            let mut items = c
                .get("conditions")
                .and_then(|c| c.get("item"))
                .and_then(|i| i.get("items"))
                .map(json_string_list)
                .unwrap_or_default();
            let mut item_sets: Vec<Vec<String>> = Vec::new();
            // `inventory_changed`: `conditions.items` — список предикатов.
            if let Some(list) = c
                .get("conditions")
                .and_then(|c| c.get("items"))
                .and_then(|i| i.as_array())
            {
                for pred in list {
                    let names = pred
                        .get("items")
                        .map(json_string_list)
                        .or_else(|| {
                            pred.get("tag")
                                .and_then(|t| t.as_str())
                                .map(|t| vec![format!("#{t}")])
                        })
                        .unwrap_or_default();
                    item_sets.push(names.clone());
                    items.extend(names);
                }
            }
            if item_sets.len() < 2 {
                item_sets.clear();
            }
            let entities = c
                .get("conditions")
                .and_then(|c| c.get("entity"))
                .and_then(|e| e.get("predicate"))
                .and_then(|p| p.get("minecraft:entity_type"))
                .map(json_string_list)
                .unwrap_or_default();
            let entity_baby = c
                .get("conditions")
                .and_then(|c| c.get("entity"))
                .and_then(|e| e.get("predicate"))
                .and_then(|p| p.get("minecraft:flags"))
                .and_then(|f| f.get("is_baby"))
                .and_then(|b| b.as_bool());
            let recipes = c
                .get("conditions")
                .and_then(|c| c.get("recipes"))
                .map(json_string_list)
                .unwrap_or_default();
            // `player_killed_entity`: предикат жертвы и `killing_blow`.
            let mut victim_distance = None;
            let mut victim_unsupported = false;
            let mut victim_captain = false;
            let mut killing_blow_tags = Vec::new();
            let mut killing_blow_unsupported = false;
            if let Some(pred) = c
                .get("conditions")
                .and_then(|c| c.get("entity"))
                .and_then(|e| e.get("predicate"))
            {
                if let Some(dist) = pred.get("minecraft:distance") {
                    match dist.get("horizontal").map(bounds_f64) {
                        Some(Some(range)) => victim_distance = Some(range),
                        Some(None) => victim_unsupported = true,
                        None => {}
                    }
                    if dist
                        .as_object()
                        .is_some_and(|o| o.keys().any(|k| k != "horizontal"))
                    {
                        victim_unsupported = true;
                    }
                }
                victim_captain = pred
                    .pointer("/minecraft:equipment/head/components/minecraft:item_name/translate")
                    .is_some_and(|name| name == "block.minecraft.ominous_banner");
                if pred.as_object().is_some_and(|o| {
                    o.keys().any(|k| {
                        !(victim_captain && k == "minecraft:equipment")
                            && !matches!(
                                k.as_str(),
                                "minecraft:entity_type" | "minecraft:flags" | "minecraft:distance"
                            )
                    })
                }) {
                    victim_unsupported = true;
                }
            }
            if let Some(kb) = c.get("conditions").and_then(|c| c.get("killing_blow")) {
                let mut ok = kb.is_object();
                if let Some(map) = kb.as_object() {
                    for (key, value) in map {
                        if key != "tags" {
                            ok = false;
                            continue;
                        }
                        for tag in value.as_array().into_iter().flatten() {
                            let expected = tag
                                .get("expected")
                                .and_then(|b| b.as_bool())
                                .unwrap_or(true);
                            match tag.get("id").and_then(|s| s.as_str()) {
                                Some(id) if expected => {
                                    killing_blow_tags.push(id.trim_start_matches('#').to_owned());
                                }
                                Some(_) => ok = false,
                                None => ok = false,
                            }
                        }
                    }
                }
                if !ok {
                    killing_blow_unsupported = true;
                }
            }
            // `killed_by_arrow`: жертвы, оружие и число уникальных типов.
            let mut arrow_victims = Vec::new();
            let mut arrow_victims_unsupported = false;
            if let Some(list) = c
                .get("conditions")
                .and_then(|c| c.get("victims"))
                .and_then(|v| v.as_array())
            {
                let mut ok = true;
                for item in list {
                    match parse_entity_pred(item, &mut ok) {
                        Some(pred) => arrow_victims.push(pred),
                        None => ok = false,
                    }
                }
                arrow_victims_unsupported = !ok;
            }
            let fired_from_weapon = c
                .get("conditions")
                .and_then(|c| c.get("fired_from_weapon"))
                .and_then(parse_item_pred);
            let unique_entity_types = c
                .get("conditions")
                .and_then(|c| c.get("unique_entity_types"))
                .and_then(bounds_i32);
            // `conditions.entity.predicate.minecraft:equipment` (цель).
            let mut target_equipment = Vec::new();
            let mut target_unsupported = false;
            if let Some(pred) = c
                .get("conditions")
                .and_then(|c| c.get("entity"))
                .and_then(|e| e.get("predicate"))
                .and_then(|p| p.as_object())
            {
                for (key, value) in pred {
                    match key.as_str() {
                        // Уже разобраны выше либо поддержаны триггером.
                        "minecraft:entity_type" | "minecraft:flags" | "minecraft:distance" => {}
                        "minecraft:equipment" => {
                            let Some(slots) = value.as_object() else {
                                target_unsupported = true;
                                continue;
                            };
                            for (slot, item) in slots {
                                match parse_item_pred(item) {
                                    Some(pred) => target_equipment.push((slot.clone(), pred)),
                                    None => target_unsupported = true,
                                }
                            }
                        }
                        _ => target_unsupported = true,
                    }
                }
            }
            let mut blocks = Vec::new();
            let mut block_state: Vec<(String, Vec<String>)> = Vec::new();
            let mut item_location: Option<BlockCheck> = None;
            let mut block_nbt: Option<Tag> = None;
            // `item_used_on_block`: `smokey` из `location_check`.
            let mut smokey = None;
            let mut item_location_supported = true;
            // `enter_block`: `conditions.blocks` — блок или список блоков.
            if let Some(blocks_v) = c.get("conditions").and_then(|c| c.get("blocks")) {
                blocks.extend(string_or_list(blocks_v));
            }
            if let Some(location) = c.get("conditions").and_then(|c| c.get("location")) {
                collect_blocks(location, &mut blocks);
                // `match_tool.predicate.items` внутри location.
                collect_location_items(location, &mut items);
                match parse_block_conditions(location, &mut smokey) {
                    Some(check) => item_location = Some(check),
                    None => item_location_supported = false,
                }
            }
            let item_location_unsupported = !item_location_supported;
            let cond = c.get("conditions");
            let dim = |key: &str| {
                cond.and_then(|c| c.get(key))
                    .map(string_or_list)
                    .unwrap_or_default()
            };
            let potions = cond
                .and_then(|c| c.get("potion"))
                .map(|v| match v {
                    serde_json::Value::Object(o) => {
                        o.get("potions").map(string_or_list).unwrap_or_default()
                    }
                    other => string_or_list(other),
                })
                .unwrap_or_default();
            let distance = cond.and_then(|c| c.get("distance")).and_then(bounds_f64);
            let levels = cond.and_then(|c| c.get("levels")).and_then(bounds_i32);
            let signal_strength = cond
                .and_then(|c| c.get("signal_strength"))
                .and_then(bounds_i32);
            let proj_distance = cond
                .and_then(|c| c.get("projectile"))
                .and_then(|p| p.get("predicate"))
                .and_then(|p| p.get("minecraft:distance"))
                .and_then(|d| d.get("horizontal"))
                .and_then(bounds_f64);
            let damage = cond.and_then(|c| c.get("damage"));
            let direct_entities = damage
                .and_then(|d| d.get("type"))
                .and_then(|t| t.get("direct_entity"))
                .and_then(|e| e.get("minecraft:entity_type"))
                .map(string_or_list)
                .unwrap_or_default();
            let mut damage_tags_req = Vec::new();
            if let Some(tags) = damage
                .and_then(|d| d.get("type"))
                .and_then(|t| t.get("tags"))
                .and_then(|t| t.as_array())
            {
                for tag in tags {
                    let expected = tag
                        .get("expected")
                        .and_then(|b| b.as_bool())
                        .unwrap_or(true);
                    if expected && let Some(id) = tag.get("id").and_then(|s| s.as_str()) {
                        damage_tags_req.push(id.trim_start_matches('#').to_owned());
                    }
                }
            }
            let blocked = damage
                .and_then(|d| d.get("blocked"))
                .and_then(|b| b.as_bool());
            let mut victims = Vec::new();
            if let Some(list) = cond
                .and_then(|c| c.get("victims"))
                .and_then(|v| v.as_array())
            {
                for victim in list {
                    let names = victim
                        .get("predicate")
                        .and_then(|p| p.get("minecraft:entity_type"))
                        .map(string_or_list)
                        .unwrap_or_default();
                    victims.extend(names);
                }
            }
            let travel_distance = cond
                .and_then(|c| c.get("distance"))
                .and_then(|d| d.get("horizontal"))
                .and_then(bounds_f64);
            let entity_type = |key: &str| {
                cond.and_then(|c| c.get(key))
                    .and_then(|e| e.get("predicate"))
                    .and_then(|p| p.get("minecraft:entity_type"))
                    .map(string_or_list)
                    .unwrap_or_default()
            };
            let (child_entities, parent_entities, partner_entities) = (
                entity_type("child"),
                entity_type("parent"),
                entity_type("partner"),
            );
            let player_pred = cond
                .and_then(|c| c.get("player"))
                .and_then(|p| p.get("predicate"));
            let mut biomes = Vec::new();
            let mut structures = Vec::new();
            let mut position = Vec::new();
            let mut dimension = None;
            let mut light = None;
            let mut block = None;
            let mut block_unsupported = false;
            let mut fluid = None;
            let mut fluid_unsupported = false;
            let mut can_see_sky = None;
            let mut stepping_on = Vec::new();
            let mut stepping_on_unsupported = false;
            let mut equipment = Vec::new();
            let mut equipment_unsupported = false;
            let mut unsupported_location = false;
            if let Some(pred) = player_pred {
                if let Some(loc) = pred.get("minecraft:location") {
                    biomes = loc.get("biomes").map(string_or_list).unwrap_or_default();
                    structures = loc
                        .get("structures")
                        .map(string_or_list)
                        .unwrap_or_default();
                    if let Some(bounds) = loc.get("position") {
                        let mut ok = bounds.is_object();
                        if let Some(map) = bounds.as_object() {
                            for (axis, bound) in map {
                                if !matches!(axis.as_str(), "x" | "y" | "z") {
                                    ok = false;
                                    continue;
                                }
                                // `min_exclusive`/`max_exclusive` пока не
                                // поддержаны: такой предикат не проверяем.
                                let simple = match bound {
                                    serde_json::Value::Object(o) => {
                                        o.keys().all(|k| k == "min" || k == "max")
                                    }
                                    _ => true,
                                };
                                match bounds_f64(bound).filter(|_| simple) {
                                    Some(range) => position.push((axis.clone(), range)),
                                    None => ok = false,
                                }
                            }
                        }
                        if !ok {
                            unsupported_location = true;
                        }
                    }
                    if let Some(v) = loc.get("dimension") {
                        match v.as_str() {
                            Some(name) => dimension = Some(short(name).to_owned()),
                            None => unsupported_location = true,
                        }
                    }
                    if let Some(v) = loc.get("smokey") {
                        match v.as_bool() {
                            Some(flag) => smokey = Some(flag),
                            None => unsupported_location = true,
                        }
                    }
                    if let Some(v) = loc.get("can_see_sky") {
                        match v.as_bool() {
                            Some(flag) => can_see_sky = Some(flag),
                            None => unsupported_location = true,
                        }
                    }
                    if let Some(v) = loc.get("light") {
                        let inner = v.get("light");
                        let simple = v
                            .as_object()
                            .is_some_and(|o| o.keys().all(|k| k == "light"));
                        // `min_exclusive`/`max_exclusive` не поддержаны.
                        let inner_simple = inner.is_none_or(|b| match b {
                            serde_json::Value::Object(o) => {
                                o.keys().all(|k| k == "min" || k == "max")
                            }
                            _ => true,
                        });
                        match inner.map(bounds_i32) {
                            Some(Some(range)) if simple && inner_simple => light = Some(range),
                            Some(None) => unsupported_location = true,
                            _ => {}
                        }
                        if !simple || !inner_simple {
                            unsupported_location = true;
                        }
                    }
                    if let Some(v) = loc.get("block") {
                        let blocks = v.get("blocks").map(string_or_list).unwrap_or_default();
                        let valid = v.as_object().is_some_and(|o| {
                            o.keys()
                                .all(|k| matches!(k.as_str(), "blocks" | "state" | "nbt"))
                        });
                        let mut states = Vec::new();
                        if valid && let Some(state) = v.get("state") {
                            match parse_block_states(state) {
                                Some(list) => states = list,
                                None => block_unsupported = true,
                            }
                        }
                        let mut nbt = None;
                        if valid && let Some(raw) = v.get("nbt") {
                            match parse_nbt_predicate(raw) {
                                Some(tag) => nbt = Some(tag),
                                None => block_unsupported = true,
                            }
                        }
                        if !valid
                            || (blocks.is_empty()
                                && states.is_empty()
                                && nbt.is_none()
                                && v.as_object().is_some_and(|o| !o.is_empty()))
                        {
                            block_unsupported = true;
                        } else if !blocks.is_empty() || !states.is_empty() || nbt.is_some() {
                            block = Some(blocks);
                            block_state = states;
                            block_nbt = nbt;
                        }
                    }
                    if let Some(v) = loc.get("fluid") {
                        let fluids = v.get("fluid").map(string_or_list).unwrap_or_default();
                        let extra = v.as_object().is_none_or(|o| o.keys().any(|k| k != "fluid"));
                        if fluids.is_empty() && !extra {
                            // `{}` - любая жидкость.
                        } else if fluids.is_empty() || extra {
                            fluid_unsupported = true;
                        } else {
                            fluid = Some(fluids);
                        }
                    }
                    if loc.as_object().is_some_and(|o| {
                        o.keys().any(|k| {
                            !matches!(
                                k.as_str(),
                                "biomes"
                                    | "structures"
                                    | "position"
                                    | "dimension"
                                    | "smokey"
                                    | "light"
                                    | "block"
                                    | "fluid"
                                    | "can_see_sky"
                            )
                        })
                    }) {
                        unsupported_location = true;
                    }
                }
                if let Some(step) = pred.get("minecraft:stepping_on") {
                    let block = step.get("block");
                    stepping_on = block
                        .and_then(|b| b.get("blocks"))
                        .map(string_or_list)
                        .unwrap_or_default();
                    let extra = step
                        .as_object()
                        .is_some_and(|o| o.keys().any(|k| k != "block"));
                    let block_extra = block
                        .and_then(|b| b.as_object())
                        .is_some_and(|o| o.keys().any(|k| k != "blocks"));
                    if stepping_on.is_empty() || extra || block_extra {
                        stepping_on_unsupported = true;
                    }
                }
                if let Some(map) = pred.get("minecraft:equipment").and_then(|e| e.as_object()) {
                    for (slot, want) in map {
                        let items = want.get("items").map(string_or_list).unwrap_or_default();
                        let extra = want
                            .as_object()
                            .is_some_and(|o| o.keys().any(|k| k != "items"));
                        if items.is_empty() || extra || equipment_slot(slot, 0).is_none() {
                            equipment_unsupported = true;
                        } else {
                            equipment.push((slot.clone(), items));
                        }
                    }
                }
                if pred.as_object().is_some_and(|o| {
                    o.keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "minecraft:location" | "minecraft:equipment" | "minecraft:stepping_on"
                        )
                    })
                }) {
                    unsupported_location = true;
                }
            }
            let (entity_pred, entity_pred_bad) = match cond.and_then(|c| c.get("player")) {
                Some(v) => {
                    let mut ok = true;
                    let tree = parse_entity_pred(v, &mut ok);
                    if tree.is_none() {
                        ok = false;
                    }
                    (tree, !ok)
                }
                None => (None, false),
            };
            let mut effects_req = Vec::new();
            let mut unsupported_effects = false;
            if let Some(map) = cond
                .and_then(|c| c.get("effects"))
                .and_then(|e| e.as_object())
            {
                for (name, pred) in map {
                    if pred.as_object().is_some_and(|o| {
                        o.keys().any(|k| {
                            !matches!(k.as_str(), "amplifier" | "duration" | "ambient" | "visible")
                        })
                    }) {
                        unsupported_effects = true;
                    }
                    let amp = pred
                        .get("amplifier")
                        .and_then(|a| a.as_i64())
                        .map(|v| v as i32);
                    effects_req.push((name.clone(), amp));
                }
            }
            let source = cond.and_then(|c| c.get("source"));
            let source_entities = source
                .and_then(|s| s.get("predicate"))
                .and_then(|p| p.get("minecraft:entity_type"))
                .map(string_or_list)
                .unwrap_or_default();
            if source.is_some() && source_entities.is_empty() {
                unsupported_effects = true;
            }
            let loot_tables = cond
                .and_then(|c| c.get("loot_tables"))
                .map(string_or_list)
                .unwrap_or_default();
            let ingredients = cond
                .and_then(|c| c.get("ingredients"))
                .and_then(|i| i.as_array())
                .map(|list| {
                    list.iter()
                        .map(|pred| {
                            pred.get("items")
                                .map(string_or_list)
                                .or_else(|| {
                                    pred.get("tag")
                                        .and_then(|t| t.as_str())
                                        .map(|t| vec![format!("#{t}")])
                                })
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            criteria.push(AdvancementCriterion {
                name: name.clone(),
                trigger,
                items,
                item_sets,
                entities,
                recipes,
                blocks,
                from_dims: dim("from"),
                to_dims: dim("to"),
                potions,
                distance,
                levels,
                signal_strength,
                proj_distance,
                direct_entities,
                damage_tags_req,
                blocked,
                victims,
                travel_distance,
                child_entities,
                parent_entities,
                partner_entities,
                ingredients,
                biomes,
                structures,
                position,
                dimension,
                smokey,
                light,
                block,
                block_state,
                block_nbt,
                item_location,
                block_unsupported,
                fluid,
                fluid_unsupported,
                can_see_sky,
                stepping_on,
                stepping_on_unsupported,
                equipment,
                equipment_unsupported,
                unsupported_location,
                effects_req,
                source_entities,
                unsupported_effects,
                loot_tables,
                entity_baby,
                victim_distance,
                victim_unsupported,
                victim_captain,
                killing_blow_tags,
                killing_blow_unsupported,
                item_location_unsupported,
                target_equipment,
                target_unsupported,
                arrow_victims,
                arrow_victims_unsupported,
                fired_from_weapon,
                unique_entity_types,
                player_pred: entity_pred,
                player_pred_unsupported: entity_pred_bad,
            });
        }
    }
    let requirements = json
        .get("requirements")
        .and_then(|r| r.as_array())
        .map(|groups| groups.iter().map(json_string_list).collect::<Vec<_>>())
        .filter(|g| !g.is_empty())
        .unwrap_or_else(|| vec![criteria.iter().map(|c| c.name.clone()).collect()]);
    Some(AdvancementDef {
        id: id.to_owned(),
        parent,
        display,
        requirements,
        criteria,
        x: 0.0,
        y: 0.0,
    })
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, serde_json::Value)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = std::fs::read(&path)
            && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, json));
        }
    }
}

/// Прочитать все достижения из `data/minecraft/advancement`.
/// Достижения из data-пака, загружаемые при первом обращении.
///
/// Разбор почти двух тысяч файлов занимает больше десяти мегабайт, а до
/// первого игрока и команды `/advancement` они серверу не нужны.
pub struct Advancements {
    data_dir: std::path::PathBuf,
    defs: std::sync::OnceLock<Vec<AdvancementDef>>,
    ids: std::sync::OnceLock<FastMap<String, usize>>,
}

#[chunkwake_units::own_unit]
impl Advancements {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            defs: std::sync::OnceLock::new(),
            ids: std::sync::OnceLock::new(),
        }
    }

    /// Прогреть таблицу на старте сервера: первый вход игрока не должен
    /// разбирать две тысячи JSON-файлов посреди тика.
    pub fn warm(&self) {
        let _ = self.index("");
    }

    /// Индекс определения по id (с префиксом или без).
    pub fn index(&self, id: &str) -> Option<usize> {
        self.ids
            .get_or_init(|| {
                self.defs()
                    .iter()
                    .enumerate()
                    .map(|(i, a)| (a.id.clone(), i))
                    .collect()
            })
            .get(id)
            .copied()
    }

    fn defs(&self) -> &Vec<AdvancementDef> {
        self.defs.get_or_init(|| load_advancements(&self.data_dir))
    }
}

impl std::ops::Deref for Advancements {
    type Target = Vec<AdvancementDef>;

    fn deref(&self) -> &Self::Target {
        self.defs()
    }
}

pub fn load_advancements(data_dir: &Path) -> Vec<AdvancementDef> {
    let mut raw = Vec::new();
    let root = data_dir.join("data/minecraft/advancement");
    walk(&root, &root, &mut raw);
    raw.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<AdvancementDef> = raw
        .iter()
        .filter_map(|(id, json)| parse_advancement(id, json))
        .collect();
    // Критерий — сотни байт, а `Vec` растёт сразу на четыре: на полутора
    // тысячах достижений рецептов запас занимал бы мегабайты.
    for def in &mut out {
        def.criteria.shrink_to_fit();
        def.requirements.shrink_to_fit();
    }
    // Раскладка дерева: корни в (0,0), дети справа со сдвигом по вертикали.
    let children: FastMap<String, Vec<String>> = {
        let mut map: FastMap<String, Vec<String>> = FastMap::default();
        for a in &out {
            if let Some(p) = &a.parent {
                map.entry(p.clone()).or_default().push(a.id.clone());
            }
        }
        map
    };
    let mut pos: FastMap<String, (f32, f32)> = FastMap::default();
    let roots: Vec<String> = out
        .iter()
        .filter(|a| a.parent.is_none())
        .map(|a| a.id.clone())
        .collect();
    let mut stack: Vec<(String, f32, f32, f32)> = roots
        .iter()
        .enumerate()
        .map(|(i, id)| (id.clone(), 0.0, i as f32 * 2.0, 1.0))
        .collect();
    while let Some((id, x, y, _)) = stack.pop() {
        pos.insert(id.clone(), (x, y));
        if let Some(kids) = children.get(&id) {
            let n = kids.len() as f32;
            for (i, kid) in kids.iter().enumerate() {
                stack.push((
                    kid.clone(),
                    x + 1.5,
                    y + (i as f32 - (n - 1.0) / 2.0) * 1.5,
                    0.0,
                ));
            }
        }
    }
    for a in &mut out {
        if let Some(&(x, y)) = pos.get(&a.id) {
            a.x = x;
            a.y = y;
        }
    }
    out
}

#[own_unit]
impl PlayPlan {
    fn adv(&self, id: &str) -> Option<&AdvancementDef> {
        let i = self.survival.advancements.index(id)?;
        self.survival.advancements.get(i)
    }

    /// `Advancement.name`: название в скобках цветом рамки, без показа — id.
    pub(crate) fn advancement_name(&self, id: &str) -> serde_json::Value {
        match self.adv(id).and_then(|def| def.display.as_ref()) {
            Some(display) => {
                // `Advancement.decorateName`: подсказка — название цветом
                // рамки и описание с новой строки.
                let color = if display.frame == 1 {
                    "dark_purple"
                } else {
                    "green"
                };
                let object = |v: &serde_json::Value| match v {
                    serde_json::Value::String(text) => serde_json::json!({ "text": text }),
                    other => other.clone(),
                };
                let mut title = object(&display.title);
                let mut tip = title.clone();
                if tip.get("color").is_none() {
                    tip["color"] = color.into();
                }
                let mut extra = tip["extra"].as_array().cloned().unwrap_or_default();
                extra.extend(["\n".into(), display.description.clone()]);
                tip["extra"] = extra.into();
                title["hover_event"] = serde_json::json!({"action": "show_text", "value": tip});
                serde_json::json!({
                    "translate": "chat.square_brackets",
                    "with": [title],
                    "color": color,
                })
            }
            None => serde_json::json!({"text": format!("minecraft:{id}")}),
        }
    }

    pub(crate) fn advancement_has_criterion(&self, id: &str, name: &str) -> bool {
        self.adv(id)
            .is_some_and(|def| def.criteria.iter().any(|c| c.name == name))
    }

    pub(crate) fn advancement_index(&self, id: &str) -> Option<usize> {
        self.survival.advancements.index(id)
    }

    /// Получено ли достижение или его критерий; `None` — такого нет.
    pub(crate) fn advancement_state(
        &self,
        uuid: Uuid,
        id: &str,
        criterion: Option<&str>,
    ) -> Option<bool> {
        let id = short(id);
        let def = self.adv(id)?;
        let all = self.advancement_progress.lock().unwrap();
        let held = all.get(&uuid).and_then(|p| p.get(id));
        Some(match criterion {
            Some(name) => {
                def.criteria.iter().find(|c| c.name == name)?;
                held.and_then(|p| p.get(name)).is_some_and(|&at| at > 0)
            }
            None => held.is_some_and(|p| Self::adv_done(p, def)),
        })
    }

    fn adv_done(progress: &FastMap<String, i64>, def: &AdvancementDef) -> bool {
        !def.requirements.is_empty()
            && def.requirements.iter().all(|group| {
                group
                    .iter()
                    .any(|name| progress.get(name).is_some_and(|&at| at > 0))
            })
    }

    fn adv_parent_done(&self, progress: &AdvProgress, parent: Option<&str>) -> bool {
        let Some(parent) = parent else {
            return true;
        };
        self.adv(parent).is_some_and(|def| {
            progress.get(parent).is_some_and(|p| Self::adv_done(p, def)) || def.criteria.is_empty()
        })
    }

    /// Добавить критерии по триггеру и отправить прогресс.
    pub(crate) fn advancement_trigger(&self, uuid: Uuid, trigger: &str, item: Option<&str>) {
        let at = self.player_at(uuid).map(|p| p.0);
        let dim = self.active_dim();
        self.advancement_run(uuid, trigger, |c| {
            // `player` с местом: «Звёздный торговец» — сделка на высоте 319.
            if !at.is_some_and(|at| c.position_ok(at)) || !c.dimension_ok(dim.key()) {
                return false;
            }
            // Набор предметов проверяет `inventory_triggers`: здесь известен
            // только один.
            if !c.item_sets.is_empty() {
                return false;
            }
            // Без позиции свойства блока проверить нельзя (нужен
            // `advancement_placed_block`).
            if !c.block_state.is_empty() || c.block_nbt.is_some() {
                return false;
            }
            if !c.items.is_empty()
                && !item
                    .is_some_and(|name| c.items.iter().any(|want| self.item_matches(want, name)))
            {
                return false;
            }
            if !c.blocks.is_empty()
                && !item
                    .is_some_and(|name| c.blocks.iter().any(|want| self.block_matches(want, name)))
            {
                return false;
            }
            if !c.entities.is_empty()
                && !item.is_some_and(|name| c.entities.iter().any(|n| short(n) == short(name)))
            {
                return false;
            }
            if !c.recipes.is_empty()
                && !item.is_some_and(|name| c.recipes.iter().any(|n| short(n) == short(name)))
            {
                return false;
            }
            true
        });
    }

    /// `InventoryChangeTrigger` по содержимому инвентаря: предмет мог прийти
    /// из сундука, со стола или от плагина, а не только с земли. `known` —
    /// чем игрок владел при прошлой проверке.
    pub(super) fn inventory_triggers(&self, uuid: Uuid, slots: &[Option<Stack>]) {
        let mut held: Vec<i32> = slots.iter().flatten().map(|s| s.item).collect();
        held.sort_unstable();
        held.dedup();
        {
            let mut seen = self.inventory_seen.lock().unwrap();
            let known = seen.entry(uuid).or_default();
            let fresh = held.iter().any(|item| known.binary_search(item).is_err());
            known.clone_from(&held);
            if !fresh {
                return;
            }
        }
        let names: Vec<&str> = held.iter().map(|&item| self.item_name(item)).collect();
        let has = |wants: &[String]| {
            wants
                .iter()
                .any(|want| names.iter().any(|name| self.item_matches(want, name)))
        };
        self.advancement_run(uuid, "minecraft:inventory_changed", |c| {
            if c.item_sets.is_empty() {
                c.items.is_empty() || has(&c.items)
            } else {
                c.item_sets.iter().all(|wants| has(wants))
            }
        });
    }

    /// `RecipeUnlockedTrigger` для набора рецептов: один проход вместо
    /// вызова `advancement_trigger` на каждый рецепт (`/recipe give *`).
    pub(crate) fn advancement_recipes_unlocked(&self, uuid: Uuid, ids: &[String]) {
        self.advancement_run(uuid, "minecraft:recipe_unlocked", |c| {
            c.recipes.is_empty()
                || c.recipes
                    .iter()
                    .any(|want| ids.iter().any(|id| short(want) == short(id)))
        });
    }

    /// `item_used_on_block`: предмет в руке и блок под прицелом.
    /// `FilledBucketTrigger`: игрок получил ведро с существом.
    /// `UsingItemTrigger`: предмет используется (`ServerPlayer.updateUsingItem`).
    pub(crate) fn advancement_using_item(
        &self,
        uuid: Uuid,
        item: &str,
        look: Option<&str>,
        slots: &[Option<Stack>],
        selected: usize,
    ) {
        self.advancement_run(uuid, "minecraft:using_item", |c| {
            (c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item)))
                && self.player_pred_ok(c, slots, selected, look)
        });
    }

    /// `KilledByArrowTrigger`: жертвы, убитые одной стрелой.
    pub(crate) fn advancement_killed_by_arrow(
        &self,
        uuid: Uuid,
        victims: &[&'static str],
        weapon: Option<&str>,
        slots: &[Option<Stack>],
        selected: usize,
    ) {
        self.advancement_run(uuid, "minecraft:killed_by_arrow", |c| {
            if c.arrow_victims_unsupported {
                return false;
            }
            if let Some(pred) = &c.fired_from_weapon {
                let Some(weapon) = weapon else {
                    return false;
                };
                if !self.item_pred_matches(pred, weapon, 0) {
                    return false;
                }
            }
            // Каждый предикат жертвы должен совпасть с отдельной жертвой.
            let mut pool: Vec<usize> = (0..victims.len()).collect();
            for pred in &c.arrow_victims {
                let mut found = None;
                for (i, &victim) in pool.iter().enumerate() {
                    if self.entity_pred_matches(pred, &|_| None, victims[victim], false, None) {
                        found = Some(i);
                        break;
                    }
                }
                let Some(i) = found else {
                    return false;
                };
                pool.remove(i);
            }
            let unique = victims
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len() as i32;
            c.unique_entity_types
                .is_none_or(|(min, max)| unique >= min && unique <= max)
                && self.player_pred_ok(c, slots, selected, None)
        });
    }

    /// `SummonedEntityTrigger`: игрок призвал сущность (голем из тыквы).
    pub(crate) fn advancement_summoned_entity(
        &self,
        uuid: Uuid,
        entity: &str,
        target_equipment: &dyn Fn(&str) -> Option<(String, i32)>,
        slots: &[Option<Stack>],
        selected: usize,
    ) {
        self.advancement_run(uuid, "minecraft:summoned_entity", |c| {
            if c.target_unsupported {
                return false;
            }
            let entity_ok =
                c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, entity));
            let target_ok = c.target_equipment.iter().all(|(slot, pred)| {
                target_equipment(slot)
                    .is_some_and(|(name, damage)| self.item_pred_matches(pred, &name, damage))
            });
            entity_ok && target_ok && self.player_pred_ok(c, slots, selected, None)
        });
    }

    pub(crate) fn advancement_filled_bucket(&self, uuid: Uuid, item: &str) {
        self.advancement_run(uuid, "minecraft:filled_bucket", |c| {
            c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item))
        });
    }

    /// `hero_of_the_village` (`CriteriaTriggers.RAID_WIN`): игрок убил
    /// разбойника, и рейд закончился победой.
    pub(crate) fn advancement_hero_of_the_village(&self, uuid: Uuid) {
        self.advancement_run(uuid, "minecraft:hero_of_the_village", |_| true);
    }

    /// `voluntary_exile` (`CriteriaTriggers.RAID_OMEN`): игрок начал рейд.
    pub(crate) fn advancement_raid_omen(&self, uuid: Uuid) {
        self.advancement_run(uuid, "minecraft:voluntary_exile", |_| true);
    }

    /// `placed_block` (`PlayerTrigger`): блок поставлен в мир; свойства блока
    /// проверяются в точке установки (`match_block.state`).
    pub(crate) fn advancement_placed_block(&self, uuid: Uuid, _block: &str, pos: [i32; 3]) {
        self.advancement_run(uuid, "minecraft:placed_block", |c| {
            self.item_location_ok(c, pos)
        });
    }

    pub(crate) fn advancement_item_used_on_block(
        &self,
        uuid: Uuid,
        item: &str,
        _block: &str,
        pos: [i32; 3],
    ) {
        self.advancement_run(uuid, "minecraft:item_used_on_block", |c| {
            (c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item)))
                && self.item_location_ok(c, pos)
                && c.smokey.is_none_or(|want| want == self.is_smokey_at(pos))
        });
    }

    /// `used_ender_eye`: условие `distance` по квадрату расстояния.
    pub(crate) fn advancement_used_ender_eye(&self, uuid: Uuid, sqr_distance: f64) {
        self.advancement_run(uuid, "minecraft:used_ender_eye", |c| {
            c.distance
                .is_none_or(|(min, max)| sqr_distance >= min && sqr_distance <= max)
        });
    }

    /// `changed_dimension`: `from`/`to` измерий.
    pub(crate) fn advancement_changed_dimension(&self, uuid: Uuid, from: &str, to: &str) {
        self.advancement_run(uuid, "minecraft:changed_dimension", |c| {
            (c.from_dims.is_empty() || c.from_dims.iter().any(|w| short(w) == short(from)))
                && (c.to_dims.is_empty() || c.to_dims.iter().any(|w| short(w) == short(to)))
        });
    }

    /// `brewed_potion`: зелье из `PotionContents`.
    pub(crate) fn advancement_brewed_potion(&self, uuid: Uuid, potion: Option<&str>) {
        self.advancement_run(uuid, "minecraft:brewed_potion", |c| {
            c.potions.is_empty()
                || potion.is_some_and(|p| c.potions.iter().any(|w| short(w) == short(p)))
        });
    }

    /// `enchanted_item`: зачарованный предмет и стоимость в уровнях.
    pub(crate) fn advancement_enchanted_item(&self, uuid: Uuid, item: &str, levels: i32) {
        self.advancement_run(uuid, "minecraft:enchanted_item", |c| {
            (c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item)))
                && c.levels
                    .is_none_or(|(min, max)| levels >= min && levels <= max)
        });
    }

    /// `CrafterRecipeCraftedTrigger`: крафтер выбросил результат рецепта.
    pub(crate) fn advancement_crafter_recipe_crafted(&self, uuid: Uuid, recipe: &str) {
        self.advancement_run(uuid, "minecraft:crafter_recipe_crafted", |c| {
            c.recipes.is_empty() || c.recipes.iter().any(|w| short(w) == short(recipe))
        });
    }

    /// `LootTableTrigger`: игрок открыл контейнер с таблицей добычи.
    pub(crate) fn advancement_container_loot(&self, uuid: Uuid, table: &str) {
        self.advancement_run(uuid, "minecraft:player_generates_container_loot", |c| {
            c.loot_tables.is_empty() || c.loot_tables.iter().any(|w| short(w) == short(table))
        });
    }

    /// `EffectsChangedTrigger`: активные эффекты и (необязательно) источник.
    pub(crate) fn advancement_effects_changed(
        &self,
        uuid: Uuid,
        active: &[(&str, i32)],
        source: Option<&str>,
    ) {
        self.advancement_run(uuid, "minecraft:effects_changed", |c| {
            if c.unsupported_effects {
                return false;
            }
            if !c.source_entities.is_empty() {
                let Some(source) = source else { return false };
                if !c
                    .source_entities
                    .iter()
                    .any(|w| self.entity_matches(w, source))
                {
                    return false;
                }
            }
            c.effects_req.iter().all(|(name, amp)| {
                active.iter().any(|(have, level)| {
                    short(have) == short(name) && amp.is_none_or(|want| *level == want)
                })
            })
        });
    }

    /// `PlayerTrigger` для `minecraft:location`: биом, структуры, позиция,
    /// блок под ногами (`stepping_on`) и экипировка в точке игрока.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advancement_location(
        &self,
        uuid: Uuid,
        pos: [f64; 3],
        biome: &str,
        on_block: Option<&str>,
        slots: &[Option<Stack>],
        selected: usize,
        inside: &dyn Fn(&str) -> bool,
    ) {
        self.advancement_run(uuid, "minecraft:location", |c| {
            if c.unsupported_location {
                return false;
            }
            let biome_ok = c.biomes.is_empty()
                || c.biomes
                    .iter()
                    .any(|w| w.strip_prefix('#').is_none() && short(w) == short(biome));
            let structure_ok = c.structures.is_empty()
                || c.structures
                    .iter()
                    .any(|w| w.strip_prefix('#').is_none() && inside(w));
            let position_ok = c.position_ok(pos);
            let feet = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let dimension_ok = c.dimension_ok(self.active_dim().key());
            let block_ok = match &c.block {
                None => {
                    (c.block_state.is_empty() || self.block_state_matches(feet, &c.block_state))
                        && self.block_nbt_matches(feet, c.block_nbt.as_ref())
                }
                Some(want) => {
                    !c.block_unsupported
                        && self.block_name_at(feet).is_some_and(|name| {
                            want.is_empty() || want.iter().any(|w| self.block_matches(w, &name))
                        })
                        && self.block_state_matches(feet, &c.block_state)
                        && self.block_nbt_matches(feet, c.block_nbt.as_ref())
                }
            };
            let fluid_ok = match &c.fluid {
                None => true,
                Some(want) => {
                    !c.fluid_unsupported && {
                        let kind = self
                            .block(feet)
                            .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                            .map(|f| f.kind);
                        want.iter().any(|w| self.fluid_matches(w, kind))
                    }
                }
            };
            let light_ok = match c.light {
                None => true,
                Some((min, max)) => self
                    .raw_brightness_at(feet)
                    .is_some_and(|v| v >= min && v <= max),
            };
            let smokey_ok = c.smokey.is_none_or(|want| want == self.is_smokey_at(feet));
            let sky_ok = c.can_see_sky.is_none_or(|want| {
                want == self.with_world(|w| w.sky_light_at(feet).is_some_and(|l| l >= 15))
            });
            let step_ok = c.stepping_on.is_empty()
                || (!c.stepping_on_unsupported
                    && on_block.is_some_and(|block| {
                        c.stepping_on
                            .iter()
                            .any(|want| self.block_matches(want, block))
                    }));
            let equipment_ok = c.equipment.is_empty()
                || (!c.equipment_unsupported
                    && c.equipment.iter().all(|(slot, items)| {
                        let Some(index) = equipment_slot(slot, selected) else {
                            return false;
                        };
                        slots.get(index).copied().flatten().is_some_and(|s| {
                            items
                                .iter()
                                .any(|want| self.item_matches(want, self.item_name(s.item)))
                        })
                    }));
            biome_ok
                && structure_ok
                && position_ok
                && dimension_ok
                && block_ok
                && fluid_ok
                && light_ok
                && smokey_ok
                && sky_ok
                && step_ok
                && equipment_ok
        });
    }

    /// `Level.getMaxLocalRawBrightness`: свет с учётом времени и погоды.
    pub(super) fn raw_brightness_at(&self, pos: [i32; 3]) -> Option<i32> {
        let (sky, block) =
            self.with_world(|w| Some((w.sky_light_at(pos)?, w.block_light_at(pos)?)))?;
        let darken = self.sky_dimming();
        Some(i32::from(crate::mobs::raw_brightness(sky, block, darken)))
    }

    /// `Level.getSkyDarken` сейчас: ночь, дождь и гроза.
    pub(super) fn sky_dimming(&self) -> i32 {
        let weather = self.vars.weather();
        self.sky_darken_now(self.active_dim(), weather.rain, weather.thunder)
    }

    /// `conditions.location` для `item_used_on_block`/`placed_block`:
    /// проверка блока в `origin + offset`.
    fn item_location_ok(&self, c: &AdvancementCriterion, origin: [i32; 3]) -> bool {
        !c.item_location_unsupported
            && c.item_location
                .as_ref()
                .is_none_or(|check| self.block_check_matches(origin, check))
    }

    fn block_check_matches(&self, origin: [i32; 3], check: &BlockCheck) -> bool {
        match check {
            BlockCheck::Block {
                offset,
                blocks,
                state,
                nbt,
            } => {
                let pos = [
                    origin[0] + offset[0],
                    origin[1] + offset[1],
                    origin[2] + offset[2],
                ];
                (blocks.is_empty()
                    || self
                        .block_name_at(pos)
                        .is_some_and(|name| blocks.iter().any(|w| self.block_matches(w, &name))))
                    && self.block_state_matches(pos, state)
                    && self.block_nbt_matches(pos, nbt.as_ref())
            }
            BlockCheck::AllOf(list) => list
                .iter()
                .all(|term| self.block_check_matches(origin, term)),
            BlockCheck::AnyOf(list) => list
                .iter()
                .any(|term| self.block_check_matches(origin, term)),
        }
    }

    /// `BlockPredicate.nbt`: NBT блок-сущности в точке проверки.
    fn block_nbt_matches(&self, pos: [i32; 3], want: Option<&Tag>) -> bool {
        let Some(want) = want else {
            return true;
        };
        self.block_nbt(pos)
            .is_some_and(|nbt| nbt_matches(want, &Tag::Compound(nbt)))
    }

    /// `BlockPredicate.state`: совпадение свойств блока.
    fn block_state_matches(&self, pos: [i32; 3], want: &[(String, Vec<String>)]) -> bool {
        if want.is_empty() {
            return true;
        }
        let Some(state) = self.block(pos) else {
            return false;
        };
        want.iter().all(|(prop, values)| {
            self.survival
                .placement
                .prop(state, prop)
                .is_some_and(|have| values.iter().any(|v| v == have))
        })
    }

    /// `FluidPredicate`: id или тег (`water`/`lava`).
    fn fluid_matches(&self, want: &str, kind: Option<crate::fluids::Kind>) -> bool {
        use crate::fluids::Kind;
        let Some(kind) = kind else {
            return false;
        };
        match short(want.trim_start_matches('#')) {
            "water" | "flowing_water" => kind == Kind::Water,
            "lava" | "flowing_lava" => kind == Kind::Lava,
            _ => false,
        }
    }

    /// `CampfireBlock.isLitCampfire`.
    fn is_lit_campfire(&self, state: u32) -> bool {
        matches!(
            self.state_name(state),
            "minecraft:campfire" | "minecraft:soul_campfire"
        ) && self.survival.placement.prop(state, "lit") != Some("false")
    }

    /// `CampfireBlock.isSmokeyPos`: зажжённый костёр под точкой, дым не
    /// перекрыт коллизией (виртуальный столб `Block.column(4, 0, 16)`).
    fn is_smokey_at(&self, pos: [i32; 3]) -> bool {
        const POST: [f64; 6] = [0.375, 0.0, 0.375, 0.625, 1.0, 0.625];
        for i in 1..=5 {
            let below = [pos[0], pos[1] - i, pos[2]];
            let Some(state) = self.block(below) else {
                return false;
            };
            if self.is_lit_campfire(state) {
                return true;
            }
            if self
                .collision_boxes(state)
                .iter()
                .any(|b| box_overlaps(*b, POST))
            {
                return self
                    .block([below[0], below[1] - 1, below[2]])
                    .is_some_and(|s| self.is_lit_campfire(s));
            }
        }
        false
    }

    /// `recipe_crafted`: id рецепта и использованные ингредиенты.
    /// `PlayerInteractTrigger`: игрок взаимодействовал с сущностью.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advancement_player_interacted_with_entity(
        &self,
        uuid: Uuid,
        entity: &str,
        baby: bool,
        item: Option<&str>,
        slots: &[Option<Stack>],
        selected: usize,
        target_equipment: &dyn Fn(&str) -> Option<(String, i32)>,
    ) {
        self.advancement_run(uuid, "minecraft:player_interacted_with_entity", |c| {
            if c.player_pred_unsupported {
                return false;
            }
            let entity_ok =
                c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, entity));
            let baby_ok = c.entity_baby.is_none_or(|want| want == baby);
            let item_ok = c.items.is_empty()
                || item.is_some_and(|name| c.items.iter().any(|w| self.item_matches(w, name)));
            let target_ok = !c.target_unsupported
                && c.target_equipment.iter().all(|(slot, pred)| {
                    target_equipment(slot)
                        .is_some_and(|(name, damage)| self.item_pred_matches(pred, &name, damage))
                });
            entity_ok
                && baby_ok
                && item_ok
                && target_ok
                && self.player_pred_ok(c, slots, selected, None)
        });
    }

    /// `PickedUpItemTrigger` для `thrown_item_picked_up_by_entity`:
    /// сущность подобрала предмет, выброшенный игроком `owner`.
    pub(crate) fn advancement_thrown_item_picked_up_by_entity(
        &self,
        owner: Uuid,
        entity: &str,
        baby: bool,
        item: Option<&str>,
    ) {
        let Some((slots, selected)) = self
            .live
            .lock()
            .unwrap()
            .get(&owner)
            .map(|l| (l.slots, l.selected))
        else {
            return;
        };
        self.advancement_run(owner, "minecraft:thrown_item_picked_up_by_entity", |c| {
            let entity_ok =
                c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, entity));
            let baby_ok = c.entity_baby.is_none_or(|want| want == baby);
            let item_ok = c.items.is_empty()
                || item.is_some_and(|name| c.items.iter().any(|w| self.item_matches(w, name)));
            entity_ok
                && baby_ok
                && item_ok
                && !c.player_pred_unsupported
                && self.player_pred_ok(c, &slots, selected, None)
        });
    }

    /// `ItemPredicate`: предметы и точное значение `minecraft:damage`.
    fn item_pred_matches(&self, pred: &ItemPred, name: &str, damage: i32) -> bool {
        (pred.items.is_empty() || pred.items.iter().any(|w| self.item_matches(w, name)))
            && pred.damage.is_none_or(|want| want == damage)
    }

    /// `conditions.player` критерия (общая часть триггеров взаимодействия).
    fn player_pred_ok(
        &self,
        c: &AdvancementCriterion,
        slots: &[Option<Stack>],
        selected: usize,
        look: Option<&str>,
    ) -> bool {
        if c.player_pred_unsupported {
            return false;
        }
        c.player_pred.as_ref().is_none_or(|pred| {
            let equipment = |slot: &str| -> Option<(String, i32)> {
                let index = equipment_slot(slot, selected)?;
                slots
                    .get(index)
                    .copied()
                    .flatten()
                    .map(|s| (self.item_name(s.item).to_owned(), s.damage))
            };
            self.entity_pred_matches(pred, &equipment, "minecraft:player", false, look)
        })
    }

    /// `TameAnimalTrigger`: животное приручено.
    pub(crate) fn advancement_tame_animal(
        &self,
        uuid: Uuid,
        entity: &str,
        baby: bool,
        slots: &[Option<Stack>],
        selected: usize,
    ) {
        self.advancement_run(uuid, "minecraft:tame_animal", |c| {
            let entity_ok =
                c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, entity));
            let baby_ok = c.entity_baby.is_none_or(|want| want == baby);
            entity_ok
                && baby_ok
                && !c.target_unsupported
                && self.player_pred_ok(c, slots, selected, None)
        });
    }

    /// `PlayerInteractTrigger` `player_sheared_equipment`: ножницы сняли
    /// `item` с моба `entity`.
    pub(crate) fn advancement_sheared_equipment(
        &self,
        uuid: Uuid,
        entity: &str,
        baby: bool,
        item: &str,
    ) {
        self.advancement_run(uuid, "minecraft:player_sheared_equipment", |c| {
            (c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, entity)))
                && c.entity_baby.is_none_or(|want| want == baby)
                && (c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item)))
                && !c.target_unsupported
                && !c.player_pred_unsupported
        });
    }

    /// Проверка `EntityPredicate` (только поддержанные поля).
    fn entity_pred_matches(
        &self,
        pred: &EntityPred,
        equipment: &dyn Fn(&str) -> Option<(String, i32)>,
        entity: &str,
        baby: bool,
        look: Option<&str>,
    ) -> bool {
        match pred {
            EntityPred::Inverted(term) => {
                !self.entity_pred_matches(term, equipment, entity, baby, look)
            }
            EntityPred::AnyOf(list) => list
                .iter()
                .any(|term| self.entity_pred_matches(term, equipment, entity, baby, look)),
            EntityPred::AllOf(list) => list
                .iter()
                .all(|term| self.entity_pred_matches(term, equipment, entity, baby, look)),
            EntityPred::Properties {
                equipment: eq,
                entities,
                baby: want_baby,
                looking_at,
            } => {
                (entities.is_empty()
                    || entities
                        .iter()
                        .any(|want| self.entity_matches(want, entity)))
                    && want_baby.is_none_or(|want| want == baby)
                    && eq.iter().all(|(slot, pred)| {
                        equipment(slot).is_some_and(|(name, damage)| {
                            self.item_pred_matches(pred, &name, damage)
                        })
                    })
                    && looking_at.as_ref().is_none_or(|pred| {
                        look.is_some_and(|name| {
                            self.entity_pred_matches(pred, &|_| None, name, false, None)
                        })
                    })
            }
        }
    }

    pub(crate) fn advancement_recipe_crafted(&self, uuid: Uuid, recipe: &str, used: &[String]) {
        self.advancement_run(uuid, "minecraft:recipe_crafted", |c| {
            if !c.recipes.is_empty() && !c.recipes.iter().any(|w| short(w) == short(recipe)) {
                return false;
            }
            // `RecipeCraftedTrigger.TriggerInstance.matches`: каждый предикат
            // съедает один подходящий ингредиент (мультимножество).
            let mut remaining: Vec<&String> = used.iter().collect();
            for pred in &c.ingredients {
                let Some(pos) = remaining
                    .iter()
                    .position(|name| pred.iter().any(|w| self.item_matches(w, name)))
                else {
                    return false;
                };
                remaining.remove(pos);
            }
            true
        });
    }

    /// `bred_animals`: ребёнок, родитель и партнёр.
    pub(crate) fn advancement_bred_animals(
        &self,
        uuid: Uuid,
        child: &str,
        parent: &str,
        partner: &str,
    ) {
        self.advancement_run(uuid, "minecraft:bred_animals", |c| {
            let ok = |want: &[String], name: &str| {
                want.is_empty() || want.iter().any(|w| self.entity_matches(w, name))
            };
            ok(&c.child_entities, child)
                && ok(&c.parent_entities, parent)
                && ok(&c.partner_entities, partner)
        });
    }

    /// `enter_block`: блок, в который вошёл игрок (`conditions.blocks`).
    pub(crate) fn advancement_enter_block(&self, uuid: Uuid, block: &str) {
        self.advancement_run(uuid, "minecraft:enter_block", |c| {
            c.blocks.is_empty() || c.blocks.iter().any(|w| self.block_matches(w, block))
        });
    }

    /// `shot_crossbow`: предмет, из которого стреляли (`conditions.item`).
    pub(crate) fn advancement_shot_crossbow(&self, uuid: Uuid, item: &str) {
        self.advancement_run(uuid, "minecraft:shot_crossbow", |c| {
            c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item))
        });
    }

    /// `used_totem`: предмет тотема (`conditions.item`).
    pub(crate) fn advancement_used_totem(&self, uuid: Uuid, item: &str) {
        self.advancement_run(uuid, "minecraft:used_totem", |c| {
            c.items.is_empty() || c.items.iter().any(|w| self.item_matches(w, item))
        });
    }

    /// `nether_travel`: горизонталь от входа в Нижний мир.
    pub(crate) fn advancement_nether_travel(&self, uuid: Uuid, horizontal: f64) {
        self.advancement_run(uuid, "minecraft:nether_travel", |c| {
            c.travel_distance
                .is_none_or(|(min, max)| horizontal >= min && horizontal <= max)
        });
    }

    /// `channeled_lightning`: каждый `victims` должен найтись среди поражённых.
    pub(crate) fn advancement_channeled_lightning(&self, uuid: Uuid, struck: &[&str]) {
        self.advancement_run(uuid, "minecraft:channeled_lightning", |c| {
            c.victims
                .iter()
                .all(|want| struck.iter().any(|name| self.entity_matches(want, name)))
        });
    }

    /// `target_hit`: сила сигнала и горизонталь до точки попадания.
    pub(crate) fn advancement_target_hit(&self, uuid: Uuid, signal: i32, horizontal: f64) {
        self.advancement_run(uuid, "minecraft:target_hit", |c| {
            c.signal_strength
                .is_none_or(|(min, max)| signal >= min && signal <= max)
                && c.proj_distance
                    .is_none_or(|(min, max)| horizontal >= min && horizontal <= max)
        });
    }

    /// `player_hurt_entity`: цель, прямой источник и тип урона.
    /// `PlayerKillEntityTrigger`: игрок убил сущность.
    pub(crate) fn advancement_player_killed_entity(
        &self,
        uuid: Uuid,
        victim: &str,
        victim_pos: [f64; 3],
        killer_pos: Option<[f64; 3]>,
        damage: Option<&str>,
        captain: bool,
    ) {
        self.advancement_run(uuid, "minecraft:player_killed_entity", |c| {
            if c.victim_unsupported || c.killing_blow_unsupported || (c.victim_captain && !captain)
            {
                return false;
            }
            let entity_ok =
                c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, victim));
            let distance_ok = c.victim_distance.is_none_or(|(min, max)| {
                killer_pos.is_some_and(|k| {
                    let dx = victim_pos[0] - k[0];
                    let dz = victim_pos[2] - k[2];
                    let d = (dx * dx + dz * dz).sqrt();
                    d >= min && d <= max
                })
            });
            let blow_ok = c.killing_blow_tags.iter().all(|tag| {
                damage.is_some_and(|damage| {
                    self.survival
                        .damage_tags
                        .get(tag)
                        .is_some_and(|set| set.contains(damage))
                })
            });
            entity_ok && distance_ok && blow_ok
        });
    }

    pub(crate) fn advancement_player_hurt_entity(
        &self,
        uuid: Uuid,
        victim: &str,
        direct: &str,
        damage_type: &str,
    ) {
        self.advancement_run(uuid, "minecraft:player_hurt_entity", |c| {
            (c.entities.is_empty() || c.entities.iter().any(|w| self.entity_matches(w, victim)))
                && self.damage_matches(c, direct, damage_type)
        });
    }

    /// `entity_hurt_player`: игрок получил урон (и был ли он заблокирован).
    pub(crate) fn advancement_entity_hurt_player(
        &self,
        uuid: Uuid,
        direct: &str,
        damage_type: &str,
        blocked: bool,
    ) {
        self.advancement_run(uuid, "minecraft:entity_hurt_player", |c| {
            c.blocked.is_none_or(|b| b == blocked) && self.damage_matches(c, direct, damage_type)
        });
    }

    /// `DamagePredicate`: прямой источник и теги типа урона.
    fn damage_matches(&self, c: &AdvancementCriterion, direct: &str, damage_type: &str) -> bool {
        (c.direct_entities.is_empty()
            || c.direct_entities
                .iter()
                .any(|w| self.entity_matches(w, direct)))
            && c.damage_tags_req.iter().all(|tag| {
                self.survival
                    .damage_tags
                    .get(tag)
                    .is_some_and(|set| set.contains(damage_type))
            })
    }

    /// Тип сущности или `#тег` (`entity_type_tags`).
    fn entity_matches(&self, want: &str, name: &str) -> bool {
        if let Some(tag) = want.strip_prefix('#') {
            let key = if tag.contains(':') {
                tag.to_owned()
            } else {
                format!("minecraft:{tag}")
            };
            return self
                .survival
                .entity_type_tags
                .get(&key)
                .is_some_and(|set| set.contains(name));
        }
        short(want) == short(name)
    }

    fn advancement_run(
        &self,
        uuid: Uuid,
        trigger: &str,
        accept: impl Fn(&AdvancementCriterion) -> bool,
    ) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let mut changed = Vec::new();
        let mut completed = Vec::new();
        // Выданные критерии — для события после замка.
        let mut granted = Vec::new();
        let watched = self.event_listens(crate::live::Event::PlayerAdvancementCriterionGrant);
        {
            let mut all = self.advancement_progress.lock().unwrap();
            let progress = all.entry(uuid).or_default();
            for def in self.survival.advancements.iter() {
                // Событие чаще всего не относится к этому достижению:
                // без дешёвой проверки триггера мы бы заводили запись в
                // карте прогресса и клонировали id на каждое событие.
                if !def.criteria.iter().any(|c| c.trigger == trigger) {
                    continue;
                }
                // `PlayerAdvancements.award` на родителя не смотрит: «Не отходя
                // от кассы!» выдают и без «Приключений». Рецепты открывает
                // книга рецептов, их достижения ждут корня `recipes/root`.
                if def.display.is_none() && !self.adv_parent_done(progress, def.parent.as_deref()) {
                    continue;
                }
                let was = progress
                    .get(&def.id)
                    .is_some_and(|p| Self::adv_done(p, def));
                let mut touched = false;
                {
                    let entry = progress.entry(def.id.clone()).or_default();
                    for c in &def.criteria {
                        if c.trigger != trigger || !accept(c) {
                            continue;
                        }
                        if !entry.contains_key(&c.name) {
                            entry.insert(c.name.clone(), now);
                            touched = true;
                            if watched {
                                granted.push((def.id.clone(), c.name.clone()));
                            }
                        }
                    }
                }
                if touched {
                    changed.push(def.id.clone());
                    let entry = &progress[&def.id];
                    if !was && Self::adv_done(entry, def) {
                        completed.push(def.id.clone());
                    }
                }
            }
        }
        for (id, criterion) in granted {
            if self.criterion_vetoed(uuid, &id, &criterion) {
                if let Some(p) = self
                    .advancement_progress
                    .lock()
                    .unwrap()
                    .get_mut(&uuid)
                    .and_then(|all| all.get_mut(&id))
                {
                    p.remove(&criterion);
                }
                completed.retain(|c| *c != id);
            }
        }
        changed.sort();
        changed.dedup();
        completed.sort();
        completed.dedup();
        if !changed.is_empty() {
            self.send_advancement_progress(uuid, &changed);
        }
        for id in completed {
            self.announce_advancement(uuid, &id);
        }
    }

    /// `ItemPredicate.test` по имени: предмет или `#тег`.
    fn item_matches(&self, want: &str, name: &str) -> bool {
        if let Some(tag) = want.strip_prefix('#') {
            let key = if tag.contains(':') {
                tag.to_owned()
            } else {
                format!("minecraft:{tag}")
            };
            return self
                .survival
                .item_tags
                .get(&key)
                .is_some_and(|set| set.contains(name));
        }
        short(want) == short(name)
    }

    /// `BlockPredicate` по имени блока: блок или `#тег`.
    fn block_matches(&self, want: &str, name: &str) -> bool {
        if let Some(tag) = want.strip_prefix('#') {
            let key = if tag.contains(':') {
                tag.to_owned()
            } else {
                format!("minecraft:{tag}")
            };
            return self
                .survival
                .block_tags
                .get(&key)
                .is_some_and(|set| set.contains(name));
        }
        short(want) == short(name)
    }

    fn announce_advancement(&self, uuid: Uuid, id: &str) {
        let Some(def) = self.adv(id) else {
            return;
        };
        // Тост уходит пакетом прогресса и при выключенном правиле. Чат — нет.
        // Скрытые достижения ваниль тоже объявляет.
        let display = def
            .display
            .as_ref()
            .filter(|d| d.announce && self.vars.flag("show_advancement_messages"));
        let Some(display) = display else {
            self.advancement_done(uuid, id, None);
            return;
        };
        let name = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entry.name.clone())
            .unwrap_or_default();
        let kind = match display.frame {
            1 => "challenge",
            2 => "goal",
            _ => "task",
        };
        let message = serde_json::json!({
            "translate": format!("chat.type.advancement.{kind}"),
            "with": [self.player_component(uuid, &name), decorated_name(display)],
        });
        let mut text = message.to_string();
        match self.advancement_done(uuid, id, Some(&text)) {
            Some(None) => return,
            Some(Some(changed)) => text = changed,
            None => {}
        }
        self.advancement_chat.lock().unwrap().push(text.clone());
        self.hub.send(
            None,
            chunkwake_protocol::text::system_chat_json(self.ids.system_chat, &text, false),
        );
    }

    fn adv_body(w: &mut Writer, def: &AdvancementDef, icon_id: Option<i32>) {
        // parent: optional identifier.
        w.bool(def.parent.is_some());
        if let Some(parent) = &def.parent {
            w.string(&format!("minecraft:{parent}"));
        }
        // display: optional.
        w.bool(def.display.is_some());
        if let Some(d) = &def.display {
            text::write_component(w, &d.title);
            text::write_component(w, &d.description);
            // icon: ItemStackTemplate (item, count, пустой patch).
            w.var_int(icon_id.unwrap_or(0))
                .var_int(1)
                .var_int(0)
                .var_int(0);
            w.var_int(d.frame);
            let mut flags = 0i32;
            if d.background.is_some() {
                flags |= 1;
            }
            if d.show_toast {
                flags |= 2;
            }
            if d.hidden {
                flags |= 4;
            }
            w.i32(flags);
            if let Some(bg) = &d.background {
                w.string(bg);
            }
        }
        // requirements: list<list<string>>.
        w.var_int(def.requirements.len() as i32);
        for group in &def.requirements {
            w.var_int(group.len() as i32);
            for name in group {
                w.string(name);
            }
        }
        w.bool(true);
    }

    fn advancement_packets(
        &self,
        reset: bool,
        added: &[&AdvancementDef],
        progress: &[(String, FastMap<String, i64>)],
    ) -> Vec<u8> {
        let mut w = Writer::new();
        w.var_int(self.ids.update_advancements).bool(reset);
        w.var_int(added.len() as i32);
        for def in added {
            w.string(&format!("minecraft:{}", def.id));
            let icon = def.display.as_ref().and_then(|d| self.item_id(&d.icon));
            Self::adv_body(&mut w, def, icon);
            w.f32(def.x).f32(def.y);
        }
        w.var_int(0); // removed
        w.var_int(progress.len() as i32);
        for (id, criteria) in progress {
            w.string(&format!("minecraft:{id}"));
            w.var_int(criteria.len() as i32);
            for (name, at) in criteria {
                // `CriterionProgress`: optional Instant (bool + long). Время
                // пишется только у полученного критерия, иначе клиент читает
                // лишние 8 байт и падает на декодировании пакета.
                w.string(name).bool(*at > 0);
                if *at > 0 {
                    w.i64(*at);
                }
            }
        }
        w.bool(true);
        w.buf
    }

    /// Полный пакет при входе: все определения и накопленный прогресс.
    pub(crate) fn full_advancement_packet(&self, uuid: Uuid) -> Option<Vec<u8>> {
        if self.survival.advancements.is_empty() {
            return None;
        }
        let all: Vec<&AdvancementDef> = self.survival.advancements.iter().collect();
        let progress = self
            .advancement_progress
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| {
                p.iter()
                    .map(|(id, c)| (id.clone(), c.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Some(self.advancement_packets(true, &all, &progress))
    }

    fn send_advancement_progress(&self, uuid: Uuid, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let all = self.advancement_progress.lock().unwrap();
        let progress: Vec<(String, FastMap<String, i64>)> = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    all.get(&uuid)
                        .and_then(|p| p.get(id))
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .collect();
        drop(all);
        let packet = self.advancement_packets(false, &[], &progress);
        self.send_to(uuid, packet);
    }

    /// Загруженный с диска прогресс.
    pub(crate) fn load_advancement_progress(
        &self,
        uuid: Uuid,
        data: Vec<(String, Vec<(String, i64)>)>,
    ) {
        // Неизвестные id (например, удалённый датапак) в ванили отбрасываются.
        let map: AdvProgress = data
            .into_iter()
            .filter_map(|(id, criteria)| {
                let id = short(&id);
                self.adv(id)
                    .map(|_| (id.to_owned(), criteria.into_iter().collect()))
            })
            .collect();
        self.advancement_progress.lock().unwrap().insert(uuid, map);
    }

    /// Прогресс для `advancements/<uuid>.json`.
    pub(crate) fn collect_advancement_progress(
        &self,
        uuid: Uuid,
    ) -> Vec<(String, Vec<(String, i64)>)> {
        self.advancement_progress
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| {
                p.iter()
                    .filter(|(_, c)| !c.is_empty())
                    .map(|(id, c)| (id.clone(), c.iter().map(|(k, &v)| (k.clone(), v)).collect()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn forget_advancements(&self, uuid: Uuid) {
        self.advancement_progress.lock().unwrap().remove(&uuid);
        self.inventory_seen.lock().unwrap().remove(&uuid);
    }

    /// `/advancement grant|revoke`: список id для `everything` и потомков.
    pub(crate) fn advancement_ids(&self) -> Vec<String> {
        self.survival
            .advancements
            .iter()
            .map(|a| a.id.clone())
            .collect()
    }

    fn adv_descendants(&self, root: &str) -> Vec<String> {
        let mut out = vec![root.to_owned()];
        let mut i = 0;
        while i < out.len() {
            let parent = out[i].clone();
            for def in self.survival.advancements.iter() {
                if def.parent.as_deref() == Some(parent.as_str()) {
                    out.push(def.id.clone());
                }
            }
            i += 1;
        }
        out
    }

    fn adv_ancestors(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = self.adv(id).and_then(|d| d.parent.clone());
        while let Some(p) = cur {
            cur = self.adv(&p).and_then(|d| d.parent.clone());
            out.push(p);
        }
        out
    }

    /// Выдать критерии достижения (`criterion = None` — все).
    pub(crate) fn advancement_grant(&self, uuid: Uuid, id: &str, criterion: Option<&str>) -> bool {
        let Some(def) = self.adv(id) else {
            return false;
        };
        let was = {
            let all = self.advancement_progress.lock().unwrap();
            all.get(&uuid)
                .and_then(|progress| progress.get(id))
                .is_some_and(|entry| Self::adv_done(entry, def))
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let mut changed = vec![id.to_owned()];
        let mut names: Vec<String> = def
            .criteria
            .iter()
            .filter(|c| criterion.is_none_or(|name| c.name == name))
            .map(|c| c.name.clone())
            .collect();
        if self.event_listens(crate::live::Event::PlayerAdvancementCriterionGrant) {
            // Уже выданные не переспрашиваем; событие — без замка прогресса.
            if let Some(have) = self
                .advancement_progress
                .lock()
                .unwrap()
                .get(&uuid)
                .and_then(|all| all.get(id))
            {
                names.retain(|n| !have.contains_key(n));
            }
            names.retain(|n| !self.criterion_vetoed(uuid, id, n));
        }
        let mut granted = false;
        {
            let mut all = self.advancement_progress.lock().unwrap();
            let entry = all
                .entry(uuid)
                .or_default()
                .entry(id.to_owned())
                .or_default();
            for name in names {
                entry.entry(name).or_insert_with(|| {
                    granted = true;
                    now
                });
            }
        }
        // Родительские достижения тоже нужны для видимости.
        for p in self.adv_ancestors(id) {
            changed.push(p.clone());
        }
        let done = {
            let all = self.advancement_progress.lock().unwrap();
            all.get(&uuid)
                .and_then(|progress| progress.get(id))
                .is_some_and(|entry| Self::adv_done(entry, def))
        };
        self.send_advancement_progress(uuid, &changed);
        // `/advancement grant` объявляет только что закрытое достижение.
        if !was && done {
            self.announce_advancement(uuid, id);
        }
        granted
    }

    pub(crate) fn advancement_revoke(&self, uuid: Uuid, id: &str, criterion: Option<&str>) -> bool {
        let mut changed = vec![id.to_owned()];
        let mut revoked = false;
        {
            let mut all = self.advancement_progress.lock().unwrap();
            let progress = all.entry(uuid).or_default();
            match criterion {
                Some(name) => {
                    if let Some(entry) = progress.get_mut(id) {
                        revoked = entry.remove(name).is_some();
                        if entry.is_empty() {
                            progress.remove(id);
                        }
                    }
                }
                None => {
                    revoked = progress.remove(id).is_some_and(|entry| !entry.is_empty());
                }
            }
        }
        for p in self.adv_ancestors(id) {
            changed.push(p);
        }
        self.send_advancement_progress(uuid, &changed);
        revoked
    }

    /// `everything`: id всех достижений.
    pub(crate) fn advancement_all(&self) -> Vec<String> {
        self.advancement_ids()
    }

    /// `from`: достижение и потомки; `through`/`until`: предки.
    pub(crate) fn advancement_from(&self, id: &str) -> Vec<String> {
        self.adv_descendants(id)
    }

    pub(crate) fn advancement_through(&self, id: &str, include: bool) -> Vec<String> {
        let mut out = self.adv_ancestors(id);
        if include {
            out.insert(0, id.to_owned());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location_advancement(location: serde_json::Value) -> AdvancementCriterion {
        let json = serde_json::json!({
            "criteria": {
                "here": {
                    "trigger": "minecraft:location",
                    "conditions": {
                        "player": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {"minecraft:location": location}
                        }
                    }
                }
            },
            "requirements": [["here"]]
        });
        let def = parse_advancement("test/pos", &json).expect("advancement");
        def.criteria.into_iter().next().expect("criterion")
    }

    /// Файлы самой игры: набор — это все предметы сразу, а высота сделки —
    /// условие игрока.
    #[test]
    fn vanilla_sets_and_trade_height() {
        let Ok(dir) = std::env::var("CHUNKWAKE_DATA") else {
            return;
        };
        let all = load_advancements(Path::new(&dir));
        let first = |id: &str| {
            let def = all.iter().find(|a| a.id == id).expect(id);
            def.criteria[0].clone()
        };
        assert_eq!(first("nether/netherite_armor").item_sets.len(), 4);
        assert_eq!(first("husbandry/froglights").item_sets.len(), 3);
        assert!(first("nether/obtain_blaze_rod").item_sets.is_empty());
        let trade = first("adventure/trade_at_world_height");
        assert!(!trade.position_ok([0.0, 128.0, 0.0]));
        assert!(trade.position_ok([0.0, 319.0, 0.0]));
        assert!(first("adventure/trade").position_ok([0.0, 64.0, 0.0]));
    }

    #[test]
    fn location_position_parses_axes() {
        let c = location_advancement(serde_json::json!({
            "position": {
                "x": {"min": 1.0, "max": 2.0},
                "y": 3.0,
                "z": {"max": 4.5}
            }
        }));
        assert!(!c.unsupported_location);
        assert_eq!(
            c.position,
            vec![
                ("x".to_owned(), (1.0, 2.0)),
                ("y".to_owned(), (3.0, 3.0)),
                ("z".to_owned(), (f64::NEG_INFINITY, 4.5)),
            ]
        );
    }

    #[test]
    fn location_position_exclusive_is_unsupported() {
        let c = location_advancement(serde_json::json!({
            "position": {"x": {"min_exclusive": 0.0}}
        }));
        assert!(c.unsupported_location);
    }

    #[test]
    fn location_extra_fields_parse() {
        let c = location_advancement(serde_json::json!({
            "dimension": "minecraft:the_nether",
            "smokey": true,
            "light": {"light": {"min": 0, "max": 7}},
            "block": {"blocks": ["minecraft:beehive", "#minecraft:campfires"]},
            "fluid": {"fluid": "#minecraft:water"},
            "can_see_sky": false
        }));
        assert!(!c.unsupported_location);
        assert_eq!(c.dimension.as_deref(), Some("the_nether"));
        assert_eq!(c.smokey, Some(true));
        assert_eq!(c.light, Some((0, 7)));
        assert_eq!(
            c.block,
            Some(vec![
                "minecraft:beehive".to_owned(),
                "#minecraft:campfires".to_owned()
            ])
        );
        assert_eq!(c.fluid, Some(vec!["#minecraft:water".to_owned()]));
        assert!(!c.fluid_unsupported);
        assert_eq!(c.can_see_sky, Some(false));
    }

    #[test]
    fn location_block_state_parses_and_nbt_is_unsupported() {
        let c = location_advancement(serde_json::json!({
            "block": {"blocks": "minecraft:campfire", "state": {"lit": "true"}}
        }));
        assert!(!c.block_unsupported);
        assert!(!c.unsupported_location);
        assert_eq!(c.block, Some(vec!["minecraft:campfire".to_owned()]));
        assert_eq!(
            c.block_state,
            vec![("lit".to_owned(), vec!["true".to_owned()])]
        );

        // Список значений и состояние без `blocks` (любой блок).
        let c = location_advancement(serde_json::json!({
            "block": {"state": {"note": ["3", "5"]}}
        }));
        assert!(!c.block_unsupported);
        assert_eq!(c.block, Some(Vec::new()));
        assert_eq!(
            c.block_state,
            vec![("note".to_owned(), vec!["3".to_owned(), "5".to_owned()])]
        );

        // `components` блока не поддержаны (NBT теперь разбирается).
        let c = location_advancement(serde_json::json!({
            "block": {"blocks": "minecraft:chest", "components": {}}
        }));
        assert!(c.block_unsupported);
        assert!(!c.unsupported_location);

        // Числовой диапазон (`min`/`max`) не поддержан.
        let c = location_advancement(serde_json::json!({
            "block": {"state": {"level": {"min": "1"}}}
        }));
        assert!(c.block_unsupported);

        let c = location_advancement(serde_json::json!({
            "fluid": {"fluid": "minecraft:water", "nbt": 1}
        }));
        assert!(c.fluid_unsupported);
        assert!(!c.unsupported_location);

        let c = location_advancement(serde_json::json!({
            "light": {"light": {"min_exclusive": 1}}
        }));
        assert!(c.unsupported_location);
    }

    #[test]
    fn entity_pred_parses_piglin_player_tree() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:player_interacted_with_entity",
                    "conditions": {
                        "item": {"items": "#minecraft:piglin_loved"},
                        "entity": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:entity_type": "minecraft:piglin",
                                "minecraft:flags": {"is_baby": false}
                            }
                        },
                        "player": {
                            "type": "minecraft:inverted",
                            "term": {
                                "type": "minecraft:any_of",
                                "terms": [
                                    {
                                        "type": "minecraft:entity_properties",
                                        "entity": "this",
                                        "predicate": {
                                            "minecraft:equipment": {
                                                "head": {"items": "#minecraft:piglin_safe_armor"}
                                            }
                                        }
                                    },
                                    {
                                        "type": "minecraft:entity_properties",
                                        "entity": "this",
                                        "predicate": {
                                            "minecraft:equipment": {
                                                "feet": {"items": "#minecraft:piglin_safe_armor"}
                                            }
                                        }
                                    }
                                ]
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/interact", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.player_pred_unsupported);
        assert_eq!(c.entity_baby, Some(false));
        assert_eq!(c.items, vec!["#minecraft:piglin_loved".to_owned()]);
        assert_eq!(c.entities, vec!["minecraft:piglin".to_owned()]);
        match &c.player_pred {
            Some(EntityPred::Inverted(term)) => match term.as_ref() {
                EntityPred::AnyOf(list) => assert_eq!(list.len(), 2),
                _ => panic!("ожидался any_of"),
            },
            _ => panic!("ожидался inverted"),
        }
    }

    #[test]
    fn distract_piglin_data_parses_supported() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/vanilla-cache/26.4.1/data/minecraft/advancement/nether/distract_piglin.json");
        if !file.exists() {
            return;
        }
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let def = parse_advancement("minecraft:nether/distract_piglin", &json).unwrap();
        assert_eq!(def.criteria.len(), 2);
        for c in &def.criteria {
            assert!(!c.player_pred_unsupported, "{}: unsupported", c.name);
            assert_eq!(c.entity_baby, Some(false));
            assert_eq!(c.entities, vec!["minecraft:piglin".to_owned()]);
            assert!(c.player_pred.is_some());
        }
        assert_eq!(
            def.criteria[0].items,
            vec!["#minecraft:piglin_loved".to_owned()]
        );
        assert_eq!(
            def.criteria[1].items,
            vec!["minecraft:gold_ingot".to_owned()]
        );
    }

    #[test]
    fn entity_pred_equipment_unknown_component_is_unsupported() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:player_interacted_with_entity",
                    "conditions": {
                        "player": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:equipment": {
                                    "head": {
                                        "items": "minecraft:golden_helmet",
                                        "components": {"minecraft:enchantments": {}}
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/interact2", &json).expect("advancement");
        assert!(def.criteria[0].player_pred_unsupported);
    }

    #[test]
    fn target_equipment_body_damage_parses() {
        let json = serde_json::json!({
            "criteria": {
                "repair_wolf_armor": {
                    "trigger": "minecraft:player_interacted_with_entity",
                    "conditions": {
                        "entity": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:entity_type": "minecraft:wolf",
                                "minecraft:equipment": {
                                    "body": {
                                        "items": "minecraft:wolf_armor",
                                        "components": {"minecraft:damage": 0}
                                    }
                                }
                            }
                        },
                        "item": {"items": "minecraft:armadillo_scute"}
                    }
                }
            },
            "requirements": [["repair_wolf_armor"]]
        });
        let def = parse_advancement("test/repair_wolf", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.target_unsupported);
        assert_eq!(c.entities, vec!["minecraft:wolf".to_owned()]);
        assert_eq!(
            c.target_equipment,
            vec![(
                "body".to_owned(),
                ItemPred {
                    items: vec!["minecraft:wolf_armor".to_owned()],
                    damage: Some(0)
                }
            )]
        );
        assert_eq!(c.items, vec!["minecraft:armadillo_scute".to_owned()]);
    }

    #[test]
    fn target_equipment_unknown_field_is_unsupported() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:player_interacted_with_entity",
                    "conditions": {
                        "entity": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:components": {
                                    "minecraft:frog/variant": "minecraft:cold"
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/frog", &json).expect("advancement");
        assert!(def.criteria[0].target_unsupported);
    }

    #[test]
    fn tame_animal_without_conditions_matches_any() {
        let json = serde_json::json!({
            "criteria": {
                "tamed_animal": {"trigger": "minecraft:tame_animal"}
            },
            "requirements": [["tamed_animal"]]
        });
        let def = parse_advancement("test/tame", &json).expect("advancement");
        let c = &def.criteria[0];
        assert_eq!(c.trigger, "minecraft:tame_animal");
        assert!(c.entities.is_empty());
        assert!(c.items.is_empty());
        assert!(c.entity_baby.is_none());
        assert!(c.player_pred.is_none());
        assert!(!c.player_pred_unsupported);
    }

    #[test]
    fn killed_entity_distance_and_killing_blow_parse() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:player_killed_entity",
                    "conditions": {
                        "entity": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:distance": {"horizontal": {"min": 50.0}},
                                "minecraft:entity_type": "minecraft:skeleton"
                            }
                        },
                        "killing_blow": {
                            "tags": [{"expected": true, "id": "#minecraft:is_projectile"}]
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/sniper", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.victim_unsupported);
        assert!(!c.killing_blow_unsupported);
        assert_eq!(c.victim_distance, Some((50.0, f64::INFINITY)));
        assert_eq!(
            c.killing_blow_tags,
            vec!["minecraft:is_projectile".to_owned()]
        );
        assert_eq!(c.entities, vec!["minecraft:skeleton".to_owned()]);
    }

    #[test]
    fn killed_entity_unsupported_fields() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:player_killed_entity",
                    "conditions": {
                        "entity": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:equipment": {"head": {"items": "minecraft:white_banner"}}
                            }
                        },
                        "killing_blow": {
                            "direct_entity": {"minecraft:entity_type": "minecraft:wind_charge"}
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/sniper2", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(c.victim_unsupported);
        assert!(c.killing_blow_unsupported);
    }

    #[test]
    fn item_used_on_block_smokey_parses() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:item_used_on_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:all_of",
                            "terms": [
                                {
                                    "type": "minecraft:location_check",
                                    "predicate": {
                                        "block": {"blocks": "#minecraft:beehives"},
                                        "smokey": true
                                    }
                                },
                                {
                                    "type": "minecraft:match_tool",
                                    "predicate": {"items": "minecraft:glass_bottle"}
                                }
                            ]
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/honey", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        assert_eq!(c.smokey, Some(true));
        assert_eq!(c.blocks, vec!["#minecraft:beehives".to_owned()]);
        assert_eq!(c.items, vec!["minecraft:glass_bottle".to_owned()]);
    }

    #[test]
    fn nbt_matches_compound_subset_and_lists() {
        let want = parse_nbt_predicate(&serde_json::json!("{Lock:\"Probe\"}")).unwrap();
        let have =
            crate::play::commands::snbt::parse_value("{Lock:\"Probe\",id:\"minecraft:chest\",x:1}")
                .unwrap();
        assert!(nbt_matches(&want, &have));
        // Значение отличается.
        let other = crate::play::commands::snbt::parse_value("{Lock:\"Other\"}").unwrap();
        assert!(!nbt_matches(&want, &other));
        // Другой тип тега (Int вместо Byte).
        let int = crate::play::commands::snbt::parse_value("{a:1}").unwrap();
        let byte = crate::play::commands::snbt::parse_value("{a:1b}").unwrap();
        assert!(!nbt_matches(&int, &byte));
        // Списки: элементы входят в фактический список.
        let list = parse_nbt_predicate(&serde_json::json!("{Items:[{Slot:0b}]}")).unwrap();
        let have = crate::play::commands::snbt::parse_value(
            "{Items:[{Slot:3b,count:1},{Slot:0b,count:2}]}",
        )
        .unwrap();
        assert!(nbt_matches(&list, &have));
        let have = crate::play::commands::snbt::parse_value("{Items:[{Slot:3b}]}").unwrap();
        assert!(!nbt_matches(&list, &have));
    }

    #[test]
    fn location_block_nbt_parses_and_invalid_is_unsupported() {
        let c = location_advancement(serde_json::json!({
            "block": {"blocks": "minecraft:chest", "nbt": "{Lock:\"Probe\"}"}
        }));
        assert!(!c.block_unsupported);
        assert!(!c.unsupported_location);
        let Some(Tag::Compound(nbt)) = &c.block_nbt else {
            panic!("nbt не разобран: {:?}", c.block_nbt);
        };
        assert_eq!(nbt.get("Lock"), Some(&Tag::String("Probe".to_owned())));

        let c = location_advancement(serde_json::json!({
            "block": {"blocks": "minecraft:chest", "nbt": "{Lock:"}
        }));
        assert!(c.block_unsupported);

        let c = location_advancement(serde_json::json!({
            "block": {"blocks": "minecraft:chest", "nbt": 5}
        }));
        assert!(c.block_unsupported);

        // Не компаунд (список) не поддержан.
        let c = location_advancement(serde_json::json!({
            "block": {"nbt": "[1,2]"}
        }));
        assert!(c.block_unsupported);
    }

    #[test]
    fn item_used_on_block_nbt_parses() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:item_used_on_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:location_check",
                            "predicate": {
                                "block": {
                                    "blocks": "minecraft:chest",
                                    "nbt": "{Lock:\"Probe\"}"
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/nbt_item", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        let Some(BlockCheck::Block { nbt, .. }) = &c.item_location else {
            panic!("location не разобран: {:?}", c.item_location);
        };
        let Some(Tag::Compound(nbt)) = nbt else {
            panic!("nbt не разобран: {nbt:?}");
        };
        assert_eq!(nbt.get("Lock"), Some(&Tag::String("Probe".to_owned())));
    }

    #[test]
    fn placed_block_nbt_parses() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:placed_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:match_block",
                            "blocks": "minecraft:chest",
                            "nbt": "{Lock:\"Probe\"}"
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/nbt_placed", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        let Some(BlockCheck::Block { offset, nbt, .. }) = &c.item_location else {
            panic!("location не разобран: {:?}", c.item_location);
        };
        assert_eq!(*offset, [0, 0, 0]);
        assert!(nbt.is_some());
    }

    #[test]
    fn placed_block_match_block_state_parses() {
        let json = serde_json::json!({
            "criteria": {
                "place_dried_ghast_in_water": {
                    "trigger": "minecraft:placed_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:match_block",
                            "blocks": "minecraft:dried_ghast",
                            "state": {"waterlogged": "true"}
                        }
                    }
                }
            },
            "requirements": [["place_dried_ghast_in_water"]]
        });
        let def = parse_advancement("test/ghast", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        assert_eq!(
            c.item_location,
            Some(BlockCheck::Block {
                offset: [0, 0, 0],
                blocks: vec!["minecraft:dried_ghast".to_owned()],
                state: vec![("waterlogged".to_owned(), vec!["true".to_owned()])],
                nbt: None,
            })
        );
    }

    #[test]
    fn placed_block_location_offsets_parse() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:placed_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:any_of",
                            "terms": [
                                {
                                    "type": "minecraft:location_check",
                                    "offsetZ": 1,
                                    "predicate": {
                                        "block": {
                                            "blocks": "minecraft:comparator",
                                            "state": {"facing": "north"}
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/bookshelf", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        assert_eq!(
            c.item_location,
            Some(BlockCheck::AnyOf(vec![BlockCheck::Block {
                offset: [0, 0, 1],
                blocks: vec!["minecraft:comparator".to_owned()],
                state: vec![("facing".to_owned(), vec!["north".to_owned()])],
                nbt: None,
            }]))
        );
    }

    #[test]
    fn item_used_on_block_location_list_and_offsets_parse() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:item_used_on_block",
                    "conditions": {
                        "location": [
                            {
                                "type": "minecraft:match_block",
                                "blocks": "minecraft:stone"
                            },
                            {
                                "type": "minecraft:location_check",
                                "offsetY": 1,
                                "predicate": {
                                    "block": {"blocks": "minecraft:oak_slab"}
                                }
                            }
                        ]
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/offset", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        assert_eq!(
            c.item_location,
            Some(BlockCheck::AllOf(vec![
                BlockCheck::Block {
                    offset: [0, 0, 0],
                    blocks: vec!["minecraft:stone".to_owned()],
                    state: Vec::new(),
                    nbt: None,
                },
                BlockCheck::Block {
                    offset: [0, 1, 0],
                    blocks: vec!["minecraft:oak_slab".to_owned()],
                    state: Vec::new(),
                    nbt: None,
                },
            ]))
        );
    }

    #[test]
    fn item_used_on_block_block_state_parses() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:item_used_on_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:location_check",
                            "predicate": {
                                "block": {
                                    "blocks": "minecraft:farmland",
                                    "state": {"moisture": "7"}
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/state", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.item_location_unsupported);
        assert_eq!(
            c.item_location,
            Some(BlockCheck::Block {
                offset: [0, 0, 0],
                blocks: vec!["minecraft:farmland".to_owned()],
                state: vec![("moisture".to_owned(), vec!["7".to_owned()])],
                nbt: None,
            })
        );
    }

    #[test]
    fn item_used_on_block_unknown_location_is_unsupported() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:item_used_on_block",
                    "conditions": {
                        "location": {
                            "type": "minecraft:location_check",
                            "predicate": {
                                "block": {
                                    "blocks": "minecraft:beehive",
                                    "components": {}
                                },
                                "smokey": true
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/honey2", &json).expect("advancement");
        assert!(def.criteria[0].item_location_unsupported);
    }

    #[test]
    fn filled_bucket_cod_parses() {
        let json = serde_json::json!({
            "criteria": {
                "cod_bucket": {
                    "trigger": "minecraft:filled_bucket",
                    "conditions": {"item": {"items": "minecraft:cod_bucket"}}
                }
            },
            "requirements": [["cod_bucket"]]
        });
        let def = parse_advancement("test/fish", &json).expect("advancement");
        let c = &def.criteria[0];
        assert_eq!(c.trigger, "minecraft:filled_bucket");
        assert_eq!(c.items, vec!["minecraft:cod_bucket".to_owned()]);
    }

    #[test]
    fn summoned_entity_parses_entity_type() {
        let json = serde_json::json!({
            "criteria": {
                "summoned_golem": {
                    "trigger": "minecraft:summoned_entity",
                    "conditions": {
                        "entity": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {"minecraft:entity_type": "minecraft:iron_golem"}
                        }
                    }
                }
            },
            "requirements": [["summoned_golem"]]
        });
        let def = parse_advancement("test/golem", &json).expect("advancement");
        let c = &def.criteria[0];
        assert_eq!(c.trigger, "minecraft:summoned_entity");
        assert_eq!(c.entities, vec!["minecraft:iron_golem".to_owned()]);
        assert!(!c.target_unsupported);
        assert!(c.player_pred.is_none());
    }

    #[test]
    fn killed_by_arrow_two_birds_parses() {
        let json = serde_json::json!({
            "criteria": {
                "two_birds": {
                    "trigger": "minecraft:killed_by_arrow",
                    "conditions": {
                        "fired_from_weapon": {"items": "minecraft:crossbow"},
                        "victims": [
                            {
                                "type": "minecraft:entity_properties",
                                "entity": "this",
                                "predicate": {"minecraft:entity_type": "minecraft:phantom"}
                            },
                            {
                                "type": "minecraft:entity_properties",
                                "entity": "this",
                                "predicate": {"minecraft:entity_type": "minecraft:phantom"}
                            }
                        ]
                    }
                }
            },
            "requirements": [["two_birds"]]
        });
        let def = parse_advancement("test/two_birds", &json).expect("advancement");
        let c = &def.criteria[0];
        assert!(!c.arrow_victims_unsupported);
        assert_eq!(c.arrow_victims.len(), 2);
        assert_eq!(c.unique_entity_types, None);
        assert_eq!(
            c.fired_from_weapon,
            Some(ItemPred {
                items: vec!["minecraft:crossbow".to_owned()],
                damage: None
            })
        );
    }

    #[test]
    fn killed_by_arrow_arbalistic_parses() {
        let json = serde_json::json!({
            "criteria": {
                "arbalistic": {
                    "trigger": "minecraft:killed_by_arrow",
                    "conditions": {
                        "fired_from_weapon": {"items": "minecraft:crossbow"},
                        "unique_entity_types": 5
                    }
                }
            },
            "requirements": [["arbalistic"]]
        });
        let def = parse_advancement("test/arbalistic", &json).expect("advancement");
        let c = &def.criteria[0];
        assert_eq!(c.unique_entity_types, Some((5, 5)));
        assert!(c.arrow_victims.is_empty());
        assert!(!c.arrow_victims_unsupported);
    }

    #[test]
    fn killed_by_arrow_unknown_victim_is_unsupported() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:killed_by_arrow",
                    "conditions": {
                        "victims": [
                            {
                                "type": "minecraft:entity_properties",
                                "entity": "this",
                                "predicate": {
                                    "minecraft:components": {"minecraft:cat/variant": "minecraft:calico"}
                                }
                            }
                        ]
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/arrow_bad", &json).expect("advancement");
        assert!(def.criteria[0].arrow_victims_unsupported);
    }

    #[test]
    fn using_item_looking_at_parses_parrot() {
        let json = serde_json::json!({
            "criteria": {
                "spyglass_at_parrot": {
                    "trigger": "minecraft:using_item",
                    "conditions": {
                        "item": {"items": "minecraft:spyglass"},
                        "player": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:type_specific/player": {
                                    "looking_at": {
                                        "minecraft:entity_type": "minecraft:parrot"
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["spyglass_at_parrot"]]
        });
        let def = parse_advancement("test/spyglass", &json).expect("advancement");
        let c = &def.criteria[0];
        assert_eq!(c.trigger, "minecraft:using_item");
        assert_eq!(c.items, vec!["minecraft:spyglass".to_owned()]);
        assert!(!c.player_pred_unsupported);
        let EntityPred::Properties {
            looking_at: Some(look),
            ..
        } = c.player_pred.as_ref().expect("player predicate")
        else {
            panic!("looking_at не разобран: {:?}", c.player_pred);
        };
        match look.as_ref() {
            EntityPred::Properties { entities, .. } => {
                assert_eq!(entities, &vec!["minecraft:parrot".to_owned()]);
            }
            other => panic!("ожидался entity_properties, получено {other:?}"),
        }
    }

    #[test]
    fn using_item_with_looking_at_types_parses() {
        let json = serde_json::json!({
            "criteria": {
                "look": {
                    "trigger": "minecraft:using_item",
                    "conditions": {
                        "item": {"items": ["minecraft:bow", "minecraft:crossbow"]},
                        "player": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:type_specific/player": {
                                    "looking_at": {
                                        "minecraft:entity_type": [
                                            "minecraft:parrot",
                                            "minecraft:ghast"
                                        ],
                                        "minecraft:flags": {"is_baby": false}
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["look"]]
        });
        let def = parse_advancement("test/using_types", &json).expect("advancement");
        let c = &def.criteria[0];
        assert_eq!(
            c.items,
            vec!["minecraft:bow".to_owned(), "minecraft:crossbow".to_owned()]
        );
        assert!(!c.player_pred_unsupported);
        let EntityPred::Properties {
            looking_at: Some(look),
            ..
        } = c.player_pred.as_ref().expect("player predicate")
        else {
            panic!("looking_at не разобран: {:?}", c.player_pred);
        };
        let EntityPred::Properties { entities, baby, .. } = look.as_ref() else {
            panic!("ожидался entity_properties: {look:?}");
        };
        assert_eq!(
            entities,
            &vec!["minecraft:parrot".to_owned(), "minecraft:ghast".to_owned()]
        );
        assert_eq!(*baby, Some(false));
    }

    #[test]
    fn using_item_unknown_type_specific_is_unsupported() {
        let json = serde_json::json!({
            "criteria": {
                "c": {
                    "trigger": "minecraft:using_item",
                    "conditions": {
                        "player": {
                            "type": "minecraft:entity_properties",
                            "entity": "this",
                            "predicate": {
                                "minecraft:type_specific/player": {
                                    "gamemode": ["creative"]
                                }
                            }
                        }
                    }
                }
            },
            "requirements": [["c"]]
        });
        let def = parse_advancement("test/spyglass2", &json).expect("advancement");
        assert!(def.criteria[0].player_pred_unsupported);
    }
}
