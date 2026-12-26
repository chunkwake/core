//! Предикаты и провайдеры чисел для команд.
//!
//! Контекст — как у ванильного `LootContextParamSets.COMMAND`: позиция
//! выполнения, игрок-исполнитель (рука, счёт, имя), время, погода, блок и
//! биом в этой точке. Убитого моба, источника урона и взрыва нет, поэтому
//! `killed_by_player` и `damage_source_properties` ложны, а
//! `survives_explosion` истинен. Свойства моба не читаются.

use super::Context;
use super::args;
use super::dispatch::Source;
use crate::enchanting::JavaRandom;
use crate::play::PlayPlan;
use crate::stack_nbt::tag_to_json;
use chunkwake_protocol::components;
use chunkwake_protocol::inventory::Stack;
use serde_json::Value;
use std::path::{Path, PathBuf};

mod entity;
#[cfg(test)]
mod tests_entity;
mod world;

/// `DyeColor` по номеру.
const DYES: [&str; 16] = [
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

const MAX_DEPTH: u32 = 8;

/// Почему предикат или провайдер не посчитан.
#[derive(Debug)]
pub(super) enum EvalError {
    /// Нет файла `predicate/`.
    Unknown(String),
    /// Сломанный SNBT или не хватает поля.
    Syntax,
    /// Условие или провайдер, которые команда не считает.
    Message(String),
}

/// Мир, точка и рука исполнителя для одного ролла.
pub(super) struct Scene<'a> {
    pub plan: Option<&'a PlayPlan>,
    pub pos: [f64; 3],
    /// Имя игрока-исполнителя. У консоли и моба счёта нет.
    pub name: Option<String>,
    pub tool: Option<Stack>,
    pub offhand: Option<Stack>,
    pub rng: JavaRandom,
    /// В контексте есть параметр `block_entity`. У `/item` его нет.
    pub block_entity_param: bool,
    /// NBT блок-сущности в этом параметре. `None` — блока-сущности нет.
    pub block_nbt: Option<chunkwake_world::nbt::Compound>,
    /// В контексте есть параметр `block_state`. У `/item` его нет.
    pub block_state_param: bool,
    /// Состояние блока в этом параметре.
    pub block_state: Option<u32>,
    /// Сущность `this`; `None` — в контексте её нет.
    pub this: Option<uuid::Uuid>,
}

#[cfg(test)]
impl Scene<'static> {
    /// Без мира: константы, `uniform` и `random_chance` в юнит-тестах.
    pub(super) fn bare() -> Self {
        Self {
            plan: None,
            pos: [0.0; 3],
            name: None,
            tool: None,
            offhand: None,
            rng: JavaRandom::new(1),
            block_entity_param: false,
            block_nbt: None,
            block_state_param: false,
            block_state: None,
            this: None,
        }
    }
}

impl<'a> Scene<'a> {
    /// Контекст вложенной команды: точка — `execute`, иначе игрок или спавн.
    pub(super) fn command(ctx: &'a Context<'a>, source: &Source) -> Self {
        let pos = ctx
            .origin
            .map(|origin| origin.0)
            .or_else(|| {
                source
                    .uuid
                    .and_then(|uuid| ctx.pose(uuid).map(|pose| pose.0))
            })
            .unwrap_or_else(|| ctx.spawn());
        Self::at(ctx, source, pos)
    }

    /// Точка цепочки `/execute`, ещё не записанная в `Context`.
    pub(super) fn at(ctx: &'a Context<'a>, source: &Source, pos: [f64; 3]) -> Self {
        let player = source.uuid.filter(|uuid| {
            ctx.plan
                .command_target(*uuid)
                .is_some_and(|target| target.game_mode.is_some())
        });
        let (name, tool, offhand) = if let Some(uuid) = player {
            let main = ctx.plan.held_window(uuid).unwrap_or(36);
            (
                Some(source.name.clone()),
                stack_in(ctx.plan, uuid, main),
                stack_in(ctx.plan, uuid, crate::survival::OFFHAND),
            )
        } else {
            (None, None, None)
        };
        Self {
            plan: Some(ctx.plan),
            pos,
            name,
            tool,
            offhand,
            rng: JavaRandom::new(rand::random()),
            block_entity_param: false,
            block_nbt: None,
            block_state_param: false,
            block_state: None,
            this: source.uuid,
        }
    }

    /// Слом блока: параметры `block_state` и `block_entity` есть всегда.
    /// Нет блок-сущности — `nbt` пустой, и копирование имени ничего не делает.
    pub(super) fn for_block(
        plan: &'a PlayPlan,
        state: Option<u32>,
        nbt: Option<chunkwake_world::nbt::Compound>,
    ) -> Self {
        Self {
            plan: Some(plan),
            pos: [0.0; 3],
            name: None,
            tool: None,
            offhand: None,
            rng: JavaRandom::new(rand::random()),
            block_entity_param: true,
            block_nbt: nbt,
            block_state_param: true,
            block_state: state,
            this: None,
        }
    }
}

