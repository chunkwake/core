//! Функции лута для `/item modify`.
//!
//! Модификатор — один объект, список функций или id файла
//! `data/<namespace>/item_modifier/<path>.json`. Условие (`condition` или
//! `conditions`) считается предикатом лута: ложь оставляет стопку, неизвестное
//! условие — отказ. Число — само число, `constant`, `uniform`, `binomial`,
//! `linear` или `score`.

use super::args;
use super::item::apply_component;
use super::loot_eval::{self, Scene};
use super::snbt;
use crate::play::PlayPlan;
use crate::stack_nbt::{json_to_tag, tag_to_json};
use chunkwake_protocol::components::{self, Extra};
use chunkwake_protocol::inventory::{Slot, Stack};
use chunkwake_world::nbt::Tag;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_DEPTH: u32 = 8;
const MAX_COUNT: i32 = 99;

/// Почему модификатор не применён.
#[derive(Debug)]
pub(super) enum ModifierError {
    /// Нет такого файла.
    Unknown(String),
    /// Сломанный SNBT или не хватает поля.
    Syntax,
    /// Функция, провайдер или условие, которые команда не считает.
    Message(String),
}

pub(super) fn roots(plan: &PlayPlan) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = plan.world_dir.as_deref() {
        let merged = dir.join(".chunkwake-datapack-data");
        if merged.is_dir() {
            roots.push(merged);
        }
    }
    roots.push(plan.survival.data_dir.clone());
    roots
}

/// Читает модификатор и проверяет, что все функции известны.
pub(super) fn prepare(
    token: &str,
    roots: &[PathBuf],
    ids: &HashMap<String, i32>,
) -> Result<Value, ModifierError> {
    let value = load_token(token, roots)?;
    validate(&value, ids, roots, 0)?;
    Ok(value)
}

/// Применяет уже проверенный модификатор. Пустой слот остаётся пустым.
pub(super) fn apply(
    slot: Slot,
    modifier: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
) -> Result<Slot, ModifierError> {
    let Some(stack) = slot else {
        return Ok(None);
    };
    apply_stack(stack, modifier, ids, item_name, roots, scene, 0)
}

