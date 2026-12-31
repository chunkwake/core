//! `EntityPredicate` 26.3: карта «вид подпредиката → значение»
//! (`EntitySubPredicates`). Факты о сущности собираются в [`View`], связи
//! (транспорт, пассажиры, цель) спрашиваются только по требованию.

use super::{EvalError, bare, list_shape, range_holds, range_shape};
use crate::play::commands::args;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Map, Value};

/// Связь с другой сущностью.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Relation {
    Vehicle,
    Passengers,
    Target,
    /// На кого смотрит игрок (`PlayerPredicate.lookingAt`).
    Gaze,
}

/// То, что есть только у игрока.
#[derive(Default, Clone)]
pub(super) struct PlayerFacts {
    pub level: i32,
    pub food: i32,
    pub saturation: f32,
    pub gamemode: u8,
    /// Биты `Input` последнего `player_input`.
    pub input: u8,
}

/// `InputPredicate`: клавиши по порядку битов `Input`.
const KEYS: [&str; 7] = [
    "forward", "backward", "left", "right", "jump", "sneak", "sprint",
];

/// Снимок сущности `this`.
#[derive(Default, Clone)]
pub(super) struct View {
    pub uuid: u128,
    pub kind: String,
    pub pos: [f64; 3],
    pub nbt: Compound,
    /// Имя флага `EntityFlagsPredicate` → значение; чего нет — ложь.
    pub flags: Vec<&'static str>,
    /// Блоков за тик; `None` — сервер скорость не знает.
    pub motion: Option<[f64; 3]>,
    pub fall: f64,
    pub ticks: i64,
    pub team: Option<String>,
    pub tags: Vec<String>,
    /// Имена `SlotRange`: `weapon.mainhand`, `armor.head`, `hotbar.0` …
    pub slots: Vec<(String, Stack)>,
    pub player: Option<PlayerFacts>,
}

/// Мир вокруг сущности; в тестах — заглушка.
pub(super) trait World {
    /// `LocationPredicate` в точке.
    fn location(&self, at: [f64; 3], predicate: &Value) -> Result<bool, EvalError>;
    fn type_in_tag(&self, tag: &str, kind: &str) -> bool;
    fn item(&self, stack: Stack, predicate: &Value) -> Result<bool, EvalError>;
    fn related(&self, view: &View, relation: Relation) -> Vec<View>;
    fn stat(&self, view: &View, category: &str, name: &str) -> i32;
    fn has_recipe(&self, view: &View, id: &str) -> bool;
    /// Выполнены ли критерий (или всё достижение при `None`).
    fn advancement(&self, view: &View, id: &str, criterion: Option<&str>) -> bool;
}

const FLAGS: [&str; 9] = [
    "is_on_ground",
    "is_on_fire",
    "is_sneaking",
    "is_sprinting",
    "is_swimming",
    "is_flying",
    "is_baby",
    "is_in_water",
    "is_fall_flying",
];

const EQUIPMENT: [(&str, &str); 7] = [
    ("head", "armor.head"),
    ("chest", "armor.chest"),
    ("legs", "armor.legs"),
    ("feet", "armor.feet"),
    ("body", "armor.body"),
    ("mainhand", "weapon.mainhand"),
    ("offhand", "weapon.offhand"),
];

fn object(value: &Value) -> Result<&Map<String, Value>, EvalError> {
    value.as_object().ok_or(EvalError::Syntax)
}

fn unsupported(what: &str) -> EvalError {
    EvalError::Message(format!("unsupported entity property {what}"))
}