fn stack_in(plan: &PlayPlan, uuid: uuid::Uuid, window: usize) -> Option<Stack> {
    plan.player_windows(uuid, &[window])
        .into_iter()
        .flatten()
        .next()
}

/// `{snbt}`, список или id из `data/<namespace>/predicate/<path>.json`.
pub(super) fn load(token: &str, roots: &[PathBuf]) -> Result<Value, EvalError> {
    let token = token.trim();
    if token.starts_with('{') || token.starts_with('[') {
        let tag = super::snbt::parse_value(token).ok_or(EvalError::Syntax)?;
        let value = tag_to_json(&tag);
        if value.is_array() || value.is_object() {
            Ok(value)
        } else {
            Err(EvalError::Syntax)
        }
    } else {
        load_id(token, roots)
    }
}

/// Предикат истинен на этом контексте.
pub(super) fn test(
    scene: &mut Scene<'_>,
    value: &Value,
    roots: &[PathBuf],
) -> Result<bool, EvalError> {
    eval(scene, value, roots, 0)
}

/// Форма предиката известна и файлы на месте. Мир не читается.
pub(super) fn check(value: &Value, roots: &[PathBuf]) -> Result<(), EvalError> {
    inspect(value, roots, 0)
}

/// Провайдер числа. `linear` без чар считает уровень 0.
pub(super) fn number(scene: &mut Scene<'_>, value: &Value) -> Result<f64, EvalError> {
    roll(scene, value, 0)
}

/// Форма провайдера, без ролла.
/// `ContextIntProvider.getInt`: `uniform` равномерен по целым с обоими краями,
/// остальное округляется.
pub(super) fn int(scene: &mut Scene<'_>, value: &Value) -> Result<i32, EvalError> {
    if bare(kind(value)) == "uniform" {
        let min = int(scene, field(value, "min")?)?;
        let max = int(scene, field(value, "max")?)?;
        let span = i64::from(max) - i64::from(min) + 1;
        return match i32::try_from(span) {
            Ok(span) if span > 0 => Ok(min + scene.rng.below(span)),
            _ if span <= 0 => Ok(min),
            _ => Err(EvalError::Message("uniform range is too wide".into())),
        };
    }
    let number = number(scene, value)?.round();
    if number < f64::from(i32::MIN) || number > f64::from(i32::MAX) {
        return Err(EvalError::Message("count is out of range".into()));
    }
    Ok(number as i32)
}

/// `location_check` вне команды: условие против места `at`.
pub(in crate::play) fn location_holds(plan: &PlayPlan, at: [i32; 3], condition: &Value) -> bool {
    let Ok([dx, dy, dz]) = offsets(condition) else {
        return false;
    };
    let at = [at[0] + dx, at[1] + dy, at[2] + dz];
    condition
        .get("predicate")
        .is_some_and(|p| location_at(plan, at, p).unwrap_or(false))
}

pub(super) fn check_number(value: &Value) -> Result<(), EvalError> {
    inspect_number(value, 0)
}

/// Уровень чар в главной руке исполнителя. Нет руки — 0.
pub(super) fn tool_level(scene: &Scene<'_>, enchantment: &str) -> Result<i32, EvalError> {
    let name = args::resource_name(enchantment);
    let Some(plan) = scene.plan else {
        return Ok(0);
    };
    let Some(def) = plan
        .survival
        .enchanting
        .defs
        .iter()
        .find(|def| def.name == name)
    else {
        return Err(EvalError::Message(format!("unknown enchantment {name}")));
    };
    let Some(tool) = scene.tool else {
        return Ok(0);
    };
    Ok(level_of(&components::get(tool.extra).enchantments, def.id))
}

/// Форма предиката предмета, без сверки со стопкой.
pub(super) fn check_item(predicate: &Value) -> Result<(), EvalError> {
    inspect_item(predicate)
}