fn apply_stack(
    stack: Stack,
    modifier: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Slot, ModifierError> {
    if depth > MAX_DEPTH {
        return Err(ModifierError::Message(
            "item modifier is nested too deeply".into(),
        ));
    }
    if let Some(list) = modifier.as_array() {
        let mut current = Some(stack);
        for function in list {
            let Some(stack) = current else {
                return Ok(None);
            };
            current = apply_stack(stack, function, ids, item_name, roots, scene, depth + 1)?;
        }
        return Ok(current);
    }
    if !conditions_pass(scene, modifier, roots)? {
        return Ok(Some(stack));
    }
    let mut stack = stack;
    match bare(type_name(modifier).as_str()) {
        "set_count" => {
            let count = number_int(scene, field(modifier, "count")?)?;
            let count = if flag(modifier, "add") {
                stack.count.saturating_add(count)
            } else {
                count
            };
            if count <= 0 {
                return Ok(None);
            }
            stack.count = count.min(MAX_COUNT);
        }
        "limit_count" => {
            let (min, max) = int_bounds(field(modifier, "limit")?)?;
            let mut count = stack.count;
            if let Some(min) = min {
                count = count.max(min);
            }
            if let Some(max) = max {
                count = count.min(max);
            }
            if count <= 0 {
                return Ok(None);
            }
            stack.count = count.min(MAX_COUNT);
        }
        "set_damage" => {
            let Some(max) = scene.plan.map(|plan| plan.item_max_damage(stack.item)) else {
                return Err(ModifierError::Message("set_damage needs a world".into()));
            };
            if max > 0 {
                let fraction = loot_eval::number(scene, field(modifier, "damage")?)
                    .map_err(lift)?
                    .clamp(0.0, 1.0);
                // `SetItemDamageFunction`: доля — оставшаяся прочность.
                let left = if flag(modifier, "add") {
                    1.0 - f64::from(stack.damage) / f64::from(max)
                } else {
                    0.0
                };
                let worn = 1.0 - (fraction + left).clamp(0.0, 1.0);
                stack.damage = (worn * f64::from(max)).floor() as i32;
            }
        }
        "set_name" => {
            let text = component_text(field(modifier, "name")?);
            let mut extra = extra_of(stack);
            match modifier
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("custom_name")
            {
                "custom_name" => extra.custom_name = Some(text),
                "item_name" => extra.item_name = Some(text),
                other => {
                    return Err(ModifierError::Message(format!(
                        "unsupported name target {other}"
                    )));
                }
            }
            stack.extra = components::intern(extra);
        }
        "set_components" => {
            let components = field(modifier, "components")?
                .as_object()
                .ok_or(ModifierError::Syntax)?;
            let mut extra = extra_of(stack);
            let mut damage = None;
            for (key, value) in components {
                if let Some(key) = key.strip_prefix('!') {
                    remove_component(&mut stack, &mut extra, key)?;
                    continue;
                }
                let tag = json_to_tag(value);
                if !apply_component(&mut extra, &mut damage, key, tag, ids) {
                    return Err(ModifierError::Message(format!(
                        "unsupported component {key}"
                    )));
                }
                if let Some(damage) = damage.take() {
                    stack.damage = damage;
                }
            }
            stack.extra = components::intern(extra);
        }
        "set_lore" => {
            let lines = lore_lines(modifier)?;
            let mut extra = extra_of(stack);
            extra.lore = splice_lines(&extra.lore, modifier, lines)?;
            stack.extra = components::intern(extra);
        }
        "set_writable_book_pages" => apply_book_pages(&mut stack, modifier, false)?,
        "set_written_book_pages" => apply_book_pages(&mut stack, modifier, true)?,
        "set_book_cover" => apply_book_cover(&mut stack, modifier)?,
        "set_stew_effect" => apply_stew(&mut stack, modifier, scene)?,
        "set_instrument" => apply_instrument(&mut stack, modifier, scene)?,
        "set_fireworks" => apply_fireworks(&mut stack, modifier, scene)?,
        "set_banner_pattern" => apply_banner(&mut stack, modifier)?,
        "set_attributes" => apply_attributes(&mut stack, modifier, scene)?,
        "set_custom_data" => apply_custom_data(&mut stack, modifier)?,
        "set_loot_table" => apply_loot_table(&mut stack, modifier)?,
        "set_random_dyes" => apply_random_dyes(&mut stack, modifier, scene)?,
        "set_random_potion" => apply_random_potion(&mut stack, modifier, roots, scene)?,
        "set_ominous_bottle_amplifier" => apply_ominous_amplifier(&mut stack, modifier, scene)?,
        "copy_components" => apply_copy_components(&mut stack, modifier, scene, ids)?,
        "copy_state" => apply_copy_state(&mut stack, modifier, scene)?,
        "set_enchantments" => {
            let listed = enchantments(modifier)?;
            let mut extra = extra_of(stack);
            let name = item_name(stack.item);
            let book = name == "minecraft:book" || name == "minecraft:enchanted_book";
            let add = flag(modifier, "add");
            {
                let levels = if book {
                    &mut extra.stored
                } else {
                    &mut extra.enchantments
                };
                for (id, level) in listed {
                    let level = if add {
                        level_of(levels, id).saturating_add(level)
                    } else {
                        level
                    };
                    set_level(levels, id, level);
                }
            }
            if name == "minecraft:book"
                && !extra.stored.is_empty()
                && let Some(id) = ids.get("minecraft:enchanted_book").copied()
            {
                stack.item = id;
            }
            stack.extra = components::intern(extra);
        }
        "set_item" => {
            stack.item = item_id(ids, field(modifier, "item")?)?;
        }
        "set_potion" => {
            let Some(plan) = scene.plan else {
                return Err(ModifierError::Message("set_potion needs a world".into()));
            };
            let id = field(modifier, "id")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            let id = args::resource_name(id);
            let Some(extra) = plan.with_potion(stack.extra, &id) else {
                return Err(ModifierError::Message(format!("unknown potion {id}")));
            };
            stack.extra = extra;
        }
        "furnace_smelt" => {
            let Some(plan) = scene.plan else {
                return Err(ModifierError::Message("furnace_smelt needs a world".into()));
            };
            if let Some(recipe) = plan.survival.recipes.cooking(0, stack.item) {
                stack.item = recipe.result.0;
                stack.damage = 0;
                stack.extra = 0;
            }
        }
        "enchant_with_levels" => {
            let cost = number_int(scene, field(modifier, "levels")?)?.max(0);
            let name = item_name(stack.item);
            let Some(plan) = scene.plan else {
                return Err(ModifierError::Message(
                    "enchant_with_levels needs a world".into(),
                ));
            };
            let rolled = if let Some(indexes) = enchant_tag_indexes(plan, modifier.get("options")) {
                crate::enchanting::enchant_from_source(
                    &plan.survival.enchanting,
                    &indexes,
                    &name,
                    cost,
                    &mut scene.rng,
                )
            } else {
                let seed = scene.rng.next_int();
                let rolled = crate::enchanting::enchantments(
                    &plan.survival.enchanting,
                    &name,
                    0,
                    cost,
                    seed,
                );
                filter_rolled(rolled, modifier.get("options"))?
            };
            if !rolled.is_empty() {
                stack = write_rolled(stack, ids, item_name, rolled);
            }
        }
        "enchant_randomly" => {
            let name = item_name(stack.item);
            let pool = {
                let Some(plan) = scene.plan else {
                    return Err(ModifierError::Message(
                        "enchant_randomly needs a world".into(),
                    ));
                };
                random_pool(plan, &name, modifier.get("options"))?
            };
            if !pool.is_empty() {
                let index = scene.rng.below(pool.len() as i32) as usize;
                let (id, max_level) = pool[index];
                let level = if max_level <= 1 {
                    1
                } else {
                    1 + scene.rng.below(max_level)
                };
                stack = write_rolled(stack, ids, item_name, vec![(id, level)]);
            }
        }
        "apply_bonus" => {
            let enchantment = field(modifier, "enchantment")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            let level = loot_eval::tool_level(scene, enchantment).map_err(lift)?;
            let formula = bare(
                field(modifier, "formula")?
                    .as_str()
                    .ok_or(ModifierError::Syntax)?,
            );
            let count = match formula {
                "ore_drops" => ore_drops(stack.count, level, &mut scene.rng),
                "uniform_bonus_count" => {
                    let bonus = modifier
                        .get("parameters")
                        .and_then(|params| params.get("bonusMultiplier"))
                        .and_then(Value::as_i64)
                        .unwrap_or(1);
                    uniform_bonus(stack.count, level, bonus, &mut scene.rng)?
                }
                "binomial_with_bonus_count" => {
                    let params = modifier.get("parameters").ok_or(ModifierError::Syntax)?;
                    let extra = params
                        .get("extra")
                        .and_then(Value::as_i64)
                        .ok_or(ModifierError::Syntax)?;
                    let probability = params
                        .get("probability")
                        .and_then(Value::as_f64)
                        .ok_or(ModifierError::Syntax)?;
                    binomial_bonus(stack.count, level, extra, probability, &mut scene.rng)?
                }
                other => {
                    return Err(ModifierError::Message(format!(
                        "unsupported bonus formula {other}"
                    )));
                }
            };
            if count <= 0 {
                return Ok(None);
            }
            stack.count = count.min(MAX_COUNT);
        }
        "enchanted_count_increase" => {
            let enchantment = field(modifier, "enchantment")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            let level = loot_eval::tool_level(scene, enchantment).map_err(lift)?;
            if level > 0 {
                let rolled = loot_eval::number(scene, field(modifier, "count")?).map_err(lift)?;
                let count = stack
                    .count
                    .saturating_add((rolled * f64::from(level)).round() as i32);
                if count <= 0 {
                    return Ok(None);
                }
                stack.count = count.min(MAX_COUNT);
            }
        }
        "filtered" => {
            let matches =
                loot_eval::item_ok(scene, stack, field(modifier, "item_filter")?).map_err(lift)?;
            let branch = if matches {
                modifier.get("modifier")
            } else {
                modifier.get("on_fail")
            };
            if let Some(next) = branch {
                return apply_stack(stack, next, ids, item_name, roots, scene, depth + 1);
            }
            return Ok(Some(stack));
        }
        "discard" => return Ok(None),
        // Взрыва в командном контексте нет: количество остаётся.
        "explosion_decay" => {}
        "sequence" => {
            return apply_stack(
                stack,
                field(modifier, "functions")?,
                ids,
                item_name,
                roots,
                scene,
                depth + 1,
            );
        }
        "toggle_tooltips" => apply_toggle_tooltips(&mut stack, modifier)?,
        "set_firework_explosion" => apply_firework_explosion(&mut stack, modifier)?,
        "set_custom_model_data" => apply_custom_model_data(&mut stack, modifier, scene)?,
        "copy_name" => apply_copy_name(&mut stack, modifier, scene)?,
        "set_contents" => {
            apply_set_contents(&mut stack, modifier, ids, item_name, roots, scene, depth)?
        }
        "modify_contents" => {
            apply_modify_contents(&mut stack, modifier, ids, item_name, roots, scene, depth)?
        }
        "copy_custom_data" => apply_copy_custom_data(&mut stack, modifier, scene)?,
        "reference" => {
            let mut current = Some(stack);
            for name in reference_names(modifier)? {
                let loaded = load_id(name, roots)?;
                let Some(stack) = current else {
                    return Ok(None);
                };
                current = apply_stack(stack, &loaded, ids, item_name, roots, scene, depth + 1)?;
            }
            return Ok(current);
        }
        other => {
            return Err(ModifierError::Message(unknown_function(other)));
        }
    }
    Ok(Some(stack))
}

fn validate(
    value: &Value,
    ids: &HashMap<String, i32>,
    roots: &[PathBuf],
    depth: u32,
) -> Result<(), ModifierError> {
    if depth > MAX_DEPTH {
        return Err(ModifierError::Message(
            "item modifier is nested too deeply".into(),
        ));
    }
    if let Some(list) = value.as_array() {
        for function in list {
            validate(function, ids, roots, depth + 1)?;
        }
        return Ok(());
    }
    check_conditions(value, roots)?;
    match bare(type_name(value).as_str()) {
        "set_count" => {
            loot_eval::check_number(field(value, "count")?).map_err(lift)?;
        }
        "limit_count" => {
            int_bounds(field(value, "limit")?)?;
        }
        "set_damage" => {
            loot_eval::check_number(field(value, "damage")?).map_err(lift)?;
        }
        "set_name" => {
            field(value, "name")?;
            if let Some(target) = value.get("target").and_then(Value::as_str)
                && target != "custom_name"
                && target != "item_name"
            {
                return Err(ModifierError::Message(format!(
                    "unsupported name target {target}"
                )));
            }
        }
        "set_components" => {
            let components = field(value, "components")?
                .as_object()
                .ok_or(ModifierError::Syntax)?;
            let mut stack = Stack::new(0, 1);
            let mut extra = Extra::default();
            let mut damage = None;
            for (key, component) in components {
                if let Some(key) = key.strip_prefix('!') {
                    remove_component(&mut stack, &mut extra, key)?;
                    continue;
                }
                if !apply_component(&mut extra, &mut damage, key, json_to_tag(component), ids) {
                    return Err(ModifierError::Message(format!(
                        "unsupported component {key}"
                    )));
                }
            }
        }
        "set_lore" => {
            let lines = lore_lines(value)?;
            splice_lines(&[], value, lines)?;
        }
        "set_writable_book_pages" => {
            let pages = book_pages_from_json(value, false)?;
            splice_pages(&[], value, pages)?;
        }
        "set_written_book_pages" => {
            let pages = book_pages_from_json(value, true)?;
            splice_pages(&[], value, pages)?;
        }
        "set_book_cover" => check_book_cover(value)?,
        "set_stew_effect" => check_stew(value)?,
        "set_instrument" => instrument_names(value).map(|_| ())?,
        "set_fireworks" => check_fireworks(value)?,
        "set_banner_pattern" => check_banner(value)?,
        "set_attributes" => check_attributes(value)?,
        "set_custom_data" => {
            field(value, "tag")?
                .as_object()
                .ok_or(ModifierError::Syntax)?;
        }
        "set_loot_table" => check_loot_table(value)?,
        "set_random_dyes" => {
            loot_eval::check_number(field(value, "number_of_dyes")?).map_err(lift)?;
        }
        "set_random_potion" => {
            potion_options(field(value, "options")?, roots)?;
        }
        "set_ominous_bottle_amplifier" => {
            loot_eval::check_number(field(value, "amplifier")?).map_err(lift)?;
        }
        "copy_components" => check_copy_components(value)?,
        "copy_state" => {
            check_copy_state(value)?;
        }
        "set_enchantments" => {
            enchantments(value)?;
        }
        "set_item" => {
            item_id(ids, field(value, "item")?)?;
        }
        "set_potion" => {
            field(value, "id")?.as_str().ok_or(ModifierError::Syntax)?;
        }
        "furnace_smelt" | "discard" | "explosion_decay" => {}
        "enchant_with_levels" => {
            loot_eval::check_number(field(value, "levels")?).map_err(lift)?;
            option_names(value.get("options"))?;
        }
        "enchant_randomly" => {
            option_names(value.get("options"))?;
        }
        "apply_bonus" => {
            field(value, "enchantment")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            let formula = bare(
                field(value, "formula")?
                    .as_str()
                    .ok_or(ModifierError::Syntax)?,
            );
            match formula {
                "ore_drops" | "uniform_bonus_count" => {}
                "binomial_with_bonus_count" => {
                    let params = field(value, "parameters")?;
                    params
                        .get("extra")
                        .and_then(Value::as_i64)
                        .ok_or(ModifierError::Syntax)?;
                    params
                        .get("probability")
                        .and_then(Value::as_f64)
                        .filter(|n| n.is_finite())
                        .ok_or(ModifierError::Syntax)?;
                }
                other => {
                    return Err(ModifierError::Message(format!(
                        "unsupported bonus formula {other}"
                    )));
                }
            }
        }
        "enchanted_count_increase" => {
            field(value, "enchantment")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            loot_eval::check_number(field(value, "count")?).map_err(lift)?;
        }
        "filtered" => {
            loot_eval::check_item(field(value, "item_filter")?).map_err(lift)?;
            if let Some(next) = value.get("modifier") {
                validate(next, ids, roots, depth + 1)?;
            }
            if let Some(next) = value.get("on_fail") {
                validate(next, ids, roots, depth + 1)?;
            }
        }
        "sequence" => validate(field(value, "functions")?, ids, roots, depth + 1)?,
        "reference" => {
            for name in reference_names(value)? {
                let loaded = load_id(name, roots)?;
                validate(&loaded, ids, roots, depth + 1)?;
            }
        }
        "toggle_tooltips" => check_toggle_tooltips(value)?,
        "set_firework_explosion" => check_firework_explosion(value)?,
        "set_custom_model_data" => check_custom_model_data(value)?,
        "copy_name" => check_copy_name(value)?,
        "set_contents" => check_set_contents(value, ids, roots, depth)?,
        "modify_contents" => check_modify_contents(value, ids, roots, depth)?,
        "copy_custom_data" => check_copy_custom_data(value)?,
        other => return Err(ModifierError::Message(unknown_function(other))),
    }
    Ok(())
}

fn load_token(token: &str, roots: &[PathBuf]) -> Result<Value, ModifierError> {
    let token = token.trim();
    if token.starts_with('{') || token.starts_with('[') {
        let tag = snbt::parse_value(token).ok_or(ModifierError::Syntax)?;
        let value = tag_to_json(&tag);
        if value.is_array() || value.is_object() {
            Ok(value)
        } else {
            Err(ModifierError::Syntax)
        }
    } else {
        load_id(token, roots)
    }
}

fn load_id(raw_id: &str, roots: &[PathBuf]) -> Result<Value, ModifierError> {
    let id = args::resource_name(raw_id);
    let Some((namespace, path)) = id.split_once(':') else {
        return Err(ModifierError::Message(format!("invalid id '{id}'")));
    };
    if !part_ok(namespace, false) || !part_ok(path, true) {
        return Err(ModifierError::Message(format!("invalid id '{id}'")));
    }
    let relative = Path::new("data")
        .join(namespace)
        .join("item_modifier")
        .join(format!("{path}.json"));
    for root in roots {
        let file = root.join(&relative);
        if !file.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|_| ModifierError::Message(format!("could not read item modifier '{id}'")))?;
        return serde_json::from_str(&text)
            .map_err(|_| ModifierError::Message(format!("invalid item modifier '{id}'")));
    }
    Err(ModifierError::Unknown(id))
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

fn lift(error: loot_eval::EvalError) -> ModifierError {
    match error {
        loot_eval::EvalError::Unknown(id) => {
            ModifierError::Message(format!("unknown predicate {id}"))
        }
        loot_eval::EvalError::Syntax => ModifierError::Syntax,
        loot_eval::EvalError::Message(text) => ModifierError::Message(text),
    }
}

fn check_conditions(value: &Value, roots: &[PathBuf]) -> Result<(), ModifierError> {
    if let Some(condition) = value.get("condition") {
        loot_eval::check(condition, roots).map_err(lift)?;
    }
    if let Some(conditions) = value.get("conditions") {
        let list = conditions.as_array().ok_or(ModifierError::Syntax)?;
        for condition in list {
            loot_eval::check(condition, roots).map_err(lift)?;
        }
    }
    Ok(())
}

fn conditions_pass(
    scene: &mut Scene<'_>,
    value: &Value,
    roots: &[PathBuf],
) -> Result<bool, ModifierError> {
    if let Some(condition) = value.get("condition")
        && !loot_eval::test(scene, condition, roots).map_err(lift)?
    {
        return Ok(false);
    }
    if let Some(conditions) = value.get("conditions") {
        let list = conditions.as_array().ok_or(ModifierError::Syntax)?;
        for condition in list {
            if !loot_eval::test(scene, condition, roots).map_err(lift)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn number_int(scene: &mut Scene<'_>, value: &Value) -> Result<i32, ModifierError> {
    loot_eval::int(scene, value).map_err(lift)
}

fn int_bounds(value: &Value) -> Result<(Option<i32>, Option<i32>), ModifierError> {
    match value {
        Value::Number(number) => {
            let exact = number.as_i64().ok_or(ModifierError::Syntax)?;
            let exact = i32::try_from(exact).map_err(|_| ModifierError::Syntax)?;
            Ok((Some(exact), Some(exact)))
        }
        Value::Object(map) => {
            if map.keys().any(|key| key != "min" && key != "max") {
                return Err(ModifierError::Syntax);
            }
            let bound = |key: &str| -> Result<Option<i32>, ModifierError> {
                match map.get(key) {
                    None => Ok(None),
                    Some(number) => {
                        let exact = number.as_i64().ok_or(ModifierError::Syntax)?;
                        i32::try_from(exact)
                            .map(Some)
                            .map_err(|_| ModifierError::Syntax)
                    }
                }
            };
            let min = bound("min")?;
            let max = bound("max")?;
            if min.is_none() && max.is_none() {
                return Err(ModifierError::Syntax);
            }
            Ok((min, max))
        }
        _ => Err(ModifierError::Syntax),
    }
}

fn write_rolled(
    mut stack: Stack,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    pairs: Vec<(i32, i32)>,
) -> Stack {
    let mut extra = extra_of(stack);
    let name = item_name(stack.item);
    let book = name == "minecraft:book" || name == "minecraft:enchanted_book";
    if book {
        extra.stored = pairs;
    } else {
        extra.enchantments = pairs;
    }
    if name == "minecraft:book"
        && !extra.stored.is_empty()
        && let Some(id) = ids.get("minecraft:enchanted_book").copied()
    {
        stack.item = id;
    }
    stack.extra = components::intern(extra);
    stack
}

fn filter_rolled(
    rolled: Vec<(i32, i32)>,
    options: Option<&Value>,
) -> Result<Vec<(i32, i32)>, ModifierError> {
    let Some(names) = option_names(options)? else {
        return Ok(rolled);
    };
    if names.is_empty() {
        return Ok(rolled);
    }
    Ok(rolled
        .into_iter()
        .filter(|(id, _)| {
            names
                .iter()
                .any(|name| components::enchantment_id(name) == Some(*id))
        })
        .collect())
}

/// `None` — тег или поле опущено: берётся весь подходящий набор.
fn option_names(options: Option<&Value>) -> Result<Option<Vec<String>>, ModifierError> {
    match options {
        None => Ok(None),
        Some(Value::String(text)) if text.starts_with('#') => Ok(None),
        Some(Value::String(text)) => Ok(Some(vec![args::resource_name(text)])),
        Some(Value::Array(items)) => {
            let mut names = Vec::new();
            for item in items {
                let Some(name) = item.as_str() else {
                    return Err(ModifierError::Syntax);
                };
                if !name.starts_with('#') {
                    names.push(args::resource_name(name));
                }
            }
            Ok(Some(names))
        }
        Some(_) => Err(ModifierError::Syntax),
    }
}

/// Индексы `defs` по тегу `#…`. `None` — это не тег.
fn enchant_tag_indexes(plan: &PlayPlan, options: Option<&Value>) -> Option<Vec<usize>> {
    let text = options?.as_str()?.strip_prefix('#')?;
    let key = args::resource_name(text);
    let names = plan
        .survival
        .trades
        .enchant_tags
        .get(&key)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    Some(
        names
            .iter()
            .filter_map(|name| {
                plan.survival
                    .enchanting
                    .defs
                    .iter()
                    .position(|def| def.name == *name)
            })
            .collect(),
    )
}

fn random_pool(
    plan: &PlayPlan,
    item: &str,
    options: Option<&Value>,
) -> Result<Vec<(i32, i32)>, ModifierError> {
    let enchanting = &plan.survival.enchanting;
    let tag = options
        .and_then(Value::as_str)
        .filter(|text| text.starts_with('#'))
        .map(|text| args::resource_name(text.trim_start_matches('#')));
    let indexes: Vec<usize> = match tag.as_deref() {
        Some("minecraft:in_enchanting_table") => enchanting.table.clone(),
        Some("minecraft:on_mob_spawn_equipment") => enchanting.mob_spawn.clone(),
        Some(tag) => {
            let Some(names) = plan.survival.trades.enchant_tags.get(tag) else {
                return Ok(Vec::new());
            };
            names
                .iter()
                .filter_map(|name| enchanting.defs.iter().position(|d| d.name == *name))
                .collect()
        }
        None => (0..enchanting.defs.len()).collect(),
    };
    let names = option_names(options)?;
    let mut pool = Vec::new();
    for index in indexes {
        let Some(def) = enchanting.defs.get(index) else {
            continue;
        };
        let book = item == "minecraft:book" || item == "minecraft:enchanted_book";
        if !book && !def.supported.contains(item) && !def.primary.contains(item) {
            continue;
        }
        if let Some(names) = &names
            && !names.is_empty()
            && !names.iter().any(|name| name == &def.name)
        {
            continue;
        }
        pool.push((def.id, def.max_level.max(1)));
    }
    Ok(pool)
}

fn ore_drops(count: i32, level: i32, rng: &mut crate::enchanting::JavaRandom) -> i32 {
    if level <= 0 {
        return count;
    }
    let mut bonus = rng.below(level + 2) - 1;
    if bonus < 0 {
        bonus = 0;
    }
    count.saturating_mul(bonus + 1)
}

fn uniform_bonus(
    count: i32,
    level: i32,
    multiplier: i64,
    rng: &mut crate::enchanting::JavaRandom,
) -> Result<i32, ModifierError> {
    if multiplier < 0 || multiplier > i64::from(i32::MAX) {
        return Err(ModifierError::Message(
            "bonus multiplier is out of range".into(),
        ));
    }
    let span = (multiplier as i32).saturating_mul(level.max(0));
    Ok(count.saturating_add(rng.below(span.saturating_add(1))))
}

fn binomial_bonus(
    count: i32,
    level: i32,
    extra: i64,
    probability: f64,
    rng: &mut crate::enchanting::JavaRandom,
) -> Result<i32, ModifierError> {
    let rounds = extra.saturating_add(i64::from(level.max(0)));
    if !(0..=4096).contains(&rounds) || !probability.is_finite() {
        return Err(ModifierError::Message(
            "bonus rounds are out of range".into(),
        ));
    }
    let mut count = count;
    for _ in 0..rounds {
        if f64::from(rng.next_float()) < probability {
            count = count.saturating_add(1);
        }
    }
    Ok(count)
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, ModifierError> {
    value.get(key).ok_or(ModifierError::Syntax)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn type_name(value: &Value) -> String {
    value
        .get("type")
        .or_else(|| value.get("function"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn bare(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn unknown_function(name: &str) -> String {
    if name.is_empty() {
        "unsupported item function".into()
    } else {
        format!("unsupported item function {name}")
    }
}

fn constant_int(value: &Value) -> Result<i32, ModifierError> {
    match value {
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                i32::try_from(int).map_err(|_| ModifierError::Syntax)
            } else if let Some(float) = number.as_f64().filter(|n| n.is_finite()) {
                Ok(float.floor() as i32)
            } else {
                Err(ModifierError::Syntax)
            }
        }
        Value::Object(_) => {
            let raw = type_name(value);
            if bare(&raw) == "constant" {
                constant_int(field(value, "value")?)
            } else if raw.is_empty() {
                Err(ModifierError::Syntax)
            } else {
                Err(ModifierError::Message(format!(
                    "unsupported number provider {raw}"
                )))
            }
        }
        _ => Err(ModifierError::Syntax),
    }
}

fn component_text(value: &Value) -> String {
    tag_to_json(&json_to_tag(value)).to_string()
}

fn extra_of(stack: Stack) -> Extra {
    (*components::get(stack.extra)).clone()
}

fn remove_component(stack: &mut Stack, extra: &mut Extra, key: &str) -> Result<(), ModifierError> {
    match bare(key) {
        "damage" => stack.damage = 0,
        "custom_name" => extra.custom_name = None,
        "item_name" => extra.item_name = None,
        "lore" => extra.lore.clear(),
        "enchantments" => extra.enchantments.clear(),
        "stored_enchantments" => extra.stored.clear(),
        "custom_data" => extra.custom_data = None,
        "unbreakable" => extra.unbreakable = false,
        "enchantment_glint_override" => extra.glint_override = None,
        "repair_cost" => extra.repair_cost = 0,
        "ominous_bottle_amplifier" => extra.ominous_amplifier = None,
        "block_state" => extra.block_state = None,
        "bees" => extra.bees.clear(),
        "rarity" => extra.rarity = None,
        "dyed_color" => extra.dyed_color = None,
        "item_model" => extra.item_model = None,
        "tooltip_style" => extra.tooltip_style = None,
        "tooltip_display" | "hide_tooltip" => {
            extra.hide_tooltip = false;
            extra.hidden_components.clear();
        }
        "custom_model_data" => extra.custom_model_data = None,
        "attribute_modifiers" => extra.attribute_modifiers.clear(),
        "potion_contents" => {
            extra.potion = None;
            extra.potion_color = None;
            extra.potion_effects.clear();
        }
        "fireworks" => extra.fireworks = None,
        "firework_explosion" => extra.explosion = None,
        "sign_text_front" => extra.sign_front = None,
        "sign_text_back" => extra.sign_back = None,
        "suspicious_stew_effects" => extra.suspicious.clear(),
        "map_id" => extra.map_id = None,
        "trim" => extra.trim = None,
        "instrument" => extra.instrument = None,
        "charged_projectiles" => extra.charged.clear(),
        "container" => extra.container.clear(),
        "bundle_contents" => {
            extra.bundle.clear();
            extra.bundle_selected = -1;
        }
        "recipes" => extra.recipes.clear(),
        "profile" => extra.profile = None,
        "pot_decorations" => extra.pot_decorations = None,
        "can_place_on" => extra.can_place_on = None,
        "can_break" => extra.can_break = None,
        "use_remainder" => extra.use_remainder = None,
        "food" => extra.food = None,
        "consumable" => extra.consumable = None,
        "use_cooldown" => extra.use_cooldown = None,
        "death_protection" => extra.death_protection = None,
        "tool" => extra.tool = None,
        "equippable" => extra.equippable = None,
        "written_book_content" => {
            if extra.book.as_ref().is_some_and(|book| book.written) {
                extra.book = None;
                extra.book_pages = None;
            }
        }
        "writable_book_content" => {
            if extra.book.as_ref().is_some_and(|book| !book.written) {
                extra.book = None;
                extra.book_pages = None;
            }
        }
        other => {
            return Err(ModifierError::Message(format!(
                "unsupported component {other}"
            )));
        }
    }
    Ok(())
}

fn apply_book_pages(
    stack: &mut Stack,
    modifier: &Value,
    written: bool,
) -> Result<(), ModifierError> {
    let pages = book_pages_from_json(modifier, written)?;
    let mut extra = extra_of(*stack);
    let mut book = match extra.book.clone() {
        Some(book) if book.written == written => book,
        _ if written => components::Book {
            written: true,
            ..components::Book::default()
        },
        _ => components::Book::writable(Vec::new()),
    };
    book.pages = splice_pages(&book.pages, modifier, pages)?;
    book = super::item::fit_book(book);
    extra.book_pages = Some(book.page_count());
    extra.book = Some(book);
    stack.extra = components::intern(extra);
    Ok(())
}

fn apply_book_cover(stack: &mut Stack, modifier: &Value) -> Result<(), ModifierError> {
    let mut extra = extra_of(*stack);
    let mut book = match extra.book.clone() {
        Some(book) if book.written => book,
        _ => components::Book {
            written: true,
            ..components::Book::default()
        },
    };
    if let Some(title) = modifier.get("title") {
        book.title = filterable_string(title)?;
    }
    if let Some(author) = modifier.get("author") {
        book.author = author.as_str().ok_or(ModifierError::Syntax)?.to_owned();
    }
    if let Some(generation) = modifier.get("generation") {
        book.generation = generation
            .as_i64()
            .ok_or(ModifierError::Syntax)?
            .clamp(0, 3) as i32;
    }
    book = super::item::fit_book(book);
    extra.book_pages = Some(book.page_count());
    extra.book = Some(book);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_book_cover(value: &Value) -> Result<(), ModifierError> {
    if let Some(title) = value.get("title") {
        filterable_string(title)?;
    }
    if let Some(author) = value.get("author") {
        author.as_str().ok_or(ModifierError::Syntax)?;
    }
    if let Some(generation) = value.get("generation") {
        generation.as_i64().ok_or(ModifierError::Syntax)?;
    }
    Ok(())
}

fn book_pages_from_json(
    value: &Value,
    written: bool,
) -> Result<Vec<components::Filterable>, ModifierError> {
    let list = field(value, "pages")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let map = chunkwake_world::nbt::Compound::from([(
        "pages".into(),
        chunkwake_world::nbt::Tag::List(list.iter().take(100).map(json_to_tag).collect()),
    )]);
    Ok(crate::stack_nbt::book_from_component(written, &map).pages)
}

fn filterable_string(value: &Value) -> Result<components::Filterable, ModifierError> {
    if let Some(text) = value.as_str() {
        return Ok((text.to_owned(), None));
    }
    let obj = value.as_object().ok_or(ModifierError::Syntax)?;
    let raw = obj
        .get("raw")
        .and_then(Value::as_str)
        .ok_or(ModifierError::Syntax)?
        .to_owned();
    let filtered = obj
        .get("filtered")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok((raw, filtered))
}

fn splice_pages(
    existing: &[components::Filterable],
    value: &Value,
    pages: Vec<components::Filterable>,
) -> Result<Vec<components::Filterable>, ModifierError> {
    let mode = value
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("replace_all");
    let offset = value
        .get("offset")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let mut book = existing.to_vec();
    match mode {
        "replace_all" => Ok(pages),
        "append" => {
            book.extend(pages);
            Ok(book)
        }
        "insert" => {
            let at = offset.min(book.len());
            for (index, page) in pages.into_iter().enumerate() {
                book.insert(at + index, page);
            }
            Ok(book)
        }
        "replace_section" => {
            let at = offset.min(book.len());
            let size = value
                .get("size")
                .and_then(Value::as_i64)
                .map(|n| n.max(0) as usize)
                .unwrap_or(pages.len());
            let end = (at + size).min(book.len());
            book.splice(at..end, pages);
            Ok(book)
        }
        _ => Err(ModifierError::Message(format!(
            "unsupported list mode {mode}"
        ))),
    }
}

fn apply_stew(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    // `SetStewEffectFunction`: один случайный эффект к уже лежащим.
    let effects = field(modifier, "effects")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    if effects.is_empty() {
        return Ok(());
    }
    let one = &effects[scene.rng.below(effects.len() as i32) as usize];
    let listed = stew_effects(&serde_json::json!({ "effects": [one] }), Some(scene))?;
    let mut extra = extra_of(*stack);
    extra.suspicious.extend(listed);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_stew(value: &Value) -> Result<(), ModifierError> {
    stew_effects(value, None).map(|_| ())
}

fn stew_effects(
    value: &Value,
    scene: Option<&mut Scene<'_>>,
) -> Result<Vec<components::PotionEffect>, ModifierError> {
    let effects = field(value, "effects")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let mut scene = scene;
    let mut out = Vec::new();
    for effect in effects {
        let name = effect
            .get("type")
            .and_then(Value::as_str)
            .ok_or(ModifierError::Syntax)?;
        let name = args::resource_name(name);
        let id = components::effect_id(&name)
            .ok_or_else(|| ModifierError::Message(format!("unsupported effect {name}")))?;
        let duration = match effect.get("duration") {
            Some(duration) => match scene.as_mut() {
                Some(scene) => {
                    // Секунды в тики; мгновенный эффект меряют сразу тиками.
                    let instant = matches!(
                        name.as_str(),
                        "minecraft:instant_health"
                            | "minecraft:instant_damage"
                            | "minecraft:saturation"
                    );
                    number_int(scene, duration)?.saturating_mul(if instant { 1 } else { 20 })
                }
                None => {
                    loot_eval::check_number(duration).map_err(lift)?;
                    0
                }
            },
            None => 160,
        };
        out.push(components::PotionEffect {
            effect: id,
            amplifier: 0,
            duration: duration.max(0),
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
    }
    Ok(out)
}

fn apply_instrument(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let names = instrument_names(modifier)?;
    let index = if names.len() == 1 {
        0
    } else {
        scene.rng.below(names.len() as i32) as usize
    };
    let id = components::instrument_id(&names[index]).ok_or_else(|| {
        ModifierError::Message(format!("unsupported instrument {}", names[index]))
    })?;
    let mut extra = extra_of(*stack);
    extra.instrument = Some(id);
    stack.extra = components::intern(extra);
    Ok(())
}

fn instrument_names(value: &Value) -> Result<Vec<String>, ModifierError> {
    let options = field(value, "options")?;
    let listed = match options {
        Value::String(name) => vec![name.clone()],
        Value::Array(list) => {
            let mut names = Vec::new();
            for name in list {
                names.push(name.as_str().ok_or(ModifierError::Syntax)?.to_owned());
            }
            names
        }
        _ => return Err(ModifierError::Syntax),
    };
    let mut out = Vec::new();
    for name in listed {
        if let Some(tag) = name.strip_prefix('#') {
            out.extend(
                instrument_tag(&args::resource_name(tag))?
                    .iter()
                    .map(|n| (*n).to_owned()),
            );
        } else {
            out.push(args::resource_name(&name));
        }
    }
    if out.is_empty() {
        return Err(ModifierError::Message("unsupported instrument".into()));
    }
    for name in &out {
        if components::instrument_id(name).is_none() {
            return Err(ModifierError::Message(format!(
                "unsupported instrument {name}"
            )));
        }
    }
    Ok(out)
}

/// `InstrumentTags`: обычные, кричащие и общий тег рогов.
fn instrument_tag(name: &str) -> Result<Vec<&'static str>, ModifierError> {
    Ok(match name {
        "minecraft:regular_goat_horns" => vec![
            "minecraft:ponder_goat_horn",
            "minecraft:sing_goat_horn",
            "minecraft:seek_goat_horn",
            "minecraft:feel_goat_horn",
        ],
        "minecraft:screaming_goat_horns" => vec![
            "minecraft:admire_goat_horn",
            "minecraft:call_goat_horn",
            "minecraft:yearn_goat_horn",
            "minecraft:dream_goat_horn",
        ],
        "minecraft:goat_horns" => vec![
            "minecraft:ponder_goat_horn",
            "minecraft:sing_goat_horn",
            "minecraft:seek_goat_horn",
            "minecraft:feel_goat_horn",
            "minecraft:admire_goat_horn",
            "minecraft:call_goat_horn",
            "minecraft:yearn_goat_horn",
            "minecraft:dream_goat_horn",
        ],
        other => {
            return Err(ModifierError::Message(format!(
                "unsupported instrument tag {other}"
            )));
        }
    })
}

fn apply_fireworks(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let explosions = firework_explosions(modifier)?;
    let mode = modifier
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("replace_all");
    let mut extra = extra_of(*stack);
    let mut fireworks = extra.fireworks.clone().unwrap_or_default();
    if let Some(flight) = modifier.get("flight_duration") {
        fireworks.flight = number_int(scene, flight)?.clamp(0, 255);
    }
    fireworks.explosions = splice_explosions(&fireworks.explosions, modifier, mode, explosions)?;
    extra.fireworks = Some(fireworks);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_fireworks(value: &Value) -> Result<(), ModifierError> {
    firework_explosions(value)?;
    if let Some(mode) = value.get("mode").and_then(Value::as_str) {
        splice_explosions(&[], value, mode, Vec::new())?;
    } else if value.get("mode").is_some() {
        return Err(ModifierError::Syntax);
    }
    if let Some(flight) = value.get("flight_duration") {
        loot_eval::check_number(flight).map_err(lift)?;
    }
    Ok(())
}

fn firework_explosions(value: &Value) -> Result<Vec<components::Explosion>, ModifierError> {
    let list = field(value, "explosions")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    list.iter().map(explosion_of).collect()
}

fn explosion_of(value: &Value) -> Result<components::Explosion, ModifierError> {
    let shape = value
        .get("shape")
        .and_then(Value::as_str)
        .unwrap_or("small_ball");
    let shape = match shape {
        "small_ball" => 0,
        "large_ball" => 1,
        "star" => 2,
        "creeper" => 3,
        "burst" => 4,
        other => {
            return Err(ModifierError::Message(format!(
                "unsupported firework shape {other}"
            )));
        }
    };
    Ok(components::Explosion {
        shape,
        colors: int_array(value.get("colors"))?,
        fade: int_array(value.get("fade_colors"))?,
        trail: value
            .get("has_trail")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        twinkle: value
            .get("has_twinkle")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn int_array(value: Option<&Value>) -> Result<Vec<i32>, ModifierError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let list = value.as_array().ok_or(ModifierError::Syntax)?;
    list.iter()
        .map(|n| n.as_i64().map(|n| n as i32).ok_or(ModifierError::Syntax))
        .collect()
}

fn splice_explosions(
    existing: &[components::Explosion],
    value: &Value,
    mode: &str,
    explosions: Vec<components::Explosion>,
) -> Result<Vec<components::Explosion>, ModifierError> {
    let offset = value
        .get("offset")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let mut list = existing.to_vec();
    match mode {
        "replace_all" => Ok(explosions),
        "append" => {
            list.extend(explosions);
            Ok(list)
        }
        "insert" => {
            let at = offset.min(list.len());
            for (index, explosion) in explosions.into_iter().enumerate() {
                list.insert(at + index, explosion);
            }
            Ok(list)
        }
        "replace_section" => {
            let at = offset.min(list.len());
            let size = value
                .get("size")
                .and_then(Value::as_i64)
                .map(|n| n.max(0) as usize)
                .unwrap_or(explosions.len());
            let end = (at + size).min(list.len());
            list.splice(at..end, explosions);
            Ok(list)
        }
        other => Err(ModifierError::Message(format!(
            "unsupported list mode {other}"
        ))),
    }
}

fn apply_toggle_tooltips(stack: &mut Stack, modifier: &Value) -> Result<(), ModifierError> {
    let toggles = field(modifier, "toggles")?
        .as_object()
        .ok_or(ModifierError::Syntax)?;
    let mut extra = extra_of(*stack);
    let mut hidden = extra.hidden_components.clone();
    for (key, shown) in toggles {
        let shown = shown.as_bool().ok_or(ModifierError::Syntax)?;
        let name = args::resource_name(key);
        let Some(id) = components::component_type_id(&name) else {
            return Err(ModifierError::Message(format!(
                "unsupported component {key}"
            )));
        };
        if shown {
            hidden.retain(|have| *have != id);
        } else if !hidden.contains(&id) {
            hidden.push(id);
        }
    }
    extra.hidden_components = components::hidden_component_ids(hidden);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_toggle_tooltips(value: &Value) -> Result<(), ModifierError> {
    let toggles = field(value, "toggles")?
        .as_object()
        .ok_or(ModifierError::Syntax)?;
    for (key, shown) in toggles {
        if !shown.is_boolean() {
            return Err(ModifierError::Syntax);
        }
        let name = args::resource_name(key);
        if components::component_type_id(&name).is_none() {
            return Err(ModifierError::Message(format!(
                "unsupported component {key}"
            )));
        }
    }
    Ok(())
}

fn apply_firework_explosion(stack: &mut Stack, modifier: &Value) -> Result<(), ModifierError> {
    let mut extra = extra_of(*stack);
    let mut explosion = extra.explosion.clone().unwrap_or(components::Explosion {
        shape: 0,
        colors: Vec::new(),
        fade: Vec::new(),
        trail: false,
        twinkle: false,
    });
    if let Some(shape) = modifier.get("shape") {
        explosion.shape = firework_shape(shape.as_str().ok_or(ModifierError::Syntax)?)?;
    }
    if modifier.get("colors").is_some() {
        explosion.colors = int_array(modifier.get("colors"))?;
    }
    if modifier.get("fade_colors").is_some() {
        explosion.fade = int_array(modifier.get("fade_colors"))?;
    }
    if let Some(trail) = modifier.get("trail") {
        explosion.trail = trail.as_bool().ok_or(ModifierError::Syntax)?;
    }
    if let Some(twinkle) = modifier.get("twinkle") {
        explosion.twinkle = twinkle.as_bool().ok_or(ModifierError::Syntax)?;
    }
    extra.explosion = Some(explosion);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_firework_explosion(value: &Value) -> Result<(), ModifierError> {
    if let Some(shape) = value.get("shape") {
        firework_shape(shape.as_str().ok_or(ModifierError::Syntax)?)?;
    }
    if value.get("colors").is_some() {
        int_array(value.get("colors"))?;
    }
    if value.get("fade_colors").is_some() {
        int_array(value.get("fade_colors"))?;
    }
    for key in ["trail", "twinkle"] {
        if let Some(flag) = value.get(key)
            && !flag.is_boolean()
        {
            return Err(ModifierError::Syntax);
        }
    }
    Ok(())
}

fn firework_shape(shape: &str) -> Result<u8, ModifierError> {
    match shape {
        "small_ball" => Ok(0),
        "large_ball" => Ok(1),
        "star" => Ok(2),
        "creeper" => Ok(3),
        "burst" => Ok(4),
        other => Err(ModifierError::Message(format!(
            "unsupported firework shape {other}"
        ))),
    }
}

fn apply_custom_model_data(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let mut data =
        extra_of(*stack)
            .custom_model_data
            .clone()
            .unwrap_or(components::CustomModelData {
                floats: Vec::new(),
                flags: Vec::new(),
                strings: Vec::new(),
                colors: Vec::new(),
            });
    if let Some(spec) = modifier.get("floats") {
        let values = model_floats(scene, spec)?;
        data.floats = splice_model(data.floats, spec, values)?;
    }
    if let Some(spec) = modifier.get("flags") {
        let values = model_bools(spec)?;
        data.flags = splice_model(data.flags, spec, values)?;
    }
    if let Some(spec) = modifier.get("strings") {
        let values = model_strings(spec)?;
        data.strings = splice_model(data.strings, spec, values)?;
    }
    if let Some(spec) = modifier.get("colors") {
        let values = model_colors(scene, spec)?;
        data.colors = splice_model(data.colors, spec, values)?;
    }
    let mut extra = extra_of(*stack);
    extra.custom_model_data = (!data.is_empty()).then_some(data);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_custom_model_data(value: &Value) -> Result<(), ModifierError> {
    if let Some(spec) = value.get("floats") {
        for entry in model_values(spec)? {
            loot_eval::check_number(entry).map_err(lift)?;
        }
        let _ = list_mode(spec)?;
    }
    if let Some(spec) = value.get("flags") {
        for entry in model_values(spec)? {
            if !entry.is_boolean() {
                return Err(ModifierError::Syntax);
            }
        }
        let _ = list_mode(spec)?;
    }
    if let Some(spec) = value.get("strings") {
        for entry in model_values(spec)? {
            if !entry.is_string() {
                return Err(ModifierError::Syntax);
            }
        }
        let _ = list_mode(spec)?;
    }
    if let Some(spec) = value.get("colors") {
        for entry in model_values(spec)? {
            loot_eval::check_number(entry).map_err(lift)?;
        }
        let _ = list_mode(spec)?;
    }
    Ok(())
}

fn model_values(spec: &Value) -> Result<&Vec<Value>, ModifierError> {
    spec.get("values")
        .and_then(Value::as_array)
        .ok_or(ModifierError::Syntax)
}

fn model_floats(scene: &mut Scene<'_>, spec: &Value) -> Result<Vec<u32>, ModifierError> {
    let mut out = Vec::new();
    for entry in model_values(spec)? {
        let value = loot_eval::number(scene, entry).map_err(lift)?;
        if !value.is_finite() || value.abs() > f64::from(f32::MAX) {
            return Err(ModifierError::Syntax);
        }
        out.push((value as f32).to_bits());
    }
    Ok(out)
}

fn model_bools(spec: &Value) -> Result<Vec<bool>, ModifierError> {
    model_values(spec)?
        .iter()
        .map(|entry| entry.as_bool().ok_or(ModifierError::Syntax))
        .collect()
}

fn model_strings(spec: &Value) -> Result<Vec<String>, ModifierError> {
    model_values(spec)?
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .map(str::to_owned)
                .ok_or(ModifierError::Syntax)
        })
        .collect()
}

fn model_colors(scene: &mut Scene<'_>, spec: &Value) -> Result<Vec<i32>, ModifierError> {
    let mut out = Vec::new();
    for entry in model_values(spec)? {
        out.push(loot_eval::number(scene, entry).map_err(lift)?.floor() as i32);
    }
    Ok(out)
}

enum ModelList {
    ReplaceAll,
    Append,
    Insert(usize),
    ReplaceSection { offset: usize, size: usize },
}

fn list_mode(spec: &Value) -> Result<ModelList, ModifierError> {
    let spec = spec.as_object().ok_or(ModifierError::Syntax)?;
    let mode = spec.get("mode");
    let (name, offset, size) = match mode {
        None => ("replace_all", 0i64, None),
        Some(Value::String(name)) => (
            name.as_str(),
            spec.get("offset").and_then(Value::as_i64).unwrap_or(0),
            spec.get("size").and_then(Value::as_i64),
        ),
        Some(Value::Object(map)) => {
            let name = map
                .get("type")
                .and_then(Value::as_str)
                .ok_or(ModifierError::Syntax)?;
            (
                name,
                map.get("offset").and_then(Value::as_i64).unwrap_or(0),
                map.get("size").and_then(Value::as_i64),
            )
        }
        Some(_) => return Err(ModifierError::Syntax),
    };
    let name = bare(name);
    if offset < 0 {
        return Err(ModifierError::Syntax);
    }
    let offset = offset as usize;
    match name {
        "replace_all" => Ok(ModelList::ReplaceAll),
        "append" => Ok(ModelList::Append),
        "insert" => Ok(ModelList::Insert(offset)),
        "replace_section" => {
            let Some(size) = size.filter(|n| *n >= 0) else {
                return Err(ModifierError::Syntax);
            };
            Ok(ModelList::ReplaceSection {
                offset,
                size: size as usize,
            })
        }
        other => Err(ModifierError::Message(format!(
            "unsupported list mode {other}"
        ))),
    }
}

fn splice_model<T>(
    existing: Vec<T>,
    spec: &Value,
    incoming: Vec<T>,
) -> Result<Vec<T>, ModifierError> {
    let mode = list_mode(spec)?;
    let next = match mode {
        ModelList::ReplaceAll => incoming,
        ModelList::Append => {
            let mut list = existing;
            list.extend(incoming);
            list
        }
        ModelList::Insert(offset) => {
            if offset > existing.len() {
                return Err(ModifierError::Message(
                    "list offset is out of bounds".into(),
                ));
            }
            let mut list = existing;
            for (index, value) in incoming.into_iter().enumerate() {
                list.insert(offset + index, value);
            }
            list
        }
        ModelList::ReplaceSection { offset, size } => {
            if offset > existing.len() || offset + size > existing.len() {
                return Err(ModifierError::Message(
                    "list offset is out of bounds".into(),
                ));
            }
            let mut list = existing;
            list.splice(offset..offset + size, incoming);
            list
        }
    };
    if next.len() > components::CustomModelData::MAX {
        return Err(ModifierError::Message(
            "custom model data list is too long".into(),
        ));
    }
    Ok(next)
}

fn apply_copy_name(
    stack: &mut Stack,
    modifier: &Value,
    scene: &Scene<'_>,
) -> Result<(), ModifierError> {
    let source = copy_source(modifier)?;
    if source != "block_entity" || !scene.block_entity_param {
        return Ok(());
    }
    let Some(nbt) = scene.block_nbt.as_ref() else {
        return Ok(());
    };
    let name = nbt
        .get("custom_name")
        .or_else(|| nbt.get("CustomName"))
        .map(|tag| tag_to_json(tag).to_string());
    let mut extra = extra_of(*stack);
    extra.custom_name = name;
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_copy_name(value: &Value) -> Result<(), ModifierError> {
    copy_source(value).map(|_| ())
}

fn copy_source(value: &Value) -> Result<String, ModifierError> {
    let source = field(value, "source")?
        .as_str()
        .ok_or(ModifierError::Syntax)?;
    let source = args::resource_name(source);
    let source = bare(&source).to_owned();
    if matches!(
        source.as_str(),
        "block_entity"
            | "this"
            | "attacker"
            | "direct_attacker"
            | "attacking_player"
            | "target_entity"
            | "interacting_entity"
    ) {
        Ok(source)
    } else {
        Err(ModifierError::Message(format!(
            "unsupported name source {source}"
        )))
    }
}

enum HeldItems {
    Container,
    Bundle,
    Charged,
}

fn held_items(value: &Value) -> Result<HeldItems, ModifierError> {
    let name = field(value, "component")?
        .as_str()
        .ok_or(ModifierError::Syntax)?;
    let name = args::resource_name(name);
    match bare(&name) {
        "container" => Ok(HeldItems::Container),
        "bundle_contents" => Ok(HeldItems::Bundle),
        "charged_projectiles" => Ok(HeldItems::Charged),
        other => Err(ModifierError::Message(format!(
            "unsupported container component {other}"
        ))),
    }
}

enum DataProvider {
    BlockEntity,
    /// Именованная сущность контекста. У команды её NBT нет, копирование
    /// ничего не меняет.
    Entity,
    Storage(String),
}

enum CopyMode {
    Replace,
    Append,
    Merge,
}

struct CopyOp {
    source: Vec<snbt::Step>,
    target: Vec<snbt::Step>,
    mode: CopyMode,
}

fn apply_copy_custom_data(
    stack: &mut Stack,
    modifier: &Value,
    scene: &Scene<'_>,
) -> Result<(), ModifierError> {
    let Some(source) = custom_data_source(modifier, scene)? else {
        return Ok(());
    };
    let ops = copy_ops(modifier)?;
    let mut extra = extra_of(*stack);
    let mut root = Tag::Compound(
        extra
            .custom_data
            .as_deref()
            .and_then(crate::stack_nbt::net_to_compound)
            .unwrap_or_default(),
    );
    let source = Tag::Compound(source);
    let mut touched = false;
    for op in &ops {
        let found = matching_tags(&source, &op.source);
        if found.is_empty() {
            continue;
        }
        touched = true;
        match op.mode {
            CopyMode::Replace => {
                let last = found
                    .last()
                    .cloned()
                    .unwrap_or(Tag::Compound(Default::default()));
                snbt::set_path(&mut root, &op.target, last).map_err(copy_path_error)?;
            }
            CopyMode::Append => {
                edit_targets(&mut root, &op.target, &Tag::List(Vec::new()), &mut |node| {
                    if let Tag::List(list) = node {
                        list.extend(found.iter().cloned());
                    }
                })?
            }
            CopyMode::Merge => edit_targets(
                &mut root,
                &op.target,
                &Tag::Compound(Default::default()),
                &mut |node| {
                    if let Tag::Compound(dst) = node {
                        for tag in &found {
                            if let Tag::Compound(src) = tag {
                                merge_compound(dst, src);
                            }
                        }
                    }
                },
            )?,
        }
    }
    if touched {
        let Tag::Compound(map) = root else {
            return Err(ModifierError::Syntax);
        };
        extra.custom_data = if map.is_empty() {
            None
        } else {
            Some(crate::stack_nbt::compound_to_net(&map))
        };
        stack.extra = components::intern(extra);
    }
    Ok(())
}

fn check_copy_custom_data(value: &Value) -> Result<(), ModifierError> {
    let _ = data_provider(field(value, "source")?)?;
    let _ = copy_ops(value)?;
    Ok(())
}

fn custom_data_source(
    modifier: &Value,
    scene: &Scene<'_>,
) -> Result<Option<chunkwake_world::nbt::Compound>, ModifierError> {
    match data_provider(field(modifier, "source")?)? {
        DataProvider::BlockEntity => {
            if !scene.block_entity_param {
                return Ok(None);
            }
            Ok(scene.block_nbt.clone())
        }
        DataProvider::Entity => Ok(None),
        DataProvider::Storage(id) => {
            let Some(plan) = scene.plan else {
                return Ok(None);
            };
            Ok(Some(crate::play::command_storage::command_storage_get(
                plan, &id,
            )))
        }
    }
}

fn data_provider(value: &Value) -> Result<DataProvider, ModifierError> {
    let kind = type_name(value);
    let kind = bare(&kind);
    match kind {
        "context" => {
            let target = field(value, "target")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            let target = args::resource_name(target);
            let target = bare(&target);
            match target {
                "block_entity" => Ok(DataProvider::BlockEntity),
                "this" | "attacker" | "direct_attacker" | "attacking_player" | "target_entity"
                | "interacting_entity" => Ok(DataProvider::Entity),
                other => Err(ModifierError::Message(format!(
                    "unsupported nbt source {other}"
                ))),
            }
        }
        "storage" => {
            let id = field(value, "source")?
                .as_str()
                .ok_or(ModifierError::Syntax)?;
            let id = crate::play::command_storage::storage_id(id).ok_or(ModifierError::Syntax)?;
            Ok(DataProvider::Storage(id))
        }
        other => Err(ModifierError::Message(format!(
            "unsupported nbt provider {other}"
        ))),
    }
}

fn copy_ops(value: &Value) -> Result<Vec<CopyOp>, ModifierError> {
    let list = field(value, "ops")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let mut ops = Vec::new();
    for op in list {
        let source = field(op, "source")?.as_str().ok_or(ModifierError::Syntax)?;
        let target = field(op, "target")?.as_str().ok_or(ModifierError::Syntax)?;
        let mode = field(op, "op")?.as_str().ok_or(ModifierError::Syntax)?;
        let mode = match mode {
            "replace" => CopyMode::Replace,
            "append" => CopyMode::Append,
            "merge" => CopyMode::Merge,
            other => {
                return Err(ModifierError::Message(format!(
                    "unsupported custom data op {other}"
                )));
            }
        };
        ops.push(CopyOp {
            source: snbt::parse_path(source).ok_or(ModifierError::Syntax)?,
            target: snbt::parse_path(target).ok_or(ModifierError::Syntax)?,
            mode,
        });
    }
    Ok(ops)
}

fn matching_tags(root: &Tag, path: &[snbt::Step]) -> Vec<Tag> {
    let mut out = Vec::new();
    walk_matches(root, path, &mut out);
    out
}

fn walk_matches(cur: &Tag, path: &[snbt::Step], out: &mut Vec<Tag>) {
    let Some((step, rest)) = path.split_first() else {
        out.push(cur.clone());
        return;
    };
    match step {
        snbt::Step::Key(key) => {
            let Some(next) = cur.as_compound().and_then(|map| map.get(key)) else {
                return;
            };
            walk_matches(next, rest, out);
        }
        snbt::Step::Index(index) => {
            let Some(list) = cur.as_list() else {
                return;
            };
            let Some(at) = list_slot(list.len(), *index, false) else {
                return;
            };
            let Some(next) = list.get(at) else {
                return;
            };
            walk_matches(next, rest, out);
        }
        snbt::Step::All => {
            let Some(list) = cur.as_list() else {
                return;
            };
            for item in list {
                walk_matches(item, rest, out);
            }
        }
    }
}

fn edit_targets(
    cur: &mut Tag,
    path: &[snbt::Step],
    create: &Tag,
    edit: &mut dyn FnMut(&mut Tag),
) -> Result<(), ModifierError> {
    let Some((step, rest)) = path.split_first() else {
        edit(cur);
        return Ok(());
    };
    match step {
        snbt::Step::Key(key) => {
            let Tag::Compound(map) = cur else {
                return Err(copy_path_error(snbt::EditError::Type));
            };
            if !map.contains_key(key) {
                map.insert(key.clone(), path_shell(rest, create));
            }
            let child = map.get_mut(key).expect("key was just inserted");
            if rest.is_empty() {
                edit(child);
                Ok(())
            } else {
                edit_targets(child, rest, create, edit)
            }
        }
        snbt::Step::Index(index) => {
            let Tag::List(list) = cur else {
                return Err(copy_path_error(snbt::EditError::Type));
            };
            let at = list_slot(list.len(), *index, true)
                .ok_or_else(|| copy_path_error(snbt::EditError::Missing))?;
            if at == list.len() {
                list.push(path_shell(rest, create));
            }
            let child = list.get_mut(at).expect("index is inside the list");
            if rest.is_empty() {
                edit(child);
                Ok(())
            } else {
                edit_targets(child, rest, create, edit)
            }
        }
        snbt::Step::All => {
            let Tag::List(list) = cur else {
                return Err(copy_path_error(snbt::EditError::Type));
            };
            if rest.is_empty() {
                for item in list {
                    edit(item);
                }
                return Ok(());
            }
            for item in list {
                edit_targets(item, rest, create, edit)?;
            }
            Ok(())
        }
    }
}

fn path_shell(rest: &[snbt::Step], create: &Tag) -> Tag {
    match rest.first() {
        None => create.clone(),
        Some(snbt::Step::Key(_)) => Tag::Compound(Default::default()),
        Some(snbt::Step::Index(_) | snbt::Step::All) => Tag::List(Vec::new()),
    }
}

fn list_slot(len: usize, index: i32, allow_end: bool) -> Option<usize> {
    let at = if index < 0 { len as i32 + index } else { index };
    if at < 0 {
        return None;
    }
    let at = at as usize;
    if at < len || (allow_end && at == len) {
        Some(at)
    } else {
        None
    }
}

fn copy_path_error(_: snbt::EditError) -> ModifierError {
    ModifierError::Message("custom data path cannot be written".into())
}

fn apply_set_contents(
    stack: &mut Stack,
    modifier: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<(), ModifierError> {
    let kind = held_items(modifier)?;
    let entries = field(modifier, "entries")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let mut rolled = Vec::new();
    for entry in entries {
        rolled.extend(roll_content_entry(entry, ids, item_name, roots, scene, depth)?.stacks);
    }
    if rolled.len() > 256 {
        return Err(ModifierError::Message(
            "container contents are too long".into(),
        ));
    }
    let mut extra = extra_of(*stack);
    match kind {
        HeldItems::Container => extra.container = rolled.into_iter().map(Some).collect(),
        HeldItems::Bundle => extra.bundle = rolled,
        HeldItems::Charged => extra.charged = rolled,
    }
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_set_contents(
    value: &Value,
    ids: &HashMap<String, i32>,
    roots: &[PathBuf],
    depth: u32,
) -> Result<(), ModifierError> {
    let _ = held_items(value)?;
    let entries = field(value, "entries")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    if entries.len() > 256 {
        return Err(ModifierError::Message(
            "container contents are too long".into(),
        ));
    }
    for entry in entries {
        check_content_entry(entry, ids, roots, depth)?;
    }
    Ok(())
}

struct Expanded {
    /// Условие записи выполнено. `alternatives` берёт первую такую,
    /// `sequence` останавливается на первой ложной.
    ok: bool,
    stacks: Vec<Stack>,
}

fn roll_content_entry(
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Expanded, ModifierError> {
    if depth > MAX_DEPTH {
        return Err(ModifierError::Message(
            "item modifier is nested too deeply".into(),
        ));
    }
    let kind = type_name(entry);
    let kind = bare(&kind);
    if !matches!(
        kind,
        "group" | "alternatives" | "sequence" | "empty" | "item" | "tag" | "loot_table"
    ) {
        return Err(ModifierError::Message(format!(
            "unsupported loot entry {kind}"
        )));
    }
    if !conditions_pass(scene, entry, roots)? {
        return Ok(Expanded {
            ok: false,
            stacks: Vec::new(),
        });
    }
    match kind {
        "empty" => Ok(Expanded {
            ok: true,
            stacks: Vec::new(),
        }),
        "item" => {
            let id = item_id(ids, field(entry, "name")?)?;
            let stacks = one_stack(
                Stack::new(id, 1),
                entry,
                ids,
                item_name,
                roots,
                scene,
                depth,
            )?;
            Ok(Expanded { ok: true, stacks })
        }
        "tag" => roll_tag_entry(entry, ids, item_name, roots, scene, depth),
        "loot_table" => roll_loot_table_entry(entry, ids, item_name, roots, scene, depth),
        "group" => roll_group(entry, ids, item_name, roots, scene, depth),
        "alternatives" => roll_alternatives(entry, ids, item_name, roots, scene, depth),
        "sequence" => roll_sequence(entry, ids, item_name, roots, scene, depth),
        _ => unreachable!(),
    }
}

fn one_stack(
    stack: Stack,
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Vec<Stack>, ModifierError> {
    let stack = match entry.get("functions") {
        Some(functions) => apply_stack(stack, functions, ids, item_name, roots, scene, depth + 1)?,
        None => Some(stack),
    };
    Ok(stack.filter(|stack| stack.count > 0).into_iter().collect())
}

fn roll_tag_entry(
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Expanded, ModifierError> {
    let names = tag_item_names(field(entry, "items")?, ids, scene)?;
    let expand = match entry.get("expand") {
        Some(Value::Bool(expand)) => *expand,
        Some(_) => return Err(ModifierError::Syntax),
        None => false,
    };
    let chosen = if expand {
        names
    } else if names.is_empty() {
        Vec::new()
    } else {
        let index = scene.rng.below(names.len() as i32) as usize;
        vec![names[index].clone()]
    };
    let mut stacks = Vec::new();
    for name in chosen {
        let id = known_item(ids, &name)?;
        stacks.extend(one_stack(
            Stack::new(id, 1),
            entry,
            ids,
            item_name,
            roots,
            scene,
            depth,
        )?);
    }
    Ok(Expanded { ok: true, stacks })
}

fn tag_item_names(
    items: &Value,
    ids: &HashMap<String, i32>,
    scene: &Scene<'_>,
) -> Result<Vec<String>, ModifierError> {
    match items {
        Value::String(token) => one_holder(token, ids, scene),
        Value::Array(list) => {
            let mut names = Vec::new();
            for item in list {
                let token = item.as_str().ok_or(ModifierError::Syntax)?;
                names.extend(one_holder(token, ids, scene)?);
            }
            Ok(names)
        }
        _ => Err(ModifierError::Syntax),
    }
}

fn one_holder(
    token: &str,
    ids: &HashMap<String, i32>,
    scene: &Scene<'_>,
) -> Result<Vec<String>, ModifierError> {
    if let Some(tag) = token.strip_prefix('#') {
        let tag = args::resource_name(tag);
        let Some(plan) = scene.plan else {
            return Err(ModifierError::Message("item tag is unavailable".into()));
        };
        let Some(set) = plan.survival.item_tags.get(&tag) else {
            return Err(ModifierError::Message(format!("unknown item tag {tag}")));
        };
        let mut names: Vec<String> = set.iter().map(|n| n.to_string()).collect();
        names.sort();
        return Ok(names);
    }
    let name = args::resource_name(token);
    known_item(ids, &name)?;
    Ok(vec![name])
}

fn known_item(ids: &HashMap<String, i32>, name: &str) -> Result<i32, ModifierError> {
    let name = args::resource_name(name);
    ids.get(&name)
        .copied()
        .ok_or(ModifierError::Message(format!("unsupported item {name}")))
}

fn roll_loot_table_entry(
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Expanded, ModifierError> {
    let sources = loot_table_sources(field(entry, "value")?)?;
    let expand = match entry.get("expand") {
        Some(Value::Bool(expand)) => *expand,
        Some(_) => return Err(ModifierError::Syntax),
        None => false,
    };
    let chosen: Vec<&LootTableSource<'_>> = if expand || sources.len() <= 1 {
        sources.iter().collect()
    } else {
        let index = scene.rng.below(sources.len() as i32) as usize;
        vec![&sources[index]]
    };
    let mut stacks = Vec::new();
    for source in chosen {
        let rolled = match source {
            LootTableSource::Named(name) => {
                let Some(plan) = scene.plan else {
                    return Err(ModifierError::Message("loot table is unavailable".into()));
                };
                roll_loaded_table(
                    &plan.survival.loot,
                    name,
                    ids,
                    item_name,
                    roots,
                    scene,
                    depth,
                )?
            }
            LootTableSource::Inline(value) => {
                let mut loot = chunkwake_data::world::BlockLoot::default();
                let key = "minecraft:chunkwake/inline";
                loot.tables.insert(key.to_owned(), (*value).clone());
                roll_loaded_table(&loot, key, ids, item_name, roots, scene, depth)?
            }
        };
        for stack in rolled {
            stacks.extend(one_stack(
                stack, entry, ids, item_name, roots, scene, depth,
            )?);
        }
    }
    Ok(Expanded { ok: true, stacks })
}

enum LootTableSource<'a> {
    Named(String),
    Inline(&'a Value),
}

fn loot_table_sources(value: &Value) -> Result<Vec<LootTableSource<'_>>, ModifierError> {
    match value {
        Value::String(token) => Ok(vec![named_loot_table(token)?]),
        Value::Object(_) => Ok(vec![LootTableSource::Inline(value)]),
        Value::Array(list) => {
            let mut sources = Vec::new();
            for item in list {
                match item {
                    Value::String(token) => sources.push(named_loot_table(token)?),
                    Value::Object(_) => sources.push(LootTableSource::Inline(item)),
                    _ => return Err(ModifierError::Syntax),
                }
            }
            Ok(sources)
        }
        _ => Err(ModifierError::Syntax),
    }
}

fn named_loot_table(token: &str) -> Result<LootTableSource<'static>, ModifierError> {
    if token.starts_with('#') {
        return Err(ModifierError::Message("unsupported loot table tag".into()));
    }
    let name = args::resource_name(token);
    if name == "minecraft:" {
        return Err(ModifierError::Syntax);
    }
    Ok(LootTableSource::Named(name))
}

fn check_loot_table_value(value: &Value) -> Result<(), ModifierError> {
    match value {
        Value::String(token) => named_loot_table(token).map(|_| ()),
        Value::Object(_) => Ok(()),
        Value::Array(list) => {
            for item in list {
                match item {
                    Value::String(token) => {
                        named_loot_table(token)?;
                    }
                    Value::Object(_) => {}
                    _ => return Err(ModifierError::Syntax),
                }
            }
            Ok(())
        }
        _ => Err(ModifierError::Syntax),
    }
}

fn roll_loaded_table(
    loot: &chunkwake_data::world::BlockLoot,
    name: &str,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Vec<Stack>, ModifierError> {
    if loot.table(name).is_none() {
        return Err(ModifierError::Message(format!("unknown loot table {name}")));
    }
    let state = scene.block_state;
    let plan = scene.plan;
    let tool_name = scene.tool.map(|stack| item_name(stack.item));
    let tool_extra = scene.tool.map(|stack| stack.extra).unwrap_or(0);
    let prop = |key: &str| {
        let state = state?;
        let plan = plan?;
        plan.survival.placement.prop(state, key).map(str::to_owned)
    };
    let level = |enchant: &str| components::stack_level(tool_extra, enchant);
    let smelt = |item: &str| {
        let plan = plan?;
        let id = plan.item_id(item)?;
        let cooked = plan.survival.recipes.cooking(0, id)?;
        Some(plan.item_name(cooked.result.0).to_owned())
    };
    let ctx = crate::loot::Ctx {
        prop: &prop,
        table: name,
        block: "",
        tool: tool_name.as_deref(),
        level: &level,
        entity: None,
        killed_by_player: false,
        smelt: &smelt,
        tagged: &|_| false,
        location: &|_| false,
    };
    let mut rng = rand::thread_rng();
    let drops = crate::loot::roll_with(
        loot,
        &ctx,
        &mut rng,
        &mut |function, item, count, damage, extra| {
            apply_table_function(
                function, item, count, damage, extra, ids, item_name, roots, scene, depth,
            )
        },
    );
    let mut stacks = Vec::new();
    for drop in drops {
        if drop.count <= 0 {
            continue;
        }
        let id = known_item(ids, &drop.name)?;
        let mut stack = Stack::new(id, drop.count);
        stack.damage = drop.damage;
        stack.extra = drop.extra;
        stacks.push(stack);
    }
    Ok(stacks)
}

#[allow(clippy::too_many_arguments)]
fn apply_table_function(
    function: &Value,
    name: &str,
    count: i32,
    damage: i32,
    extra: u32,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> (String, i32, i32, u32) {
    let keep = (name.to_owned(), count, damage, extra);
    let Ok(id) = known_item(ids, name) else {
        return keep;
    };
    let mut stack = Stack::new(id, count.max(0));
    stack.damage = damage;
    stack.extra = extra;
    let mut function = function.clone();
    if let Some(object) = function.as_object_mut() {
        object.remove("condition");
        object.remove("conditions");
    }
    match apply_stack(stack, &function, ids, item_name, roots, scene, depth + 1) {
        Ok(Some(stack)) => (
            item_name(stack.item),
            stack.count,
            stack.damage,
            stack.extra,
        ),
        Ok(None) => (name.to_owned(), 0, damage, extra),
        Err(_) => keep,
    }
}

fn roll_group(
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Expanded, ModifierError> {
    let mut ok = false;
    let mut stacks = Vec::new();
    for child in entry_children(entry)? {
        let expanded = roll_content_entry(child, ids, item_name, roots, scene, depth + 1)?;
        ok |= expanded.ok;
        stacks.extend(expanded.stacks);
    }
    Ok(Expanded { ok, stacks })
}

fn roll_alternatives(
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Expanded, ModifierError> {
    for child in entry_children(entry)? {
        let expanded = roll_content_entry(child, ids, item_name, roots, scene, depth + 1)?;
        if expanded.ok {
            return Ok(expanded);
        }
    }
    Ok(Expanded {
        ok: false,
        stacks: Vec::new(),
    })
}

fn roll_sequence(
    entry: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Expanded, ModifierError> {
    let mut stacks = Vec::new();
    for child in entry_children(entry)? {
        let expanded = roll_content_entry(child, ids, item_name, roots, scene, depth + 1)?;
        if !expanded.ok {
            return Ok(Expanded { ok: false, stacks });
        }
        stacks.extend(expanded.stacks);
    }
    Ok(Expanded { ok: true, stacks })
}

fn entry_children(entry: &Value) -> Result<&Vec<Value>, ModifierError> {
    field(entry, "children")?
        .as_array()
        .ok_or(ModifierError::Syntax)
}

fn check_content_entry(
    entry: &Value,
    ids: &HashMap<String, i32>,
    roots: &[PathBuf],
    depth: u32,
) -> Result<(), ModifierError> {
    if depth > MAX_DEPTH {
        return Err(ModifierError::Message(
            "item modifier is nested too deeply".into(),
        ));
    }
    check_conditions(entry, roots)?;
    let kind = type_name(entry);
    let kind = bare(&kind);
    match kind {
        "empty" => Ok(()),
        "item" => {
            item_id(ids, field(entry, "name")?)?;
            check_entry_functions(entry, ids, roots, depth)
        }
        "loot_table" => {
            check_loot_table_value(field(entry, "value")?)?;
            if let Some(expand) = entry.get("expand")
                && !expand.is_boolean()
            {
                return Err(ModifierError::Syntax);
            }
            check_entry_functions(entry, ids, roots, depth)
        }
        "tag" => {
            check_tag_items(field(entry, "items")?, ids)?;
            if let Some(expand) = entry.get("expand")
                && !expand.is_boolean()
            {
                return Err(ModifierError::Syntax);
            }
            check_entry_functions(entry, ids, roots, depth)
        }
        "group" | "alternatives" | "sequence" => {
            for child in entry_children(entry)? {
                check_content_entry(child, ids, roots, depth + 1)?;
            }
            Ok(())
        }
        other => Err(ModifierError::Message(format!(
            "unsupported loot entry {other}"
        ))),
    }
}

fn check_entry_functions(
    entry: &Value,
    ids: &HashMap<String, i32>,
    roots: &[PathBuf],
    depth: u32,
) -> Result<(), ModifierError> {
    if let Some(functions) = entry.get("functions") {
        validate(functions, ids, roots, depth + 1)?;
    }
    Ok(())
}

fn check_tag_items(items: &Value, ids: &HashMap<String, i32>) -> Result<(), ModifierError> {
    match items {
        Value::String(token) => check_holder(token, ids),
        Value::Array(list) => {
            for item in list {
                check_holder(item.as_str().ok_or(ModifierError::Syntax)?, ids)?;
            }
            Ok(())
        }
        _ => Err(ModifierError::Syntax),
    }
}

fn check_holder(token: &str, ids: &HashMap<String, i32>) -> Result<(), ModifierError> {
    if token.starts_with('#') {
        let tag = args::resource_name(token.trim_start_matches('#'));
        if tag.len() <= "minecraft:".len() {
            return Err(ModifierError::Syntax);
        }
        return Ok(());
    }
    known_item(ids, token).map(|_| ())
}

fn apply_modify_contents(
    stack: &mut Stack,
    modifier: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<(), ModifierError> {
    let kind = held_items(modifier)?;
    let inner = field(modifier, "modifier")?;
    let mut extra = extra_of(*stack);
    match kind {
        HeldItems::Container => {
            let mut next = Vec::new();
            for slot in extra.container {
                if let Some(item) = slot
                    && let Some(item) =
                        apply_stack(item, inner, ids, item_name, roots, scene, depth + 1)?
                {
                    next.push(Some(item));
                }
            }
            extra.container = next;
        }
        HeldItems::Bundle => {
            extra.bundle = keep_modified(extra.bundle, inner, ids, item_name, roots, scene, depth)?;
        }
        HeldItems::Charged => {
            extra.charged =
                keep_modified(extra.charged, inner, ids, item_name, roots, scene, depth)?;
        }
    }
    stack.extra = components::intern(extra);
    Ok(())
}

fn keep_modified(
    items: Vec<Stack>,
    modifier: &Value,
    ids: &HashMap<String, i32>,
    item_name: &dyn Fn(i32) -> String,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
    depth: u32,
) -> Result<Vec<Stack>, ModifierError> {
    let mut next = Vec::new();
    for item in items {
        if let Some(item) = apply_stack(item, modifier, ids, item_name, roots, scene, depth + 1)? {
            next.push(item);
        }
    }
    Ok(next)
}

fn check_modify_contents(
    value: &Value,
    ids: &HashMap<String, i32>,
    roots: &[PathBuf],
    depth: u32,
) -> Result<(), ModifierError> {
    let _ = held_items(value)?;
    validate(field(value, "modifier")?, ids, roots, depth + 1)
}

fn apply_banner(stack: &mut Stack, modifier: &Value) -> Result<(), ModifierError> {
    let patterns = banner_layers(modifier)?;
    let append = modifier
        .get("append")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut extra = extra_of(*stack);
    if append {
        extra.banner_patterns.extend(patterns);
    } else {
        extra.banner_patterns = patterns;
    }
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_banner(value: &Value) -> Result<(), ModifierError> {
    banner_layers(value).map(|_| ())
}

fn banner_layers(value: &Value) -> Result<Vec<(i32, i32)>, ModifierError> {
    let list = field(value, "patterns")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let mut out = Vec::new();
    for layer in list {
        let pattern = layer
            .get("pattern")
            .and_then(Value::as_str)
            .ok_or(ModifierError::Syntax)?;
        let pattern = args::resource_name(pattern);
        let pattern = components::banner_pattern_id(&pattern)
            .ok_or_else(|| ModifierError::Message(format!("unsupported pattern {pattern}")))?;
        let color = layer
            .get("color")
            .and_then(Value::as_str)
            .ok_or(ModifierError::Syntax)?;
        let color = color.rsplit(':').next().unwrap_or(color);
        let color = components::DYE_COLORS
            .iter()
            .position(|name| *name == color)
            .ok_or_else(|| ModifierError::Message(format!("unsupported dye {color}")))?
            as i32;
        out.push((pattern, color));
    }
    Ok(out)
}

fn apply_attributes(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let mods = attribute_modifiers(modifier, Some(scene))?;
    let replace = modifier
        .get("replace")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut extra = extra_of(*stack);
    if replace {
        extra.attribute_modifiers = mods;
    } else {
        extra
            .attribute_modifiers
            .retain(|have| !mods.iter().any(|add| add.id == have.id));
        extra.attribute_modifiers.extend(mods);
    }
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_attributes(value: &Value) -> Result<(), ModifierError> {
    attribute_modifiers(value, None).map(|_| ())
}

fn attribute_modifiers(
    value: &Value,
    scene: Option<&mut Scene<'_>>,
) -> Result<Vec<components::AttributeModifier>, ModifierError> {
    let list = field(value, "modifiers")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let mut scene = scene;
    let mut out = Vec::new();
    for modifier in list {
        let attribute = modifier
            .get("attribute")
            .and_then(Value::as_str)
            .ok_or(ModifierError::Syntax)?;
        let id = modifier
            .get("id")
            .and_then(Value::as_str)
            .ok_or(ModifierError::Syntax)?;
        let amount = match modifier.get("amount") {
            Some(amount) => match scene.as_mut() {
                Some(scene) => loot_eval::number(scene, amount).map_err(lift)?,
                None => {
                    loot_eval::check_number(amount).map_err(lift)?;
                    0.0
                }
            },
            None => return Err(ModifierError::Syntax),
        };
        let operation = modifier
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("add_value");
        if !matches!(
            operation,
            "add_value" | "add_multiplied_base" | "add_multiplied_total"
        ) {
            return Err(ModifierError::Message(format!(
                "unsupported attribute operation {operation}"
            )));
        }
        let slot = modifier
            .get("slot")
            .and_then(Value::as_str)
            .filter(|slot| *slot != "any")
            .map(str::to_owned);
        out.push(components::AttributeModifier {
            attribute: args::resource_name(attribute),
            id: args::resource_name(id),
            amount_bits: amount.to_bits(),
            operation: operation.to_owned(),
            slot,
            display: components::ModifierDisplay::Default,
        });
    }
    Ok(out)
}

fn apply_custom_data(stack: &mut Stack, modifier: &Value) -> Result<(), ModifierError> {
    let tag = field(modifier, "tag")?;
    let Tag::Compound(src) = json_to_tag(tag) else {
        return Err(ModifierError::Syntax);
    };
    let mut extra = extra_of(*stack);
    let mut dst = extra
        .custom_data
        .as_deref()
        .and_then(crate::stack_nbt::net_to_compound)
        .unwrap_or_default();
    merge_compound(&mut dst, &src);
    extra.custom_data = if dst.is_empty() {
        None
    } else {
        Some(crate::stack_nbt::compound_to_net(&dst))
    };
    stack.extra = components::intern(extra);
    Ok(())
}

fn merge_compound(dst: &mut chunkwake_world::nbt::Compound, src: &chunkwake_world::nbt::Compound) {
    for (key, value) in src {
        if let (Some(Tag::Compound(_)), Tag::Compound(nested)) = (dst.get(key), value) {
            let nested = nested.clone();
            if let Some(Tag::Compound(old)) = dst.get_mut(key) {
                merge_compound(old, &nested);
            }
        } else {
            dst.insert(key.clone(), value.clone());
        }
    }
}

fn apply_loot_table(stack: &mut Stack, modifier: &Value) -> Result<(), ModifierError> {
    let (name, seed) = loot_table_of(modifier)?;
    let tag = Tag::Compound(chunkwake_world::nbt::Compound::from([
        ("loot_table".into(), Tag::String(name)),
        ("seed".into(), Tag::Long(seed)),
    ]));
    let mut extra = extra_of(*stack);
    extra.container_loot = Some(snbt::format_tag(&tag));
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_loot_table(value: &Value) -> Result<(), ModifierError> {
    loot_table_of(value).map(|_| ())
}

fn loot_table_of(value: &Value) -> Result<(String, i64), ModifierError> {
    let name = field(value, "name")?
        .as_str()
        .ok_or(ModifierError::Syntax)?;
    let seed = match value.get("seed") {
        Some(seed) => seed.as_i64().ok_or(ModifierError::Syntax)?,
        None => 0,
    };
    Ok((args::resource_name(name), seed))
}

/// `DyeColor.textureDiffuseColor`: кожа красится этими RGB, не цветом фейерверка.
const DYE_TEXTURE: [i32; 16] = [
    16_383_998, 16_351_261, 13_061_821, 3_847_130, 16_701_501, 8_439_583, 15_961_002, 4_673_362,
    10_329_495, 1_481_884, 8_991_416, 3_949_738, 8_606_770, 6_192_150, 11_546_150, 1_908_001,
];

fn apply_random_dyes(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let count = number_int(scene, field(modifier, "number_of_dyes")?)?.clamp(0, 64);
    if count == 0 {
        return Ok(());
    }
    let mut picks = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let index = scene.rng.below(DYE_TEXTURE.len() as i32) as usize;
        picks.push(DYE_TEXTURE[index]);
    }
    let mut extra = extra_of(*stack);
    extra.dyed_color = mix_dyes(extra.dyed_color, &picks);
    stack.extra = components::intern(extra);
    Ok(())
}

/// Смешивание как в `DyedItemColor.applyDyes`: уже лежащий цвет — сырые байты,
/// новый краситель — `textureDiffuseColor / 255` и обратно в байт.
fn mix_dyes(existing: Option<i32>, picks: &[i32]) -> Option<i32> {
    let mut sum = [0i32; 3];
    let mut max_sum = 0i32;
    let mut n = 0i32;
    let mut push = |rgb: [i32; 3]| {
        max_sum += rgb.into_iter().max().unwrap_or(0);
        sum[0] += rgb[0];
        sum[1] += rgb[1];
        sum[2] += rgb[2];
        n += 1;
    };
    if let Some(color) = existing {
        push([(color >> 16) & 255, (color >> 8) & 255, color & 255]);
    }
    for color in picks {
        push([
            dye_channel(*color, 16),
            dye_channel(*color, 8),
            dye_channel(*color, 0),
        ]);
    }
    if n == 0 {
        return existing;
    }
    let mut rgb = [sum[0] / n, sum[1] / n, sum[2] / n];
    let avg_max = max_sum as f32 / n as f32;
    let max = rgb.into_iter().max().unwrap_or(0);
    if max > 0 {
        for channel in &mut rgb {
            *channel = (*channel as f32 * avg_max / max as f32) as i32;
        }
    }
    Some((rgb[0] << 16) | (rgb[1] << 8) | rgb[2])
}

fn dye_channel(color: i32, shift: u32) -> i32 {
    let byte = ((color >> shift) & 255) as f32 / 255.0;
    (byte * 255.0) as i32
}

fn apply_random_potion(
    stack: &mut Stack,
    modifier: &Value,
    roots: &[PathBuf],
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let names = potion_options(field(modifier, "options")?, roots)?;
    let index = if names.len() == 1 {
        0
    } else {
        scene.rng.below(names.len() as i32) as usize
    };
    let id = components::potion_id(&names[index])
        .ok_or_else(|| ModifierError::Message(format!("unsupported potion {}", names[index])))?;
    let mut extra = extra_of(*stack);
    extra.potion = Some(id);
    extra.potion_color = None;
    extra.potion_effects.clear();
    stack.extra = components::intern(extra);
    Ok(())
}

fn potion_options(options: &Value, roots: &[PathBuf]) -> Result<Vec<String>, ModifierError> {
    let listed = match options {
        Value::String(name) => vec![name.clone()],
        Value::Array(list) => {
            let mut names = Vec::new();
            for name in list {
                names.push(name.as_str().ok_or(ModifierError::Syntax)?.to_owned());
            }
            names
        }
        _ => return Err(ModifierError::Syntax),
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for name in listed {
        if let Some(tag) = name.strip_prefix('#') {
            out.extend(potion_tag(roots, tag, &mut seen)?);
        } else {
            out.push(args::resource_name(&name));
        }
    }
    let mut unique = Vec::new();
    let mut have = HashSet::new();
    for name in out {
        if components::potion_id(&name).is_none() {
            return Err(ModifierError::Message(format!("unsupported potion {name}")));
        }
        if have.insert(name.clone()) {
            unique.push(name);
        }
    }
    if unique.is_empty() {
        return Err(ModifierError::Message("unsupported potion".into()));
    }
    Ok(unique)
}

fn potion_tag(
    roots: &[PathBuf],
    id: &str,
    seen: &mut HashSet<String>,
) -> Result<Vec<String>, ModifierError> {
    let id = args::resource_name(id);
    if !seen.insert(id.clone()) {
        return Ok(Vec::new());
    }
    let Some((namespace, path)) = id.split_once(':') else {
        return Err(ModifierError::Message(format!(
            "unsupported potion tag {id}"
        )));
    };
    if !part_ok(namespace, false) || !part_ok(path, true) {
        return Err(ModifierError::Message(format!(
            "unsupported potion tag {id}"
        )));
    }
    let relative = Path::new("data")
        .join(namespace)
        .join("tags")
        .join("potion")
        .join(format!("{path}.json"));
    let mut values = Vec::new();
    let mut found = false;
    for root in roots.iter().rev() {
        let file = root.join(&relative);
        if !file.is_file() {
            continue;
        }
        found = true;
        let text = std::fs::read_to_string(&file)
            .map_err(|_| ModifierError::Message(format!("could not read potion tag '{id}'")))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|_| ModifierError::Message(format!("invalid potion tag '{id}'")))?;
        if json
            .get("replace")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            values.clear();
        }
        let list = json
            .get("values")
            .and_then(Value::as_array)
            .ok_or(ModifierError::Syntax)?;
        for entry in list {
            let name = entry
                .as_str()
                .or_else(|| entry.get("id").and_then(Value::as_str))
                .ok_or(ModifierError::Syntax)?;
            if let Some(tag) = name.strip_prefix('#') {
                values.extend(potion_tag(roots, tag, seen)?);
            } else {
                values.push(args::resource_name(name));
            }
        }
    }
    if !found {
        return Err(ModifierError::Message(format!(
            "unsupported potion tag {id}"
        )));
    }
    Ok(values)
}

fn apply_copy_components(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
    ids: &HashMap<String, i32>,
) -> Result<(), ModifierError> {
    check_copy_components(modifier)?;
    if !scene.block_entity_param {
        return Err(ModifierError::Message("missing block entity".into()));
    }
    let Some(nbt) = scene.block_nbt.as_ref() else {
        return Ok(());
    };
    let include = component_list(modifier.get("include"))?;
    let exclude = component_list(modifier.get("exclude"))?.unwrap_or_default();
    let want = |key: &str| {
        if exclude.iter().any(|name| name == key) {
            return false;
        }
        include
            .as_ref()
            .is_none_or(|list| list.iter().any(|name| name == key))
    };
    let mut extra = extra_of(*stack);
    if want("minecraft:custom_name")
        && let Some(tag) = nbt.get("custom_name").or_else(|| nbt.get("CustomName"))
    {
        extra.custom_name = Some(tag_to_json(tag).to_string());
    }
    if want("minecraft:note_block_sound")
        && let Some(sound) = nbt.get("note_block_sound").and_then(Tag::as_str)
        && !sound.is_empty()
    {
        extra.note_block_sound = Some(if sound.contains(':') {
            sound.to_owned()
        } else {
            format!("minecraft:{sound}")
        });
    }
    if want("minecraft:profile")
        && let Some(tag) = nbt.get("profile")
        && let Some(profile) = crate::stack_nbt::profile_from_tag(tag)
    {
        extra.profile = Some(profile);
    }
    if want("minecraft:pot_decorations")
        && let Some(tag) = nbt.get("sherds")
        && let Some(sides) = crate::stack_nbt::sherds_from_tag(tag, |name| {
            let name = args::resource_name(name);
            ids.get(&name)
                .copied()
                .or_else(|| scene.plan.and_then(|plan| plan.item_id(&name)))
        })
    {
        extra.pot_decorations = Some(sides);
    }
    let stored = nbt.get("components").and_then(Tag::as_compound);
    if want("minecraft:item_name")
        && let Some(tag) = stored.and_then(|c| c.get("minecraft:item_name"))
    {
        extra.item_name = Some(tag_to_json(tag).to_string());
    }
    if want("minecraft:tooltip_display")
        && let Some(display) = stored
            .and_then(|c| c.get("minecraft:tooltip_display"))
            .and_then(Tag::as_compound)
    {
        extra.hide_tooltip = display
            .get("hide_tooltip")
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0);
    }
    if want("minecraft:rarity")
        && let Some(name) = stored
            .and_then(|c| c.get("minecraft:rarity"))
            .and_then(Tag::as_str)
    {
        extra.rarity = components::RARITY_NAMES
            .iter()
            .position(|&n| n == name)
            .map(|i| i as u8);
    }
    if want("minecraft:banner_patterns")
        && let Some(tag) = nbt.get("patterns")
    {
        extra.banner_patterns = crate::stack_nbt::banner_layers_from_tag(tag);
    }
    if want("minecraft:container") && nbt.get("Items").is_some() {
        extra.container = container_from_block(nbt, scene);
    }
    if want("minecraft:lock")
        && let Some(tag) = nbt.get("lock")
    {
        extra.lock = Some(snbt::format_tag(tag));
    }
    if want("minecraft:container_loot")
        && let Some(table) = nbt.get("LootTable").and_then(Tag::as_str)
    {
        let mut loot = chunkwake_world::nbt::Compound::from([(
            "loot_table".into(),
            Tag::String(table.to_owned()),
        )]);
        if let Some(seed) = nbt.get("LootTableSeed").and_then(Tag::as_i64)
            && seed != 0
        {
            loot.insert("seed".into(), Tag::Long(seed));
        }
        extra.container_loot = Some(snbt::format_tag(&Tag::Compound(loot)));
    }
    if want("minecraft:bees") && (nbt.get("bees").is_some() || nbt.get("Bees").is_some()) {
        extra.bees = crate::stack_nbt::hive_bees_in(nbt);
    }
    stack.extra = components::intern(extra);
    Ok(())
}

fn apply_copy_state(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let (block, properties) = check_copy_state(modifier)?;
    if !scene.block_state_param {
        return Err(ModifierError::Message("missing block state".into()));
    }
    let Some(plan) = scene.plan else {
        return Ok(());
    };
    if plan.survival.placement.default_state(&block).is_none() {
        return Err(ModifierError::Message(format!("unknown block {block}")));
    }
    let Some(state) = scene.block_state else {
        return Ok(());
    };
    let Some(name) = plan.survival.placement.name(state) else {
        return Ok(());
    };
    if args::resource_name(name) != block {
        return Ok(());
    }
    let mut extra = extra_of(*stack);
    let mut pairs = extra.block_state.clone().unwrap_or_default();
    for key in properties {
        if let Some(value) = plan.survival.placement.prop(state, &key) {
            if let Some(slot) = pairs.iter_mut().find(|(name, _)| name == &key) {
                slot.1 = value.to_owned();
            } else {
                pairs.push((key, value.to_owned()));
            }
        }
    }
    extra.block_state = components::block_state_pairs(pairs);
    stack.extra = components::intern(extra);
    Ok(())
}

fn check_copy_state(value: &Value) -> Result<(String, Vec<String>), ModifierError> {
    let block = field(value, "block")?
        .as_str()
        .ok_or(ModifierError::Syntax)?;
    let listed = field(value, "properties")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    let mut properties = Vec::new();
    for entry in listed {
        properties.push(entry.as_str().ok_or(ModifierError::Syntax)?.to_owned());
    }
    Ok((args::resource_name(block), properties))
}

fn check_copy_components(value: &Value) -> Result<(), ModifierError> {
    let source = field(value, "source")?
        .as_str()
        .ok_or(ModifierError::Syntax)?;
    let source = source.strip_prefix("minecraft:").unwrap_or(source);
    if source != "block_entity" {
        return Err(ModifierError::Message(format!(
            "unsupported copy source {source}"
        )));
    }
    component_list(value.get("include"))?;
    component_list(value.get("exclude"))?;
    Ok(())
}

fn component_list(value: Option<&Value>) -> Result<Option<Vec<String>>, ModifierError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let list = value.as_array().ok_or(ModifierError::Syntax)?;
    let mut names = Vec::new();
    for entry in list {
        let name = entry.as_str().ok_or(ModifierError::Syntax)?;
        names.push(args::resource_name(name));
    }
    Ok(Some(names))
}

fn container_from_block(nbt: &chunkwake_world::nbt::Compound, scene: &Scene<'_>) -> Vec<Slot> {
    let mut slots = vec![None; 27];
    let Some(list) = nbt.get("Items").and_then(Tag::as_list) else {
        return slots;
    };
    let item_id = |name: &str| scene.plan.and_then(|plan| plan.item_id(name));
    for entry in list {
        let Some(item) = entry.as_compound() else {
            continue;
        };
        let slot = item.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
        if !(0..27).contains(&slot) {
            continue;
        }
        slots[slot as usize] = crate::stack_nbt::from_nbt(item, item_id);
    }
    slots
}

fn apply_ominous_amplifier(
    stack: &mut Stack,
    modifier: &Value,
    scene: &mut Scene<'_>,
) -> Result<(), ModifierError> {
    let amp = number_int(scene, field(modifier, "amplifier")?)?.clamp(0, 4);
    let mut extra = extra_of(*stack);
    // Ноль — значение предмета по умолчанию, его не пишут.
    extra.ominous_amplifier = Some(amp).filter(|&a| a > 0);
    stack.extra = components::intern(extra);
    Ok(())
}

fn lore_lines(value: &Value) -> Result<Vec<String>, ModifierError> {
    let lines = field(value, "lore")?
        .as_array()
        .ok_or(ModifierError::Syntax)?;
    Ok(lines.iter().map(component_text).collect())
}

fn splice_lines(
    existing: &[String],
    value: &Value,
    lines: Vec<String>,
) -> Result<Vec<String>, ModifierError> {
    let mode = value.get("mode").and_then(Value::as_str).unwrap_or("");
    let offset = value
        .get("offset")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let mut lore = existing.to_vec();
    match mode {
        "replace_all" => Ok(lines),
        "append" => {
            lore.extend(lines);
            Ok(lore)
        }
        "insert" => {
            let at = offset.min(lore.len());
            for (index, line) in lines.into_iter().enumerate() {
                lore.insert(at + index, line);
            }
            Ok(lore)
        }
        "replace_section" => {
            let at = offset.min(lore.len());
            let size = value
                .get("size")
                .and_then(Value::as_i64)
                .map(|n| n.max(0) as usize)
                .unwrap_or(lines.len());
            let end = (at + size).min(lore.len());
            lore.splice(at..end, lines);
            Ok(lore)
        }
        _ => Err(ModifierError::Message(format!(
            "unsupported lore mode {mode}"
        ))),
    }
}

fn enchantments(value: &Value) -> Result<Vec<(i32, i32)>, ModifierError> {
    let map = field(value, "enchantments")?
        .as_object()
        .ok_or(ModifierError::Syntax)?;
    let mut out = Vec::new();
    for (name, level) in map {
        let id = components::enchantment_id(&args::resource_name(name))
            .ok_or_else(|| ModifierError::Message(format!("unsupported enchantment {name}")))?;
        out.push((id, constant_int(level)?));
    }
    Ok(out)
}

fn level_of(levels: &[(i32, i32)], id: i32) -> i32 {
    levels
        .iter()
        .find(|entry| entry.0 == id)
        .map(|entry| entry.1)
        .unwrap_or(0)
}

fn set_level(levels: &mut Vec<(i32, i32)>, id: i32, level: i32) {
    if level < 1 {
        levels.retain(|entry| entry.0 != id);
        return;
    }
    let level = level.min(255);
    if let Some(entry) = levels.iter_mut().find(|entry| entry.0 == id) {
        entry.1 = level;
    } else {
        levels.push((id, level));
    }
}

fn item_id(ids: &HashMap<String, i32>, value: &Value) -> Result<i32, ModifierError> {
    let Some(name) = value.as_str() else {
        return Err(ModifierError::Syntax);
    };
    let name = args::resource_name(name);
    ids.get(&name)
        .copied()
        .ok_or(ModifierError::Message(format!("unsupported item {name}")))
}

fn reference_names(value: &Value) -> Result<Vec<&str>, ModifierError> {
    match field(value, "name")? {
        Value::String(name) => Ok(vec![name.as_str()]),
        Value::Array(names) => {
            let mut out = Vec::new();
            for name in names {
                let Some(name) = name.as_str() else {
                    return Err(ModifierError::Syntax);
                };
                out.push(name);
            }
            Ok(out)
        }
        _ => Err(ModifierError::Syntax),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn name(_: i32) -> String {
        "minecraft:stone".into()
    }

    fn run(stack: Slot, modifier: Value) -> Slot {
        let mut scene = Scene::bare();
        apply(stack, &modifier, &HashMap::new(), &name, &[], &mut scene)
            .unwrap_or_else(|error| panic!("{error:?}"))
    }

    #[test]
    fn set_count_replaces_adds_and_clears() {
        let one = Some(Stack::new(1, 1));
        let counted = run(one, json!({"type": "minecraft:set_count", "count": 4})).unwrap();
        assert_eq!(counted.count, 4);
        let added = run(
            Some(counted),
            json!({"type": "minecraft:set_count", "count": 2, "add": true}),
        )
        .unwrap();
        assert_eq!(added.count, 6);
        assert!(
            run(
                Some(added),
                json!({"type": "minecraft:set_count", "count": 0})
            )
            .is_none()
        );
        assert!(run(None, json!({"type": "minecraft:set_count", "count": 4})).is_none());
    }

    #[test]
    fn random_dyes_picks_a_leather_color() {
        let plain = run(
            Some(Stack::new(1, 1)),
            json!({"type": "minecraft:set_random_dyes", "number_of_dyes": 0}),
        )
        .unwrap();
        assert!(components::get(plain.extra).dyed_color.is_none());
        let dyed = run(
            Some(Stack::new(1, 1)),
            json!({"type": "minecraft:set_random_dyes", "number_of_dyes": 1}),
        )
        .unwrap();
        let color = components::get(dyed.extra).dyed_color.expect("цвет");
        let palette: Vec<i32> = DYE_TEXTURE
            .iter()
            .map(|dye| mix_dyes(None, &[*dye]).unwrap())
            .collect();
        assert!(palette.contains(&color), "{color} {palette:?}");
        let again = run(
            Some(dyed),
            json!({"type": "minecraft:set_random_dyes", "number_of_dyes": 1}),
        )
        .unwrap();
        assert!(components::get(again.extra).dyed_color.is_some());
    }

    #[test]
    fn ominous_amplifier_clamps_to_the_bottle_range() {
        let zero = run(
            Some(Stack::new(1, 1)),
            json!({"type": "minecraft:set_ominous_bottle_amplifier", "amplifier": 0}),
        )
        .unwrap();
        assert_eq!(components::get(zero.extra).ominous_amplifier, None);
        let high = run(
            Some(Stack::new(1, 1)),
            json!({"type": "minecraft:set_ominous_bottle_amplifier", "amplifier": 9}),
        )
        .unwrap();
        assert_eq!(components::get(high.extra).ominous_amplifier, Some(4));
        let low = run(
            Some(Stack::new(1, 1)),
            json!({"type": "minecraft:set_ominous_bottle_amplifier", "amplifier": -3}),
        )
        .unwrap();
        assert_eq!(components::get(low.extra).ominous_amplifier, None);
    }

    #[test]
    fn copy_components_takes_the_block_name() {
        use chunkwake_world::nbt::{Compound, Tag};
        let mut nbt = Compound::new();
        nbt.insert("CustomName".into(), Tag::String("Bin".into()));
        let mut scene = Scene::bare();
        scene.block_entity_param = true;
        scene.block_nbt = Some(nbt);
        let modifier = json!({
            "type": "minecraft:copy_components",
            "source": "block_entity",
            "include": ["minecraft:custom_name"]
        });
        let named = apply(
            Some(Stack::new(1, 1)),
            &modifier,
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let text = components::get(named.extra)
            .custom_name
            .clone()
            .expect("имя");
        assert!(text.contains("Bin"), "{text}");
        let missing = apply(
            Some(Stack::new(1, 1)),
            &modifier,
            &HashMap::new(),
            &name,
            &[],
            &mut Scene::bare(),
        );
        match missing {
            Err(ModifierError::Message(text)) => assert!(text.contains("missing"), "{text}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn head_profile_returns_from_the_skull() {
        use chunkwake_world::nbt::{Compound, Tag};
        let profile = components::ItemProfile {
            name: Some("Ada".into()),
            id: Some(uuid::Uuid::nil()),
            properties: vec![components::ProfileProperty {
                name: "textures".into(),
                value: "abc".into(),
                signature: None,
            }],
            texture: None,
            cape: None,
            elytra: None,
            slim: Some(true),
        };
        let nbt = Compound::from([
            ("profile".into(), crate::stack_nbt::profile_tag(&profile)),
            (
                "note_block_sound".into(),
                Tag::String("block.note_block.harp".into()),
            ),
            (
                "custom_name".into(),
                crate::stack_nbt::json_to_tag(&serde_json::json!({"text": "Ada"})),
            ),
        ]);
        let mut scene = Scene::bare();
        scene.block_entity_param = true;
        scene.block_nbt = Some(nbt);
        let modifier = json!({
            "type": "minecraft:copy_components",
            "source": "block_entity",
            "include": ["minecraft:profile", "minecraft:note_block_sound", "minecraft:custom_name"]
        });
        let head = apply(
            Some(Stack::new(1, 1)),
            &modifier,
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let extra = components::get(head.extra);
        assert_eq!(
            extra.profile.as_ref().map(|p| p.name.clone()),
            Some(Some("Ada".into()))
        );
        assert_eq!(
            extra.profile.as_ref().and_then(|p| p.id),
            Some(uuid::Uuid::nil())
        );
        assert_eq!(extra.profile.as_ref().and_then(|p| p.slim), Some(true));
        assert_eq!(
            extra.note_block_sound.as_deref(),
            Some("minecraft:block.note_block.harp")
        );
        assert!(extra.custom_name.as_deref().unwrap().contains("Ada"));
    }

    #[test]
    fn pot_decorations_return_from_the_pot() {
        use chunkwake_world::nbt::{Compound, Tag};
        let nbt = Compound::from([(
            "sherds".into(),
            Tag::Compound(Compound::from([
                (
                    "back".into(),
                    Tag::String("minecraft:angler_pottery_sherd".into()),
                ),
                (
                    "left".into(),
                    Tag::Compound(Compound::from([(
                        "id".into(),
                        Tag::String("minecraft:brick".into()),
                    )])),
                ),
            ])),
        )]);
        let mut scene = Scene::bare();
        scene.block_entity_param = true;
        scene.block_nbt = Some(nbt);
        let modifier = json!({
            "type": "minecraft:copy_components",
            "source": "block_entity",
            "include": ["minecraft:pot_decorations"]
        });
        let ids = HashMap::from([
            ("minecraft:angler_pottery_sherd".into(), 4),
            ("minecraft:brick".into(), 5),
        ]);
        let pot = apply(
            Some(Stack::new(1, 1)),
            &modifier,
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            components::get(pot.extra).pot_decorations,
            Some([Some(4), Some(5), None, None])
        );
    }

    #[test]
    fn copy_components_keeps_hive_bees() {
        use chunkwake_world::nbt::{Compound, Tag};
        components::set_entity_types(vec!["minecraft:bee".into()]);
        let entity = Compound::from([("id".into(), Tag::String("minecraft:bee".into()))]);
        let occupant = Compound::from([
            ("entity_data".into(), Tag::Compound(entity)),
            ("ticks_in_hive".into(), Tag::Int(4)),
            ("min_ticks_in_hive".into(), Tag::Int(0)),
        ]);
        let nbt = Compound::from([("bees".into(), Tag::List(vec![Tag::Compound(occupant)]))]);
        let mut scene = Scene::bare();
        scene.block_entity_param = true;
        scene.block_nbt = Some(nbt);
        let modifier = json!({
            "type": "minecraft:copy_components",
            "source": "block_entity",
            "include": ["minecraft:bees"]
        });
        let hive = apply(
            Some(Stack::new(1, 1)),
            &modifier,
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let bees = components::get(hive.extra).bees.clone();
        assert_eq!(bees.len(), 1);
        assert_eq!(bees[0].ticks_in_hive, 4);
        let back = crate::stack_nbt::hive_block_nbt(&bees);
        let stored = back
            .get("bees")
            .and_then(Tag::as_list)
            .and_then(|list| list.first())
            .and_then(Tag::as_compound)
            .expect("пчела");
        assert_eq!(
            stored
                .get("entity_data")
                .and_then(Tag::as_compound)
                .and_then(|c| c.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:bee")
        );
    }

    #[test]
    fn copy_state_needs_a_block_state_parameter() {
        let modifier = json!({
            "type": "minecraft:copy_state",
            "block": "minecraft:beehive",
            "properties": ["honey_level"]
        });
        let missing = apply(
            Some(Stack::new(1, 1)),
            &modifier,
            &HashMap::new(),
            &name,
            &[],
            &mut Scene::bare(),
        );
        match missing {
            Err(ModifierError::Message(text)) => {
                assert!(text.contains("missing block state"), "{text}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn stored_component_functions_merge_and_append() {
        let marked = run(
            Some(Stack::new(1, 1)),
            json!({"type": "minecraft:set_custom_data", "tag": {"mark": 1}}),
        )
        .unwrap();
        let both = run(
            Some(marked),
            json!({"type": "minecraft:set_custom_data", "tag": {"extra": 2}}),
        )
        .unwrap();
        let custom = components::get(both.extra).custom_data.clone().unwrap();
        let map = crate::stack_nbt::net_to_compound(&custom).unwrap();
        assert!(map.contains_key("mark"), "{map:?}");
        assert!(map.contains_key("extra"), "{map:?}");

        let armed = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:set_attributes",
                "modifiers": [{
                    "attribute": "minecraft:attack_damage",
                    "id": "minecraft:bonus",
                    "amount": 1.5,
                    "operation": "add_value",
                    "slot": "mainhand"
                }]
            }),
        )
        .unwrap();
        let replaced = run(
            Some(armed),
            json!({
                "type": "minecraft:set_attributes",
                "modifiers": [{
                    "attribute": "minecraft:attack_damage",
                    "id": "minecraft:bonus",
                    "amount": 3
                }]
            }),
        )
        .unwrap();
        let mods = &components::get(replaced.extra).attribute_modifiers;
        assert_eq!(mods.len(), 1);
        assert_eq!(f64::from_bits(mods[0].amount_bits), 3.0);
        assert!(mods[0].slot.is_none());

        let rocket = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:set_fireworks",
                "flight_duration": 2,
                "explosions": [{"shape": "star", "colors": [1], "has_trail": true}]
            }),
        )
        .unwrap();
        let more = run(
            Some(rocket),
            json!({
                "type": "minecraft:set_fireworks",
                "mode": "append",
                "explosions": [{"shape": "creeper", "colors": [2]}]
            }),
        )
        .unwrap();
        let fw = components::get(more.extra).fireworks.clone().unwrap();
        assert_eq!(fw.flight, 2);
        assert_eq!(fw.explosions.len(), 2);
        assert_eq!(fw.explosions[0].shape, 2);
        assert!(fw.explosions[0].trail);
        assert_eq!(fw.explosions[1].shape, 3);

        let chest = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:set_loot_table",
                "name": "chests/spawn_bonus_chest",
                "seed": 4
            }),
        )
        .unwrap();
        let loot = components::get(chest.extra).container_loot.clone().unwrap();
        assert!(
            loot.contains("minecraft:chests/spawn_bonus_chest"),
            "{loot}"
        );
        assert!(loot.contains('4'), "{loot}");
    }

    #[test]
    fn list_sets_count_and_name() {
        let next = run(
            Some(Stack::new(1, 1)),
            json!([
                {"type": "minecraft:set_count", "count": {"type": "minecraft:constant", "value": 3}},
                {"type": "minecraft:set_name", "name": "Ada"}
            ]),
        )
        .unwrap();
        assert_eq!(next.count, 3);
        let extra = components::get(next.extra);
        assert!(extra.custom_name.as_deref().unwrap().contains("Ada"));
    }

    #[test]
    fn loot_fn_toggle_hides_and_shows_a_component() {
        components::install_component_types(&HashMap::from([
            ("minecraft:enchantments".into(), 12),
            ("minecraft:lore".into(), 3),
        ]));
        let hidden = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:toggle_tooltips",
                "toggles": {"minecraft:enchantments": false, "lore": false}
            }),
        )
        .unwrap();
        assert_eq!(components::get(hidden.extra).hidden_components, vec![3, 12]);
        let shown = run(
            Some(hidden),
            json!({
                "type": "minecraft:toggle_tooltips",
                "toggles": {"minecraft:lore": true}
            }),
        )
        .unwrap();
        assert_eq!(components::get(shown.extra).hidden_components, vec![12]);
    }

    #[test]
    fn loot_fn_firework_explosion_keeps_unspecified_fields() {
        let star = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:set_firework_explosion",
                "shape": "star",
                "colors": [255],
                "trail": true
            }),
        )
        .unwrap();
        let explosion = components::get(star.extra).explosion.clone().unwrap();
        assert_eq!(explosion.shape, 2);
        assert_eq!(explosion.colors, vec![255]);
        assert!(explosion.fade.is_empty());
        assert!(explosion.trail);
        assert!(!explosion.twinkle);
        let faded = run(
            Some(star),
            json!({"type": "minecraft:set_firework_explosion", "fade_colors": [7]}),
        )
        .unwrap();
        let explosion = components::get(faded.extra).explosion.clone().unwrap();
        assert_eq!(explosion.shape, 2);
        assert_eq!(explosion.fade, vec![7]);
        assert!(explosion.trail);
    }

    #[test]
    fn loot_fn_custom_model_data_appends_and_rejects_a_far_offset() {
        let first = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:set_custom_model_data",
                "floats": {"values": [1.5]},
                "flags": {"values": [true]}
            }),
        )
        .unwrap();
        let data = components::get(first.extra)
            .custom_model_data
            .clone()
            .unwrap();
        assert_eq!(data.floats, vec![1.5f32.to_bits()]);
        assert_eq!(data.flags, vec![true]);
        let next = run(
            Some(first),
            json!({
                "type": "minecraft:set_custom_model_data",
                "floats": {"values": [2.0], "mode": "append"}
            }),
        )
        .unwrap();
        let data = components::get(next.extra)
            .custom_model_data
            .clone()
            .unwrap();
        assert_eq!(data.floats, vec![1.5f32.to_bits(), 2.0f32.to_bits()]);
        let mut scene = Scene::bare();
        let error = apply(
            Some(next),
            &json!({
                "type": "minecraft:set_custom_model_data",
                "strings": {"values": ["a"], "mode": {"type": "insert", "offset": 4}}
            }),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        );
        assert!(error.is_err());
    }

    #[test]
    fn loot_fn_copy_name_reads_the_block_and_clears_a_nameless_one() {
        use chunkwake_world::nbt::{Compound, Tag};
        let mut nbt = Compound::new();
        nbt.insert("CustomName".into(), Tag::String("Bin".into()));
        let mut scene = Scene::bare();
        scene.block_entity_param = true;
        scene.block_nbt = Some(nbt);
        let named = apply(
            Some(Stack::new(1, 1)),
            &json!({"type": "minecraft:copy_name", "source": "block_entity"}),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert!(
            components::get(named.extra)
                .custom_name
                .as_deref()
                .unwrap()
                .contains("Bin")
        );
        scene.block_nbt = Some(Compound::new());
        let cleared = apply(
            Some(named),
            &json!({"type": "minecraft:copy_name", "source": "block_entity"}),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert!(components::get(cleared.extra).custom_name.is_none());
        let kept = run(
            Some(cleared),
            json!({"type": "minecraft:copy_name", "source": "this"}),
        )
        .unwrap();
        assert!(components::get(kept.extra).custom_name.is_none());
    }

    #[test]
    fn loot_fn_set_contents_fills_a_container_and_skips_a_failed_condition() {
        let ids = HashMap::from([
            ("minecraft:stone".into(), 1),
            ("minecraft:diamond".into(), 2),
        ]);
        let mut scene = Scene::bare();
        let filled = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:container",
                "entries": [
                    {"type": "minecraft:empty"},
                    {
                        "type": "minecraft:item",
                        "name": "minecraft:stone",
                        "functions": [{"function": "minecraft:set_count", "count": 3}]
                    },
                    {
                        "type": "minecraft:item",
                        "name": "minecraft:diamond",
                        "conditions": [{"type": "minecraft:killed_by_player"}]
                    }
                ]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let slots = &components::get(filled.extra).container;
        assert_eq!(slots.len(), 1);
        let stone = slots[0].unwrap();
        assert_eq!((stone.item, stone.count), (1, 3));
        let error = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{"type": "minecraft:loot_table", "value": "minecraft:chests/simple_dungeon"}]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        );
        assert!(error.is_err());
    }

    #[test]
    fn loot_fn_set_contents_expands_groups_tags_and_stops_a_sequence() {
        let ids = HashMap::from([
            ("minecraft:stone".into(), 1),
            ("minecraft:diamond".into(), 2),
            ("minecraft:emerald".into(), 3),
        ]);
        let mut scene = Scene::bare();
        let grouped = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{
                    "type": "minecraft:group",
                    "children": [
                        {"type": "minecraft:empty"},
                        {"type": "minecraft:item", "name": "minecraft:stone"},
                        {
                            "type": "minecraft:item",
                            "name": "minecraft:diamond",
                            "conditions": [{"type": "minecraft:killed_by_player"}]
                        }
                    ]
                }]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let items: Vec<i32> = components::get(grouped.extra)
            .bundle
            .iter()
            .map(|stack| stack.item)
            .collect();
        assert_eq!(items, vec![1]);

        let chosen = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{
                    "type": "minecraft:alternatives",
                    "children": [
                        {"type": "minecraft:empty"},
                        {"type": "minecraft:item", "name": "minecraft:diamond"}
                    ]
                }]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert!(components::get(chosen.extra).bundle.is_empty());

        let stopped = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{
                    "type": "minecraft:sequence",
                    "children": [
                        {"type": "minecraft:item", "name": "minecraft:stone"},
                        {
                            "type": "minecraft:item",
                            "name": "minecraft:diamond",
                            "conditions": [{"type": "minecraft:killed_by_player"}]
                        },
                        {"type": "minecraft:item", "name": "minecraft:emerald"}
                    ]
                }]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let items: Vec<i32> = components::get(stopped.extra)
            .bundle
            .iter()
            .map(|stack| stack.item)
            .collect();
        assert_eq!(items, vec![1]);

        let listed = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{
                    "type": "minecraft:tag",
                    "items": ["minecraft:diamond", "minecraft:stone"],
                    "expand": true
                }]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let items: Vec<i32> = components::get(listed.extra)
            .bundle
            .iter()
            .map(|stack| stack.item)
            .collect();
        assert_eq!(items, vec![2, 1]);
        let missing = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{
                    "type": "minecraft:tag",
                    "items": "#minecraft:planks"
                }]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        );
        assert!(missing.is_err());
    }

    #[test]
    fn loot_fn_set_contents_rolls_an_inline_loot_table() {
        let ids = HashMap::from([
            ("minecraft:diamond".into(), 2),
            ("minecraft:emerald".into(), 3),
        ]);
        let mut scene = Scene::bare();
        let rolled = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [{
                    "type": "minecraft:loot_table",
                    "expand": true,
                    "functions": [{"function": "minecraft:set_count", "count": 4}],
                    "value": [
                        {"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:diamond"}]}]},
                        {"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:emerald"}]}]}
                    ]
                }]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let items: Vec<(i32, i32)> = components::get(rolled.extra)
            .bundle
            .iter()
            .map(|stack| (stack.item, stack.count))
            .collect();
        assert_eq!(items, vec![(2, 4), (3, 4)]);
    }

    #[test]
    fn loot_fn_modify_contents_changes_each_bundle_item() {
        let ids = HashMap::from([("minecraft:stone".into(), 1)]);
        let mut scene = Scene::bare();
        let packed = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "type": "minecraft:set_contents",
                "component": "minecraft:bundle_contents",
                "entries": [
                    {"type": "minecraft:item", "name": "stone"},
                    {"type": "minecraft:item", "name": "minecraft:stone"}
                ]
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert_eq!(components::get(packed.extra).bundle.len(), 2);
        let grown = apply(
            Some(packed),
            &json!({
                "type": "minecraft:modify_contents",
                "component": "minecraft:bundle_contents",
                "modifier": {"function": "minecraft:set_count", "count": 1, "add": true}
            }),
            &ids,
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert!(
            components::get(grown.extra)
                .bundle
                .iter()
                .all(|stack| stack.count == 2)
        );
    }

    #[test]
    fn loot_fn_copy_custom_data_replaces_appends_and_merges() {
        use chunkwake_world::nbt::Compound;
        let nbt = Compound::from([
            ("Count".into(), Tag::Int(4)),
            (
                "Items".into(),
                Tag::List(vec![Tag::Compound(Compound::from([(
                    "id".into(),
                    Tag::String("minecraft:stone".into()),
                )]))]),
            ),
            (
                "Extra".into(),
                Tag::Compound(Compound::from([("a".into(), Tag::Int(1))])),
            ),
        ]);
        let mut scene = Scene::bare();
        scene.block_entity_param = true;
        scene.block_nbt = Some(nbt);
        let mut stack = Stack::new(1, 1);
        let extra = Extra {
            custom_data: Some(crate::stack_nbt::compound_to_net(&Compound::from([(
                "Display".into(),
                Tag::Compound(Compound::from([("b".into(), Tag::Int(2))])),
            )]))),
            ..Extra::default()
        };
        stack.extra = components::intern(extra);
        let copied = apply(
            Some(stack),
            &json!({
                "function": "minecraft:copy_custom_data",
                "source": {"type": "minecraft:context", "target": "block_entity"},
                "ops": [
                    {"source": "Count", "target": "Copied", "op": "replace"},
                    {"source": "Items[]", "target": "Bag", "op": "append"},
                    {"source": "Extra", "target": "Display", "op": "merge"},
                    {"source": "Missing", "target": "Nope", "op": "replace"}
                ]
            }),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        let map = crate::stack_nbt::net_to_compound(
            components::get(copied.extra)
                .custom_data
                .as_deref()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(map.get("Copied"), Some(&Tag::Int(4)));
        assert!(!map.contains_key("Nope"));
        let bag = map.get("Bag").and_then(Tag::as_list).unwrap();
        assert_eq!(bag.len(), 1);
        let display = map.get("Display").and_then(Tag::as_compound).unwrap();
        assert_eq!(display.get("a"), Some(&Tag::Int(1)));
        assert_eq!(display.get("b"), Some(&Tag::Int(2)));

        let untouched = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "function": "minecraft:copy_custom_data",
                "source": {"type": "minecraft:context", "target": "this"},
                "ops": [{"source": "Count", "target": "Copied", "op": "replace"}]
            }),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .unwrap()
        .unwrap();
        assert!(components::get(untouched.extra).custom_data.is_none());
        let bad = apply(
            Some(Stack::new(1, 1)),
            &json!({
                "function": "minecraft:copy_custom_data",
                "source": {"type": "minecraft:context", "target": "block_entity"},
                "ops": [{"source": "Count", "target": "Copied", "op": "prepend"}]
            }),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        );
        assert!(bad.is_err());
    }

    #[test]
    fn unknown_function_is_rejected() {
        let mut scene = Scene::bare();
        let error = apply(
            Some(Stack::new(1, 1)),
            &json!({"type": "minecraft:exploration_map"}),
            &HashMap::new(),
            &name,
            &[],
            &mut scene,
        )
        .expect_err("карта");
        let ModifierError::Message(text) = error else {
            panic!("{error:?}");
        };
        assert!(text.contains("exploration_map"), "{text}");
    }

    #[test]
    fn false_condition_keeps_the_stack_and_uniform_sets_count() {
        let kept = run(
            Some(Stack::new(1, 4)),
            json!({
                "type": "minecraft:set_count",
                "count": 1,
                "condition": {"type": "minecraft:random_chance", "chance": 0}
            }),
        )
        .unwrap();
        assert_eq!(kept.count, 4);
        let counted = run(
            Some(Stack::new(1, 1)),
            json!({
                "type": "minecraft:set_count",
                "count": {"type": "minecraft:uniform", "min": 3, "max": 3}
            }),
        )
        .unwrap();
        assert_eq!(counted.count, 3);
        let limited = run(
            Some(counted),
            json!({
                "type": "minecraft:limit_count",
                "limit": {"max": 2}
            }),
        )
        .unwrap();
        assert_eq!(limited.count, 2);
        let filtered = run(
            Some(limited),
            json!({
                "type": "minecraft:filtered",
                "item_filter": {},
                "on_fail": {"type": "minecraft:set_count", "count": 9},
                "modifier": {"type": "minecraft:set_count", "count": 1}
            }),
        )
        .unwrap();
        assert_eq!(filtered.count, 1);
    }
}