/// Форма предиката: незнакомый ключ или не тот тип значения — ошибка.
pub(super) fn check(predicate: &Value) -> Result<(), EvalError> {
    for (key, value) in object(predicate)? {
        match bare(key) {
            "type" | "entity_type" => list_shape(value)?,
            "distance" => {
                for (axis, range) in object(value)? {
                    if !matches!(axis.as_str(), "x" | "y" | "z" | "horizontal" | "absolute") {
                        return Err(unsupported(axis));
                    }
                    range_shape(range)?;
                }
            }
            "location" | "stepping_on" | "movement_affected_by" => {
                super::inspect_location(value)?;
            }
            "movement" => {
                for (part, range) in object(value)? {
                    if !matches!(
                        part.as_str(),
                        "x" | "y"
                            | "z"
                            | "speed"
                            | "horizontal_speed"
                            | "vertical_speed"
                            | "fall_distance"
                    ) {
                        return Err(unsupported(part));
                    }
                    range_shape(range)?;
                }
            }
            "effects" => {
                for effect in object(value)?.values() {
                    object(effect)?;
                }
            }
            "nbt" => {
                nbt_of(value)?;
            }
            "flags" => {
                for (flag, want) in object(value)? {
                    if !FLAGS.contains(&flag.as_str()) || !want.is_boolean() {
                        return Err(unsupported(flag));
                    }
                }
            }
            "equipment" => {
                for (slot, spec) in object(value)? {
                    if !EQUIPMENT.iter().any(|(n, _)| *n == bare(slot)) {
                        return Err(unsupported(slot));
                    }
                    if !spec.is_null() {
                        super::inspect_item(spec)?;
                    }
                }
            }
            "slots" => {
                for spec in object(value)?.values() {
                    if !spec.is_null() {
                        super::inspect_item(spec)?;
                    }
                }
            }
            "periodic_tick" => {
                value.as_i64().filter(|p| *p > 0).ok_or(EvalError::Syntax)?;
            }
            "vehicle" | "passenger" | "targeted_entity" => check(value)?,
            "team" => {
                value.as_str().ok_or(EvalError::Syntax)?;
            }
            "entity_tags" => {
                for (mode, list) in object(value)? {
                    if !matches!(mode.as_str(), "any_of" | "all_of" | "none_of") {
                        return Err(unsupported(mode));
                    }
                    list_shape(list)?;
                }
            }
            "components" => {
                for name in object(value)?.keys() {
                    if !matches!(bare(name), "custom_data" | "sheep/color") {
                        return Err(unsupported(name));
                    }
                }
            }
            "predicates" => {
                for (name, spec) in object(value)? {
                    if bare(name) != "custom_data" {
                        return Err(unsupported(name));
                    }
                    nbt_of(spec)?;
                }
            }
            "type_specific/player" => {
                for (part, v) in object(value)? {
                    match part.as_str() {
                        "level" => range_shape(v)?,
                        "food" | "recipes" | "advancements" => {
                            object(v)?;
                        }
                        "gamemode" => {}
                        "looking_at" => check(v)?,
                        "input" => {
                            for (key, want) in object(v)? {
                                if !KEYS.contains(&key.as_str()) || !want.is_boolean() {
                                    return Err(unsupported(key));
                                }
                            }
                        }
                        "stats" => {
                            v.as_array().ok_or(EvalError::Syntax)?;
                        }
                        other => return Err(unsupported(other)),
                    }
                }
            }
            "type_specific/sheep"
            | "type_specific/cube_mob"
            | "type_specific/raider"
            | "type_specific/fishing_hook"
            | "type_specific/lightning" => {
                object(value)?;
            }
            _ => return Err(unsupported(key)),
        }
    }
    Ok(())
}