/// Предмет подходит под предикат предмета (`items`, чары, число).
pub(super) fn item_ok(
    scene: &Scene<'_>,
    stack: Stack,
    predicate: &Value,
) -> Result<bool, EvalError> {
    let map = predicate.as_object().ok_or(EvalError::Syntax)?;
    for key in map.keys() {
        if !matches!(key.as_str(), "items" | "count" | "predicates") {
            return Err(EvalError::Message(format!(
                "unsupported item predicate {key}"
            )));
        }
    }
    if let Some(items) = map.get("items")
        && !item_listed(scene, items, &item_name(scene, stack.item))?
    {
        return Ok(false);
    }
    if let Some(count) = map.get("count")
        && !range_holds(f64::from(stack.count), count)?
    {
        return Ok(false);
    }
    if let Some(predicates) = map.get("predicates") {
        let predicates = predicates.as_object().ok_or(EvalError::Syntax)?;
        for (key, value) in predicates {
            if bare(key) != "enchantments" {
                return Err(EvalError::Message(format!(
                    "unsupported item predicate {key}"
                )));
            }
            if !enchantments_ok(scene, stack, value)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn eval(
    scene: &mut Scene<'_>,
    value: &Value,
    roots: &[PathBuf],
    depth: u32,
) -> Result<bool, EvalError> {
    if depth > MAX_DEPTH {
        return Err(EvalError::Message("predicate is nested too deeply".into()));
    }
    match value {
        Value::String(id) => {
            let loaded = load_id(id, roots)?;
            eval(scene, &loaded, roots, depth + 1)
        }
        Value::Array(terms) => {
            for term in terms {
                if !eval(scene, term, roots, depth + 1)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::Object(_) => eval_object(scene, value, roots, depth),
        _ => Err(EvalError::Syntax),
    }
}

fn eval_object(
    scene: &mut Scene<'_>,
    value: &Value,
    roots: &[PathBuf],
    depth: u32,
) -> Result<bool, EvalError> {
    only_keys(
        value,
        &[
            "chance",
            "value",
            "period",
            "raining",
            "thundering",
            "terms",
            "term",
            "name",
            "predicate",
            "offsetX",
            "offsetY",
            "offsetZ",
            "blocks",
            "state",
            "entity",
            "scores",
            "unenchanted_chance",
            "enchanted_chance",
            "enchantment",
            "chances",
            "active",
            "attribute",
            "test",
        ],
    )?;
    match bare(kind(value)) {
        "all_of" => {
            for term in terms(value)? {
                if !eval(scene, term, roots, depth + 1)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        "any_of" => {
            let terms = terms(value)?;
            if terms.is_empty() {
                return Ok(false);
            }
            for term in terms {
                if eval(scene, term, roots, depth + 1)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        "inverted" => {
            let term = field(value, "term")?;
            Ok(!eval(scene, term, roots, depth + 1)?)
        }
        "reference" => {
            let name = field(value, "name")?.as_str().ok_or(EvalError::Syntax)?;
            let loaded = load_id(name, roots)?;
            eval(scene, &loaded, roots, depth + 1)
        }
        "random_chance" => {
            let chance = roll(scene, field(value, "chance")?, depth + 1)?;
            Ok(f64::from(scene.rng.next_float()) < chance)
        }
        "time_check" => {
            let Some(plan) = scene.plan else {
                return Ok(false);
            };
            let mut time = plan.day_time() as f64;
            if let Some(period) = value.get("period") {
                let period = finite(period)?;
                if period <= 0.0 {
                    return Ok(false);
                }
                time %= period;
                if time < 0.0 {
                    time += period;
                }
            }
            range_holds(time, field(value, "value")?)
        }
        "weather_check" => {
            let Some(plan) = scene.plan else {
                return Ok(false);
            };
            let weather = plan.vars.weather();
            if let Some(flag) = bool_field(value, "raining")?
                && weather.rain != flag
            {
                return Ok(false);
            }
            if let Some(flag) = bool_field(value, "thundering")?
                && weather.thunder != flag
            {
                return Ok(false);
            }
            Ok(true)
        }
        "location_check" => location_ok(scene, value),
        "match_block" => block_ok(scene, value, offsets(value)?),
        "match_tool" => match scene.tool {
            Some(tool) => item_ok(scene, tool, field(value, "predicate")?),
            None => Ok(false),
        },
        // Нападавшего в контексте команды нет: уровень чар 0.
        "random_chance_with_enchanted_bonus" => {
            let chance = roll(scene, field(value, "unenchanted_chance")?, depth + 1)?;
            Ok(f64::from(scene.rng.next_float()) < chance)
        }
        "table_bonus" => {
            let chances = field(value, "chances")?
                .as_array()
                .ok_or(EvalError::Syntax)?;
            let name = field(value, "enchantment")?
                .as_str()
                .ok_or(EvalError::Syntax)?;
            let level = tool_level(scene, name)?.max(0) as usize;
            let chance = chances
                .get(level.min(chances.len().saturating_sub(1)))
                .and_then(Value::as_f64)
                .ok_or(EvalError::Syntax)?;
            Ok(f64::from(scene.rng.next_float()) < chance)
        }
        // Параметр `enchantment_active` есть только у эффектов чар.
        "enchantment_active_check" => Ok(false),
        "int_value_check" | "float_value_check" => {
            let mut got = roll(scene, field(value, "value")?, depth + 1)?;
            if bare(kind(value)) == "int_value_check" {
                got = got.round();
            }
            range_holds(got, field(value, "test")?)
        }
        "entity_scores" => scores_ok(scene, value),
        "entity_properties" => entity_ok(scene, value),
        "killed_by_player" | "damage_source_properties" => Ok(false),
        "survives_explosion" => Ok(true),
        other => Err(EvalError::Message(unknown_predicate(other))),
    }
}

fn inspect(value: &Value, roots: &[PathBuf], depth: u32) -> Result<(), EvalError> {
    if depth > MAX_DEPTH {
        return Err(EvalError::Message("predicate is nested too deeply".into()));
    }
    match value {
        Value::String(id) => {
            let loaded = load_id(id, roots)?;
            inspect(&loaded, roots, depth + 1)
        }
        Value::Array(terms) => {
            for term in terms {
                inspect(term, roots, depth + 1)?;
            }
            Ok(())
        }
        Value::Object(_) => inspect_object(value, roots, depth),
        _ => Err(EvalError::Syntax),
    }
}

fn inspect_object(value: &Value, roots: &[PathBuf], depth: u32) -> Result<(), EvalError> {
    only_keys(
        value,
        &[
            "chance",
            "value",
            "period",
            "raining",
            "thundering",
            "terms",
            "term",
            "name",
            "predicate",
            "offsetX",
            "offsetY",
            "offsetZ",
            "blocks",
            "state",
            "entity",
            "scores",
            "unenchanted_chance",
            "enchanted_chance",
            "enchantment",
            "chances",
            "active",
            "attribute",
            "test",
        ],
    )?;
    match bare(kind(value)) {
        "all_of" | "any_of" => {
            for term in terms(value)? {
                inspect(term, roots, depth + 1)?;
            }
            Ok(())
        }
        "inverted" => inspect(field(value, "term")?, roots, depth + 1),
        "reference" => {
            let name = field(value, "name")?.as_str().ok_or(EvalError::Syntax)?;
            let loaded = load_id(name, roots)?;
            inspect(&loaded, roots, depth + 1)
        }
        "random_chance" => inspect_number(field(value, "chance")?, depth + 1),
        "time_check" => {
            range_shape(field(value, "value")?)?;
            if let Some(period) = value.get("period") {
                finite(period)?;
            }
            Ok(())
        }
        "weather_check" => {
            bool_field(value, "raining")?;
            bool_field(value, "thundering")?;
            Ok(())
        }
        "location_check" => {
            offsets(value)?;
            inspect_location(field(value, "predicate")?)
        }
        "match_block" => {
            offsets(value)?;
            field(value, "blocks")?;
            if let Some(state) = value.get("state") {
                state.as_object().ok_or(EvalError::Syntax)?;
            }
            Ok(())
        }
        "match_tool" => inspect_item(field(value, "predicate")?),
        "random_chance_with_enchanted_bonus" => {
            inspect_number(field(value, "unenchanted_chance")?, depth + 1)?;
            field(value, "enchanted_chance")?;
            field(value, "enchantment")?;
            Ok(())
        }
        "table_bonus" => {
            field(value, "enchantment")?;
            field(value, "chances")?
                .as_array()
                .ok_or(EvalError::Syntax)?;
            Ok(())
        }
        "enchantment_active_check" => {
            bool_field(value, "active")?;
            Ok(())
        }
        "int_value_check" | "float_value_check" => {
            inspect_number(field(value, "value")?, depth + 1)?;
            range_shape(field(value, "test")?)
        }
        "entity_scores" => {
            entity_param(value)?;
            field(value, "scores")?
                .as_object()
                .ok_or(EvalError::Syntax)?;
            Ok(())
        }
        "entity_properties" => {
            entity_param(value)?;
            inspect_entity(field(value, "predicate")?)
        }
        "killed_by_player" | "damage_source_properties" | "survives_explosion" => Ok(()),
        other => Err(EvalError::Message(unknown_predicate(other))),
    }
}

fn location_ok(scene: &Scene<'_>, value: &Value) -> Result<bool, EvalError> {
    let Some(plan) = scene.plan else {
        return Ok(false);
    };
    let at = moved(scene.pos, offsets(value)?);
    location_at(plan, at, field(value, "predicate")?)
}

fn location_at(plan: &PlayPlan, at: [i32; 3], predicate: &Value) -> Result<bool, EvalError> {
    inspect_location(predicate)?;
    let map = predicate.as_object().ok_or(EvalError::Syntax)?;
    if let Some(biomes) = map.get("biomes") {
        let Some(name) = plan.biome_name_at(at) else {
            return Ok(false);
        };
        if !biome_listed(biomes, &name)? {
            return Ok(false);
        }
    }
    if let Some(dimension) = map.get("dimension") {
        let want = dimension.as_str().ok_or(EvalError::Syntax)?;
        if args::resource_name(want) != plan.active_dimension().key() {
            return Ok(false);
        }
    }
    if let Some(block) = map.get("block")
        && !block_spec(plan, at, block)?
    {
        return Ok(false);
    }
    for key in ["smokey", "can_see_sky", "light", "structures", "fluid"] {
        if let Some(part) = map.get(key)
            && !world::location_extra(plan, at, key, part)?
        {
            return Ok(false);
        }
    }
    if let Some(position) = map.get("position") {
        let position = position.as_object().ok_or(EvalError::Syntax)?;
        for (index, axis) in ["x", "y", "z"].into_iter().enumerate() {
            if let Some(range) = position.get(axis)
                && !range_holds(f64::from(at[index]), range)?
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn inspect_location(predicate: &Value) -> Result<(), EvalError> {
    let map = predicate.as_object().ok_or(EvalError::Syntax)?;
    for key in map.keys() {
        if !matches!(
            key.as_str(),
            "biomes"
                | "dimension"
                | "block"
                | "position"
                | "smokey"
                | "can_see_sky"
                | "light"
                | "structures"
                | "fluid"
        ) {
            return Err(EvalError::Message(format!(
                "unsupported location check {key}"
            )));
        }
    }
    if let Some(biomes) = map.get("biomes") {
        list_shape(biomes)?;
    }
    if let Some(dimension) = map.get("dimension")
        && !dimension.is_string()
    {
        return Err(EvalError::Syntax);
    }
    if let Some(block) = map.get("block") {
        let block = block.as_object().ok_or(EvalError::Syntax)?;
        if !block.contains_key("blocks") {
            return Err(EvalError::Syntax);
        }
    }
    if let Some(position) = map.get("position") {
        let position = position.as_object().ok_or(EvalError::Syntax)?;
        for (key, range) in position {
            if !matches!(key.as_str(), "x" | "y" | "z") {
                return Err(EvalError::Message(format!(
                    "unsupported location position {key}"
                )));
            }
            range_shape(range)?;
        }
    }
    Ok(())
}

fn block_ok(scene: &Scene<'_>, value: &Value, offset: [i32; 3]) -> Result<bool, EvalError> {
    let Some(plan) = scene.plan else {
        return Ok(false);
    };
    block_spec_at(plan, moved(scene.pos, offset), value)
}

fn block_spec(plan: &PlayPlan, at: [i32; 3], spec: &Value) -> Result<bool, EvalError> {
    let blocks = spec.get("blocks").ok_or(EvalError::Syntax)?;
    block_spec_at(
        plan,
        at,
        &serde_json::json!({"blocks": blocks, "state": spec.get("state")}),
    )
}

fn block_spec_at(plan: &PlayPlan, at: [i32; 3], spec: &Value) -> Result<bool, EvalError> {
    let Some(name) = plan.block_name_at(at) else {
        return Ok(false);
    };
    if let Some(blocks) = spec.get("blocks")
        && !block_listed(plan, blocks, &name)?
    {
        return Ok(false);
    }
    if let Some(state) = spec.get("state").filter(|state| !state.is_null()) {
        let state_map = state.as_object().ok_or(EvalError::Syntax)?;
        let Some(block_state) = plan.block_state_at(at) else {
            return Ok(false);
        };
        for (key, want) in state_map {
            let want = prop_text(want).ok_or(EvalError::Syntax)?;
            if plan.survival.placement.prop(block_state, key) != Some(want.as_str()) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn scores_ok(scene: &Scene<'_>, value: &Value) -> Result<bool, EvalError> {
    if !is_this(value)? {
        return Ok(false);
    }
    let Some(plan) = scene.plan else {
        return Ok(false);
    };
    // Владелец счёта: имя игрока, у остальных — UUID.
    let Some(name) = scene
        .name
        .clone()
        .or_else(|| scene.this.map(|u| u.to_string()))
    else {
        return Ok(false);
    };
    let scores = field(value, "scores")?
        .as_object()
        .ok_or(EvalError::Syntax)?;
    for (objective, range) in scores {
        let Some(score) = plan.score(&name, objective) else {
            return Ok(false);
        };
        if !range_holds(f64::from(score), range)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn entity_ok(scene: &Scene<'_>, value: &Value) -> Result<bool, EvalError> {
    let predicate = field(value, "predicate")?;
    entity::check(predicate)?;
    if !is_this(value)? {
        return Ok(false);
    }
    let Some(plan) = scene.plan else {
        return Ok(false);
    };
    let Some(view) = scene.this.and_then(|uuid| plan.predicate_view(uuid)) else {
        return Ok(false);
    };
    entity::matches(&world::Server { scene, plan }, &view, scene.pos, predicate)
}

fn inspect_entity(predicate: &Value) -> Result<(), EvalError> {
    entity::check(predicate)
}

fn is_this(value: &Value) -> Result<bool, EvalError> {
    match value.get("entity") {
        None => Ok(true),
        Some(Value::String(text)) => Ok(text == "this"),
        Some(_) => Err(EvalError::Syntax),
    }
}

fn entity_param(value: &Value) -> Result<(), EvalError> {
    match value.get("entity") {
        None | Some(Value::String(_)) => Ok(()),
        Some(_) => Err(EvalError::Syntax),
    }
}

fn inspect_item(predicate: &Value) -> Result<(), EvalError> {
    let map = predicate.as_object().ok_or(EvalError::Syntax)?;
    for key in map.keys() {
        if !matches!(key.as_str(), "items" | "count" | "predicates") {
            return Err(EvalError::Message(format!(
                "unsupported item predicate {key}"
            )));
        }
    }
    if let Some(items) = map.get("items") {
        list_shape(items)?;
    }
    if let Some(count) = map.get("count") {
        range_shape(count)?;
    }
    if let Some(predicates) = map.get("predicates") {
        let predicates = predicates.as_object().ok_or(EvalError::Syntax)?;
        for (key, value) in predicates {
            if bare(key) != "enchantments" {
                return Err(EvalError::Message(format!(
                    "unsupported item predicate {key}"
                )));
            }
            enchantment_shape(value)?;
        }
    }
    Ok(())
}

fn enchantment_shape(value: &Value) -> Result<(), EvalError> {
    let entries = match value {
        Value::Array(entries) => entries.as_slice(),
        Value::Object(_) => std::slice::from_ref(value),
        _ => return Err(EvalError::Syntax),
    };
    for entry in entries {
        let entry = entry.as_object().ok_or(EvalError::Syntax)?;
        let listed = entry
            .get("enchantments")
            .or_else(|| entry.get("enchantment"))
            .ok_or(EvalError::Syntax)?;
        list_shape(listed)?;
        if let Some(levels) = entry.get("levels") {
            range_shape(levels)?;
        }
    }
    Ok(())
}

fn enchantments_ok(scene: &Scene<'_>, stack: Stack, value: &Value) -> Result<bool, EvalError> {
    let entries = match value {
        Value::Array(entries) => entries.as_slice(),
        Value::Object(_) => std::slice::from_ref(value),
        _ => return Err(EvalError::Syntax),
    };
    let have = enchant_list(scene, stack);
    for entry in entries {
        let entry = entry.as_object().ok_or(EvalError::Syntax)?;
        let listed = entry
            .get("enchantments")
            .or_else(|| entry.get("enchantment"))
            .ok_or(EvalError::Syntax)?;
        let levels = entry.get("levels");
        let mut matched = false;
        for (id, level) in &have {
            if !enchantment_listed(listed, *id)? {
                continue;
            }
            if let Some(levels) = levels
                && !range_holds(f64::from(*level), levels)?
            {
                continue;
            }
            matched = true;
            break;
        }
        if !matched {
            return Ok(false);
        }
    }
    Ok(true)
}

fn enchant_list(scene: &Scene<'_>, stack: Stack) -> Vec<(i32, i32)> {
    let extra = components::get(stack.extra);
    let name = scene
        .plan
        .map(|plan| plan.item_name_of(stack.item))
        .unwrap_or("");
    if name == "minecraft:book" || name == "minecraft:enchanted_book" {
        extra.stored.clone()
    } else {
        extra.enchantments.clone()
    }
}

fn enchantment_listed(value: &Value, id: i32) -> Result<bool, EvalError> {
    match value {
        Value::String(token) if token.starts_with('#') => {
            Err(EvalError::Message("unsupported enchantment tag".into()))
        }
        Value::String(token) => {
            let name = args::resource_name(token);
            Ok(components::enchantment_id(&name) == Some(id))
        }
        Value::Array(items) => {
            for item in items {
                if enchantment_listed(item, id)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(EvalError::Syntax),
    }
}

fn item_listed(scene: &Scene<'_>, value: &Value, name: &str) -> Result<bool, EvalError> {
    match value {
        Value::String(token) if token.starts_with('#') => {
            let tag = args::resource_name(token.trim_start_matches('#'));
            let Some(plan) = scene.plan else {
                return Ok(false);
            };
            Ok(plan
                .survival
                .item_tags
                .get(&tag)
                .is_some_and(|set| set.contains(name)))
        }
        Value::String(token) => Ok(args::resource_name(token) == name),
        Value::Array(items) => {
            for item in items {
                if item_listed(scene, item, name)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(EvalError::Syntax),
    }
}

fn item_name(scene: &Scene<'_>, id: i32) -> String {
    scene
        .plan
        .map(|plan| plan.item_name_of(id).to_owned())
        .unwrap_or_default()
}

fn block_listed(plan: &PlayPlan, value: &Value, name: &str) -> Result<bool, EvalError> {
    match value {
        Value::String(token) if token.starts_with('#') => {
            let tag = args::resource_name(token.trim_start_matches('#'));
            Ok(plan
                .survival
                .block_tags
                .get(&tag)
                .is_some_and(|set| set.contains(name)))
        }
        Value::String(token) => Ok(args::resource_name(token) == name),
        Value::Array(items) => {
            for item in items {
                if block_listed(plan, item, name)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(EvalError::Syntax),
    }
}

fn biome_listed(value: &Value, name: &str) -> Result<bool, EvalError> {
    match value {
        Value::String(token) if token.starts_with('#') => {
            Err(EvalError::Message("unsupported biome tag".into()))
        }
        Value::String(token) => Ok(args::resource_name(token) == name),
        Value::Array(items) => {
            for item in items {
                if biome_listed(item, name)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(EvalError::Syntax),
    }
}

fn list_shape(value: &Value) -> Result<(), EvalError> {
    match value {
        Value::String(token) if token.starts_with('#') => Ok(()),
        Value::String(_) => Ok(()),
        Value::Array(items) => {
            for item in items {
                list_shape(item)?;
            }
            Ok(())
        }
        _ => Err(EvalError::Syntax),
    }
}

fn roll(scene: &mut Scene<'_>, value: &Value, depth: u32) -> Result<f64, EvalError> {
    if depth > MAX_DEPTH {
        return Err(EvalError::Message(
            "number provider is nested too deeply".into(),
        ));
    }
    match value {
        Value::Number(number) => number
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or(EvalError::Syntax),
        Value::Object(_) => match bare(kind(value)) {
            "constant" => roll(scene, field(value, "value")?, depth + 1),
            "uniform" => {
                let min = roll(scene, field(value, "min")?, depth + 1)?;
                let max = roll(scene, field(value, "max")?, depth + 1)?;
                let (min, max) = if min <= max { (min, max) } else { (max, min) };
                Ok(min + f64::from(scene.rng.next_float()) * (max - min))
            }
            "binomial" => {
                let n = roll(scene, field(value, "n")?, depth + 1)?.floor();
                let p = roll(scene, field(value, "p")?, depth + 1)?;
                if !(0.0..4096.0).contains(&n) {
                    return Err(EvalError::Message("binomial n is out of range".into()));
                }
                let mut count = 0.0;
                for _ in 0..n as i32 {
                    if f64::from(scene.rng.next_float()) < p {
                        count += 1.0;
                    }
                }
                Ok(count)
            }
            "linear" => {
                let level = match value.get("enchantment").and_then(Value::as_str) {
                    Some(name) => tool_level(scene, name)?,
                    None => 0,
                };
                let base = roll(scene, field(value, "base")?, depth + 1)?;
                let per = roll(scene, field(value, "per_level_above_first")?, depth + 1)?;
                Ok(base + per * f64::from(level - 1))
            }
            "score" => score_number(scene, value),
            "" => Err(EvalError::Syntax),
            other => Err(EvalError::Message(format!(
                "unsupported number provider {other}"
            ))),
        },
        _ => Err(EvalError::Syntax),
    }
}

fn inspect_number(value: &Value, depth: u32) -> Result<(), EvalError> {
    if depth > MAX_DEPTH {
        return Err(EvalError::Message(
            "number provider is nested too deeply".into(),
        ));
    }
    match value {
        Value::Number(number) if number.as_f64().is_some_and(|n| n.is_finite()) => Ok(()),
        Value::Number(_) => Err(EvalError::Syntax),
        Value::Object(_) => match bare(kind(value)) {
            "constant" => inspect_number(field(value, "value")?, depth + 1),
            "uniform" => {
                inspect_number(field(value, "min")?, depth + 1)?;
                inspect_number(field(value, "max")?, depth + 1)
            }
            "binomial" => {
                inspect_number(field(value, "n")?, depth + 1)?;
                inspect_number(field(value, "p")?, depth + 1)
            }
            "linear" => {
                if let Some(name) = value.get("enchantment")
                    && !name.is_string()
                {
                    return Err(EvalError::Syntax);
                }
                inspect_number(field(value, "base")?, depth + 1)?;
                inspect_number(field(value, "per_level_above_first")?, depth + 1)
            }
            "score" => {
                field(value, "score")?.as_str().ok_or(EvalError::Syntax)?;
                score_target(value)?;
                if let Some(scale) = value.get("scale") {
                    finite(scale)?;
                }
                Ok(())
            }
            "" => Err(EvalError::Syntax),
            other => Err(EvalError::Message(format!(
                "unsupported number provider {other}"
            ))),
        },
        _ => Err(EvalError::Syntax),
    }
}

fn score_number(scene: &Scene<'_>, value: &Value) -> Result<f64, EvalError> {
    let target = score_target(value)?;
    if target != "this" {
        return Err(EvalError::Message(format!(
            "unsupported score target {target}"
        )));
    }
    let objective = field(value, "score")?.as_str().ok_or(EvalError::Syntax)?;
    let scale = match value.get("scale") {
        Some(scale) => finite(scale)?,
        None => 1.0,
    };
    let Some(plan) = scene.plan else {
        return Ok(0.0);
    };
    let Some(name) = scene.name.as_deref() else {
        return Ok(0.0);
    };
    let score = plan.score(name, objective).unwrap_or(0);
    Ok(f64::from(score) * scale)
}

fn score_target(value: &Value) -> Result<&str, EvalError> {
    match value.get("target") {
        None => Ok("this"),
        Some(Value::String(text)) => Ok(text),
        Some(Value::Object(map)) => map
            .get("target")
            .or_else(|| map.get("name"))
            .and_then(Value::as_str)
            .ok_or(EvalError::Syntax),
        _ => Err(EvalError::Syntax),
    }
}

fn load_id(raw_id: &str, roots: &[PathBuf]) -> Result<Value, EvalError> {
    let id = args::resource_name(raw_id);
    let Some((namespace, path)) = id.split_once(':') else {
        return Err(EvalError::Message(format!("invalid id '{id}'")));
    };
    if !part_ok(namespace, false) || !part_ok(path, true) {
        return Err(EvalError::Message(format!("invalid id '{id}'")));
    }
    let relative = Path::new("data")
        .join(namespace)
        .join("predicate")
        .join(format!("{path}.json"));
    for root in roots {
        let file = root.join(&relative);
        if !file.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|_| EvalError::Message(format!("could not read predicate '{id}'")))?;
        return serde_json::from_str(&text)
            .map_err(|_| EvalError::Message(format!("invalid predicate '{id}'")));
    }
    Err(EvalError::Unknown(id))
}

fn part_ok(part: &str, slash: bool) -> bool {
    if part.is_empty()
        || part
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return false;
    }
    part.chars().all(|c| {
        c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || c == '_'
            || c == '-'
            || c == '.'
            || (slash && c == '/')
    })
}

fn moved(pos: [f64; 3], offset: [i32; 3]) -> [i32; 3] {
    [
        pos[0].floor() as i32 + offset[0],
        pos[1].floor() as i32 + offset[1],
        pos[2].floor() as i32 + offset[2],
    ]
}

fn offsets(value: &Value) -> Result<[i32; 3], EvalError> {
    Ok([
        offset(value, "offsetX")?,
        offset(value, "offsetY")?,
        offset(value, "offsetZ")?,
    ])
}

fn offset(value: &Value, key: &str) -> Result<i32, EvalError> {
    match value.get(key) {
        None => Ok(0),
        Some(number) => number
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or(EvalError::Syntax),
    }
}

fn range_holds(value: f64, spec: &Value) -> Result<bool, EvalError> {
    match spec {
        Value::Number(_) => Ok(value == finite(spec)?),
        Value::Object(map) => {
            if map.keys().any(|key| key != "min" && key != "max") {
                return Err(EvalError::Syntax);
            }
            let min = match map.get("min") {
                Some(bound) => Some(finite(bound)?),
                None => None,
            };
            let max = match map.get("max") {
                Some(bound) => Some(finite(bound)?),
                None => None,
            };
            Ok(min.is_none_or(|min| value >= min) && max.is_none_or(|max| value <= max))
        }
        _ => Err(EvalError::Syntax),
    }
}

fn range_shape(spec: &Value) -> Result<(), EvalError> {
    match spec {
        Value::Number(_) => {
            finite(spec)?;
            Ok(())
        }
        Value::Object(map) => {
            if map.keys().any(|key| key != "min" && key != "max") {
                return Err(EvalError::Syntax);
            }
            if let Some(bound) = map.get("min") {
                finite(bound)?;
            }
            if let Some(bound) = map.get("max") {
                finite(bound)?;
            }
            Ok(())
        }
        _ => Err(EvalError::Syntax),
    }
}

fn finite(value: &Value) -> Result<f64, EvalError> {
    value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or(EvalError::Syntax)
}

fn bool_field(value: &Value, key: &str) -> Result<Option<bool>, EvalError> {
    match value.get(key) {
        None => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(EvalError::Syntax),
    }
}

fn terms(value: &Value) -> Result<&Vec<Value>, EvalError> {
    field(value, "terms")?.as_array().ok_or(EvalError::Syntax)
}

fn only_keys(value: &Value, allowed: &[&str]) -> Result<(), EvalError> {
    let Some(map) = value.as_object() else {
        return Err(EvalError::Syntax);
    };
    for key in map.keys() {
        if key == "type" || key == "condition" || allowed.contains(&key.as_str()) {
            continue;
        }
        return Err(EvalError::Message(format!(
            "unsupported predicate field {key}"
        )));
    }
    Ok(())
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, EvalError> {
    value.get(key).ok_or(EvalError::Syntax)
}

fn kind(value: &Value) -> &str {
    value
        .get("type")
        .and_then(Value::as_str)
        .or_else(|| value.get("condition").and_then(Value::as_str))
        .unwrap_or("")
}

fn bare(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn unknown_predicate(name: &str) -> String {
    if name.is_empty() {
        "unsupported predicate".into()
    } else {
        format!("unsupported predicate {name}")
    }
}

fn prop_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn level_of(levels: &[(i32, i32)], id: i32) -> i32 {
    levels
        .iter()
        .find(|entry| entry.0 == id)
        .map(|entry| entry.1)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chance_bounds_do_not_roll() {
        let mut scene = Scene::bare();
        let no = json!({"type": "minecraft:random_chance", "chance": 0});
        assert!(!test(&mut scene, &no, &[]).unwrap());
        let yes = json!({"type": "minecraft:random_chance", "chance": 1});
        assert!(test(&mut scene, &yes, &[]).unwrap());
    }

    #[test]
    fn killed_by_player_is_false_and_unknown_is_refused() {
        let mut scene = Scene::bare();
        let killed = json!({"type": "minecraft:killed_by_player"});
        assert!(!test(&mut scene, &killed, &[]).unwrap());
        let error = test(&mut scene, &json!({"type": "minecraft:no_such"}), &[])
            .expect_err("неизвестное условие");
        let EvalError::Message(text) = error else {
            panic!("{error:?}");
        };
        assert!(text.contains("no_such"), "{text}");
    }

    #[test]
    fn uniform_with_equal_bounds_is_exact() {
        let mut scene = Scene::bare();
        let value = json!({"type": "minecraft:uniform", "min": 4, "max": 4});
        assert_eq!(number(&mut scene, &value).unwrap(), 4.0);
    }
}