pub(super) fn matches(
    world: &dyn World,
    view: &View,
    origin: [f64; 3],
    predicate: &Value,
) -> Result<bool, EvalError> {
    check(predicate)?;
    for (key, value) in object(predicate)? {
        let ok = match bare(key) {
            "type" | "entity_type" => type_is(world, view, value)?,
            "distance" => distance(origin, view.pos, object(value)?)?,
            "location" => world.location(view.pos, value)?,
            "stepping_on" => {
                view.flags.contains(&"is_on_ground")
                    && world.location([view.pos[0], view.pos[1] - 0.2, view.pos[2]], value)?
            }
            "movement_affected_by" => {
                world.location([view.pos[0], view.pos[1] - 0.500001, view.pos[2]], value)?
            }
            "movement" => movement(view, object(value)?)?,
            "effects" => effects(view, object(value)?)?,
            "nbt" => contains(
                &Tag::Compound(view.nbt.clone()),
                &Tag::Compound(nbt_of(value)?),
            ),
            "flags" => object(value)?
                .iter()
                .all(|(f, want)| want.as_bool() == Some(view.flags.contains(&f.as_str()))),
            "equipment" => {
                let mut all = true;
                for (slot, spec) in object(value)? {
                    let name = EQUIPMENT
                        .iter()
                        .find(|(n, _)| *n == bare(slot))
                        .map_or("", |(_, full)| *full);
                    all &= slot_holds(world, view, name, spec)?;
                }
                all
            }
            "slots" => {
                let mut all = true;
                for (range, spec) in object(value)? {
                    all &= slot_holds(world, view, bare(range), spec)?;
                }
                all
            }
            "periodic_tick" => value.as_i64().is_some_and(|p| view.ticks % p == 0),
            "vehicle" => any(world, view, Relation::Vehicle, origin, value)?,
            "passenger" => any(world, view, Relation::Passengers, origin, value)?,
            "targeted_entity" => any(world, view, Relation::Target, origin, value)?,
            "team" => view.team.as_deref().unwrap_or("") == value.as_str().unwrap_or(""),
            "entity_tags" => entity_tags(view, object(value)?),
            "components" => components(view, object(value)?)?,
            "predicates" => {
                let data = custom_data(view);
                let mut all = true;
                for spec in object(value)?.values() {
                    all &= contains(&data, &Tag::Compound(nbt_of(spec)?));
                }
                all
            }
            "type_specific/player" => player(world, view, origin, object(value)?)?,
            "type_specific/sheep" => {
                view.kind == "minecraft:sheep" && flag_is(view, value.get("sheared"), "Sheared")
            }
            "type_specific/cube_mob" => {
                matches!(
                    view.kind.as_str(),
                    "minecraft:slime" | "minecraft:magma_cube" | "minecraft:sulfur_cube"
                ) && match value.get("size") {
                    Some(range) => {
                        // В NBT размер хранится на единицу меньше.
                        let size = view.nbt.get("Size").and_then(Tag::as_i64).unwrap_or(0) + 1;
                        range_holds(size as f64, range)?
                    }
                    None => true,
                }
            }
            "type_specific/raider" => {
                // `RaiderPredicate`: оба поля без значения — `false`.
                let want = |key| value.get(key).and_then(Value::as_bool).unwrap_or(false);
                view.nbt.contains_key("Wave")
                    && want("is_captain") == captain(&view.nbt)
                    && want("has_raid") == view.nbt.contains_key("RaidId")
            }
            "type_specific/fishing_hook" => {
                view.kind == "minecraft:fishing_bobber"
                    && flag_is(view, value.get("in_open_water"), "OpenWater")
            }
            // Числа удара молнии сервер не хранит: подходит только пустой предикат.
            "type_specific/lightning" => {
                view.kind == "minecraft:lightning_bolt" && object(value)?.is_empty()
            }
            _ => return Err(unsupported(key)),
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `Raider.isCaptain`: глава патруля в зловещем знамени.
fn captain(nbt: &Compound) -> bool {
    let banner = nbt
        .get("equipment")
        .and_then(Tag::as_compound)
        .and_then(|e| e.get("head"))
        .is_some_and(|head| format!("{head:?}").contains("block.minecraft.ominous_banner"));
    banner && matches!(nbt.get("PatrolLeader"), Some(Tag::Byte(v)) if *v != 0)
}

fn flag_is(view: &View, want: Option<&Value>, key: &str) -> bool {
    want.and_then(Value::as_bool).is_none_or(|want| {
        want == view
            .nbt
            .get(key)
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0)
    })
}

fn type_is(world: &dyn World, view: &View, spec: &Value) -> Result<bool, EvalError> {
    match spec {
        Value::String(token) => Ok(match token.strip_prefix('#') {
            Some(tag) => world.type_in_tag(&args::resource_name(tag), &view.kind),
            None => args::resource_name(token) == view.kind,
        }),
        Value::Array(items) => {
            for item in items {
                if type_is(world, view, item)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(EvalError::Syntax),
    }
}

fn distance(a: [f64; 3], b: [f64; 3], map: &Map<String, Value>) -> Result<bool, EvalError> {
    let d = [
        (a[0] - b[0]).abs(),
        (a[1] - b[1]).abs(),
        (a[2] - b[2]).abs(),
    ];
    for (axis, range) in map {
        let value = match axis.as_str() {
            "x" => d[0],
            "y" => d[1],
            "z" => d[2],
            "horizontal" => d[0].hypot(d[2]),
            _ => (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt(),
        };
        if !range_holds(value, range)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `MovementPredicate`: скорости в блоках за секунду.
fn movement(view: &View, map: &Map<String, Value>) -> Result<bool, EvalError> {
    let v = view.motion.map(|m| m.map(|c| c * 20.0));
    for (part, range) in map {
        let value = if part == "fall_distance" {
            view.fall
        } else {
            let Some(v) = v else {
                return Ok(false);
            };
            match part.as_str() {
                "x" => v[0],
                "y" => v[1],
                "z" => v[2],
                "horizontal_speed" => v[0].hypot(v[2]),
                "vertical_speed" => v[1].abs(),
                _ => (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(),
            }
        };
        if !range_holds(value, range)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `MobEffectsPredicate` по `active_effects`.
fn effects(view: &View, map: &Map<String, Value>) -> Result<bool, EvalError> {
    let have = view
        .nbt
        .get("active_effects")
        .and_then(Tag::as_list)
        .unwrap_or(&[]);
    for (id, want) in map {
        let name = args::resource_name(id);
        let Some(effect) = have
            .iter()
            .filter_map(Tag::as_compound)
            .find(|e| e.get("id").and_then(Tag::as_str) == Some(name.as_str()))
        else {
            return Ok(false);
        };
        let int = |k: &str, or: i64| effect.get(k).and_then(Tag::as_i64).unwrap_or(or);
        for (key, value) in object(want)? {
            let ok = match key.as_str() {
                "amplifier" => range_holds(int("amplifier", 0) as f64, value)?,
                "duration" => range_holds(int("duration", 0) as f64, value)?,
                "ambient" => value.as_bool() == Some(int("ambient", 0) != 0),
                "visible" => value.as_bool() == Some(int("show_particles", 1) != 0),
                other => return Err(unsupported(other)),
            };
            if !ok {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// `NbtPredicate`: строка SNBT или объект.
fn nbt_of(value: &Value) -> Result<Compound, EvalError> {
    let tag = match value {
        Value::String(text) => crate::play::commands::snbt::parse_value(text),
        Value::Object(_) => crate::stack_nbt::untyped_compound(value).map(Tag::Compound),
        _ => None,
    };
    match tag {
        Some(Tag::Compound(c)) => Ok(c),
        _ => Err(EvalError::Syntax),
    }
}

/// `NbtUtils.compareNbt`: ожидаемое — подмножество; в списках порядок не важен.
fn contains(have: &Tag, want: &Tag) -> bool {
    match (have, want) {
        (Tag::Compound(h), Tag::Compound(w)) => w
            .iter()
            .all(|(k, v)| h.get(k).is_some_and(|found| contains(found, v))),
        (Tag::List(h), Tag::List(w)) => {
            if w.is_empty() {
                h.is_empty()
            } else {
                w.iter().all(|v| h.iter().any(|found| contains(found, v)))
            }
        }
        _ => have == want,
    }
}

fn custom_data(view: &View) -> Tag {
    view.nbt
        .get("data")
        .cloned()
        .unwrap_or_else(|| Tag::Compound(Compound::new()))
}

fn components(view: &View, map: &Map<String, Value>) -> Result<bool, EvalError> {
    for (name, want) in map {
        let ok = match bare(name) {
            "custom_data" => {
                let want = Tag::Compound(nbt_of(want)?);
                custom_data(view) == want
            }
            _ => {
                view.kind == "minecraft:sheep" && {
                    let color = view.nbt.get("Color").and_then(Tag::as_i64).unwrap_or(0);
                    want.as_str()
                        == crate::play::commands::loot_eval::DYES
                            .get(color as usize)
                            .copied()
                }
            }
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

fn entity_tags(view: &View, map: &Map<String, Value>) -> bool {
    map.iter().all(|(mode, list)| {
        let names: Vec<&str> = match list {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let has = |n: &&str| view.tags.iter().any(|t| t == n);
        match mode.as_str() {
            "any_of" => names.iter().any(has),
            "all_of" => names.iter().all(has),
            _ => !names.iter().any(has),
        }
    })
}

/// Диапазон слотов: имя, `имя.*` или вся группа.
fn slot_holds(
    world: &dyn World,
    view: &View,
    range: &str,
    spec: &Value,
) -> Result<bool, EvalError> {
    let group = range.strip_suffix(".*");
    let stacks = view.slots.iter().filter(|(name, _)| match group {
        Some(group) => name
            .strip_prefix(group)
            .is_some_and(|rest| rest.starts_with('.')),
        None => name == range,
    });
    if spec.is_null() {
        return Ok(stacks.count() == 0);
    }
    for &(_, stack) in stacks {
        if world.item(stack, spec)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn any(
    world: &dyn World,
    view: &View,
    relation: Relation,
    origin: [f64; 3],
    predicate: &Value,
) -> Result<bool, EvalError> {
    for other in world.related(view, relation) {
        if matches(world, &other, origin, predicate)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn player(
    world: &dyn World,
    view: &View,
    origin: [f64; 3],
    map: &Map<String, Value>,
) -> Result<bool, EvalError> {
    let Some(facts) = &view.player else {
        return Ok(false);
    };
    const MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
    for (part, value) in map {
        let ok = match part.as_str() {
            "level" => range_holds(f64::from(facts.level), value)?,
            "food" => {
                let mut all = true;
                for (key, range) in object(value)? {
                    all &= match key.as_str() {
                        "level" => range_holds(f64::from(facts.food), range)?,
                        "saturation" => range_holds(f64::from(facts.saturation), range)?,
                        other => return Err(unsupported(other)),
                    };
                }
                all
            }
            "gamemode" => {
                let mode = MODES.get(usize::from(facts.gamemode)).copied();
                match value {
                    Value::String(s) => Some(s.as_str()) == mode,
                    Value::Array(a) => a.iter().any(|s| s.as_str() == mode),
                    _ => return Err(EvalError::Syntax),
                }
            }
            "stats" => {
                let mut all = true;
                for entry in value.as_array().ok_or(EvalError::Syntax)? {
                    let text = |k: &str| {
                        entry
                            .get(k)
                            .and_then(Value::as_str)
                            .map(args::resource_name)
                    };
                    let category = text("type").unwrap_or_else(|| "minecraft:custom".into());
                    let name = text("stat").ok_or(EvalError::Syntax)?;
                    let range = entry.get("value").ok_or(EvalError::Syntax)?;
                    all &= range_holds(f64::from(world.stat(view, &category, &name)), range)?;
                }
                all
            }
            "looking_at" => any(world, view, Relation::Gaze, origin, value)?,
            "input" => object(value)?.iter().all(|(key, want)| {
                let bit = KEYS.iter().position(|k| k == key);
                want.as_bool() == bit.map(|b| facts.input >> b & 1 != 0)
            }),
            "recipes" => object(value)?.iter().all(|(id, want)| {
                want.as_bool() == Some(world.has_recipe(view, &args::resource_name(id)))
            }),
            "advancements" => object(value)?.iter().all(|(id, want)| {
                let id = args::resource_name(id);
                match want {
                    Value::Object(criteria) => criteria.iter().all(|(name, done)| {
                        done.as_bool() == Some(world.advancement(view, &id, Some(name)))
                    }),
                    _ => want.as_bool() == Some(world.advancement(view, &id, None)),
                }
            }),
            other => return Err(unsupported(other)),
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}
