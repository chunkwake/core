//! Условия `/execute if|unless` (`ExecuteCommand.addConditionals`).

use super::Context;
use super::args::{self, Coord, Input};
use super::block_predicate::BlockPredicate;
use super::data::{self, Place};
use super::dispatch::{Call, Outcome, error_component, failed};
use super::execute::{Exec, coordinates, entities, incomplete, unexpected, word};
use super::item_predicate::{self, ItemTest};
use super::loot_eval::{self, EvalError};
use super::nbt_path::NbtPath;
use crate::play::{Dimension, PlayPlan};
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};

/// Предел `if blocks` (`MAX_TEST_AREA`).
const MAX_AREA: i64 = 32_768;

pub(super) enum Test<'a> {
    Biome([Coord; 3], &'a str),
    Block([Coord; 3], BlockPredicate<'a>),
    /// Углы, точка сравнения и `masked`.
    Blocks([[Coord; 3]; 3], bool),
    Data(Place<'a>, NbtPath),
    Dimension(&'a str),
    Entity(&'a str),
    Function(&'a str),
    Items(Holder<'a>, &'a str, ItemTest),
    Loaded([Coord; 3]),
    Predicate(Value),
    Score(&'a str, &'a str, Compare<'a>),
    Slots(Holder<'a>, &'a str),
    Stopwatch(String, Range<f64>),
}

/// Чьи слоты (`ItemAccessor`).
pub(super) enum Holder<'a> {
    Block([Coord; 3]),
    Entity(&'a str),
}

pub(super) enum Compare<'a> {
    With(&'a str, &'a str, &'a str),
    Matches(Range<i32>),
}

/// Границы `MinMaxBounds`; обе включены.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Range<T> {
    min: Option<T>,
    max: Option<T>,
}

/// Чем ответило условие.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Answer {
    Flag(bool),
    /// Сколько нашлось; ноль — не прошло.
    Count(i32),
    /// `if blocks`: сколько клеток совпало, `None` — области разные.
    Region(Option<i32>),
}

#[chunkwake_units::own_unit]
impl Answer {
    pub(super) fn passed(self) -> bool {
        match self {
            Self::Flag(passed) => passed,
            Self::Count(count) => count > 0,
            Self::Region(count) => count.is_some(),
        }
    }
}

impl<T: Copy + PartialOrd + std::str::FromStr> Range<T> {
    /// `5`, `1..5`, `..5`, `1..`; `Err` — ключ ошибки.
    fn parse(token: &str) -> Result<Self, &'static str> {
        let bound = |text: &str| match text {
            "" => Ok(None),
            text => text
                .parse::<T>()
                .map(Some)
                .map_err(|_| "argument.range.ints"),
        };
        let (min, max) = match token.split_once("..") {
            Some((min, max)) => (bound(min)?, bound(max)?),
            None => (bound(token)?, bound(token)?),
        };
        match (min, max) {
            (None, None) => Err("argument.range.empty"),
            (Some(min), Some(max)) if min > max => Err("argument.range.swapped"),
            _ => Ok(Self { min, max }),
        }
    }

    fn holds(self, value: T) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }
}

fn range<T: Copy + PartialOrd + std::str::FromStr>(
    call: &Call<'_>,
    input: &mut Input<'_>,
) -> Result<Range<T>, Outcome> {
    let token = word(call, input)?;
    Range::parse(token).map_err(|key| call.syntax("execute", token, false, key, Vec::new()))
}

impl<'a> Test<'a> {
    pub(super) fn parse(
        ctx: &Context<'a>,
        call: &Call<'a>,
        input: &mut Input<'a>,
    ) -> Result<Self, Outcome> {
        let kind = word(call, input)?;
        Ok(match kind {
            "biome" => {
                let pos = coordinates(call, input, true)?;
                Self::Biome(pos, biome(ctx.plan, call, word(call, input)?)?)
            }
            "block" => {
                let pos = coordinates(call, input, true)?;
                let token = input.balanced().ok_or_else(|| incomplete(call))?;
                Self::Block(pos, BlockPredicate::read(ctx, call, token)?)
            }
            "blocks" => {
                let corners = [
                    coordinates(call, input, true)?,
                    coordinates(call, input, true)?,
                    coordinates(call, input, true)?,
                ];
                let mode = word(call, input)?;
                match mode {
                    "all" => Self::Blocks(corners, false),
                    "masked" => Self::Blocks(corners, true),
                    _ => return Err(unexpected(call, mode)),
                }
            }
            "data" => {
                let kind = word(call, input)?;
                if !matches!(kind, "block" | "entity" | "storage") {
                    return Err(unexpected(call, kind));
                }
                let place = Place::parse(call, "execute", kind, input)?;
                Self::Data(place, data::read_path(call, "execute", input)?)
            }
            "dimension" => Self::Dimension(word(call, input)?),
            "entity" => Self::Entity(entities(ctx, call, input)?),
            "function" => {
                let name = word(call, input)?;
                // Функцию ищут уже после ветвления: её отсутствие молчит.
                if super::function::unknown_function(ctx.plan, name).is_some() {
                    return Err(Outcome::Silent);
                }
                Self::Function(name)
            }
            "items" => {
                let (holder, slots) = holder(ctx, call, input)?;
                let text = input.rest();
                if text.is_empty() {
                    return Err(incomplete(call));
                }
                let (test, used) = item_predicate::read(ctx.plan, text).map_err(|bad| {
                    call.syntax("execute", &text[bad.at..], false, bad.key, bad.with)
                })?;
                // Аргумент дочитан, а за ним не пробел.
                if text[used..].starts_with(|c: char| c != ' ') {
                    let key = "command.expected.separator";
                    return Err(call.syntax("execute", &text[used..], false, key, Vec::new()));
                }
                input.skip(used);
                Self::Items(holder, slots, test)
            }
            "loaded" => Self::Loaded(coordinates(call, input, true)?),
            "predicate" => {
                let token = input.balanced().ok_or_else(|| incomplete(call))?;
                let roots = super::item_modifier::roots(ctx.plan);
                Self::Predicate(loot_eval::load(token, &roots).map_err(predicate_error)?)
            }
            "score" => {
                let target = input.balanced().ok_or_else(|| incomplete(call))?;
                let objective = word(call, input)?;
                let sign = word(call, input)?;
                let compare = match sign {
                    "matches" => Compare::Matches(range(call, input)?),
                    "<" | "<=" | "=" | ">=" | ">" => {
                        let source = input.balanced().ok_or_else(|| incomplete(call))?;
                        Compare::With(sign, source, word(call, input)?)
                    }
                    _ => return Err(unexpected(call, sign)),
                };
                Self::Score(target, objective, compare)
            }
            "slots" => {
                let (holder, slots) = holder(ctx, call, input)?;
                Self::Slots(holder, slots)
            }
            "stopwatch" => {
                let id = args::resource_name(word(call, input)?);
                Self::Stopwatch(id, range(call, input)?)
            }
            _ => return Err(unexpected(call, kind)),
        })
    }

    /// Может ли строка закончиться этим условием.
    pub(super) fn answers(&self) -> bool {
        !matches!(self, Self::Function(_))
    }

    /// Проверка от одного источника. Активное измерение — его.
    pub(super) fn check(&self, ctx: &Context<'_>, exec: &Exec) -> Result<Answer, Outcome> {
        let plan = ctx.plan;
        let block = |coords: [Coord; 3]| {
            args::block_pos(coords, ctx.position(&exec.source), ctx.basis(&exec.source))
        };
        let loaded = |coords: [Coord; 3]| {
            let pos = block(coords);
            if !plan.chunk_resident(pos[0], pos[2]) {
                return Err(failed("argument.pos.unloaded", Vec::new()));
            }
            if !plan.in_world(pos) {
                return Err(failed("argument.pos.outofworld", Vec::new()));
            }
            Ok(pos)
        };
        let count = |found: usize| Answer::Count(i32::try_from(found).unwrap_or(i32::MAX));
        Ok(match self {
            Self::Biome(coords, name) => {
                let found = plan.biome_name_at(loaded(*coords)?);
                Answer::Flag(found.is_some_and(|found| biome_fits(plan, name, &found)))
            }
            Self::Block(coords, predicate) => {
                let pos = loaded(*coords)?;
                Answer::Flag(
                    plan.block(pos)
                        .is_some_and(|state| predicate.matches(pos, state)),
                )
            }
            Self::Blocks([start, end, to], masked) => {
                let corners = [loaded(*start)?, loaded(*end)?, loaded(*to)?];
                Answer::Region(same_blocks(plan, corners, *masked)?)
            }
            Self::Data(place, path) => {
                let root = place.open(ctx, &exec.source)?.nbt(plan)?;
                count(path.count(&root))
            }
            Self::Dimension(name) => Answer::Flag(dimension(plan, name)? == exec.dim),
            Self::Entity(token) => count(
                ctx.select_any(&exec.source, token, true)
                    .map_err(|error| Outcome::Feedback(error.component()))?
                    .len(),
            ),
            Self::Function(name) => {
                let ran = super::function::first_return(ctx, &exec.source, name)
                    .map_err(|error| Outcome::Feedback(error_component(&error)))?;
                Answer::Flag(ran != 0)
            }
            Self::Items(holder, slots, test) => {
                let total: i64 = stacks(ctx, exec, holder, slots, &loaded)?
                    .iter()
                    .flatten()
                    .filter(|stack| test.matches(plan, stack))
                    .map(|stack| i64::from(stack.count))
                    .sum();
                Answer::Count(total.clamp(0, i64::from(i32::MAX)) as i32)
            }
            Self::Loaded(coords) => {
                let pos = block(*coords);
                Answer::Flag(plan.chunk_ticking(pos[0], pos[2]))
            }
            Self::Predicate(value) => {
                let roots = super::item_modifier::roots(plan);
                let mut scene = loot_eval::Scene::command(ctx, &exec.source);
                Answer::Flag(loot_eval::test(&mut scene, value, &roots).map_err(predicate_error)?)
            }
            Self::Score(target, objective, compare) => {
                let own = score(ctx, exec, target, objective)?;
                Answer::Flag(match compare {
                    Compare::Matches(range) => own.is_some_and(|value| range.holds(value)),
                    Compare::With(sign, source, objective) => {
                        let other = score(ctx, exec, source, objective)?;
                        own.zip(other).is_some_and(|(a, b)| match *sign {
                            "<" => a < b,
                            "<=" => a <= b,
                            "=" => a == b,
                            ">=" => a >= b,
                            _ => a > b,
                        })
                    }
                })
            }
            Self::Slots(holder, slots) => count(stacks(ctx, exec, holder, slots, &loaded)?.len()),
            Self::Stopwatch(id, range) => {
                let seconds = super::extra::elapsed_seconds(plan, id)
                    .ok_or_else(|| super::extra::missing_watch(id))?;
                Answer::Flag(range.holds(seconds))
            }
        })
    }
}

/// `block <pos> <slots>` или `entity <targets> <slots>`.
fn holder<'a>(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut Input<'a>,
) -> Result<(Holder<'a>, &'a str), Outcome> {
    let kind = word(call, input)?;
    let holder = match kind {
        "block" => Holder::Block(coordinates(call, input, true)?),
        "entity" => Holder::Entity(entities(ctx, call, input)?),
        _ => return Err(unexpected(call, kind)),
    };
    let slots = input.balanced().ok_or_else(|| incomplete(call))?;
    if !super::item_cmd::known_slots(slots) {
        let id = super::args::resource_name(slots);
        let with = vec![json!(id), json!("minecraft:slot_source")];
        let key = "argument.resource_or_id.no_such_element";
        return Err(call.syntax("execute", slots, true, key, with));
    }
    Ok((holder, slots))
}

fn stacks(
    ctx: &Context<'_>,
    exec: &Exec,
    holder: &Holder<'_>,
    slots: &str,
    loaded: &dyn Fn([Coord; 3]) -> Result<[i32; 3], Outcome>,
) -> Result<Vec<chunkwake_protocol::inventory::Slot>, Outcome> {
    match holder {
        Holder::Block(coords) => super::item_cmd::block_stacks(ctx.plan, loaded(*coords)?, slots),
        Holder::Entity(token) => {
            let found = ctx
                .select(&exec.source, token, true)
                .map_err(|error| Outcome::Feedback(error.component()))?;
            Ok(found
                .iter()
                .flat_map(|target| super::item_cmd::entity_stacks(ctx, target, slots))
                .collect())
        }
    }
}

/// `DimensionArgument.getDimension`.
pub(super) fn dimension(plan: &PlayPlan, name: &str) -> Result<Dimension, Outcome> {
    let id = args::resource_name(name);
    Dimension::from_key(&id)
        .filter(|found| plan.has_dimension(*found))
        .ok_or_else(|| failed("argument.dimension.invalid", vec![id.into()]))
}

/// `ObjectiveArgument.getObjective`.
pub(super) fn known_objective(plan: &PlayPlan, name: &str) -> Result<(), Outcome> {
    if plan.has_objective(name) {
        return Ok(());
    }
    Err(failed(
        "arguments.objective.notFound",
        vec![json!({"text": name})],
    ))
}

/// Счёт одного держателя; `None` — счёта у него нет.
fn score(
    ctx: &Context<'_>,
    exec: &Exec,
    holder: &str,
    objective: &str,
) -> Result<Option<i32>, Outcome> {
    // `ScoreHolderArgument.EMPTY_WILDCARD`: звёздочка здесь никого не значит.
    let empty = || failed("argument.scoreHolder.empty", Vec::new());
    if holder == "*" {
        return Err(empty());
    }
    let found = ctx
        .holders(&exec.source, holder)
        .map_err(|error| Outcome::Feedback(error.component()))?;
    let name = found.into_iter().next().ok_or_else(empty)?.name;
    known_objective(ctx.plan, objective)?;
    Ok(ctx.plan.score(&name, objective))
}

/// Имя биома или `#тег`, который есть в реестре.
fn biome<'a>(plan: &PlayPlan, call: &Call<'_>, token: &'a str) -> Result<&'a str, Outcome> {
    let registry = || Value::from("minecraft:worldgen/biome");
    let (known, id, key) = match token.strip_prefix('#') {
        Some(tag) => {
            let id = args::resource_name(tag);
            let known = plan.survival.biome_tags.contains_key(&id);
            (known, id, "argument.resource_tag.not_found")
        }
        None => {
            let id = args::resource_name(token);
            let known = plan.survival.biome_names.contains(&id);
            (known, id, "argument.resource.not_found")
        }
    };
    if known {
        return Ok(token);
    }
    Err(call.syntax("execute", token, true, key, vec![id.into(), registry()]))
}

fn biome_fits(plan: &PlayPlan, name: &str, found: &str) -> bool {
    match name.strip_prefix('#') {
        Some(tag) => {
            let tags = plan.survival.biome_tags.get(&args::resource_name(tag));
            tags.is_some_and(|set| set.contains(found))
        }
        None => found == args::resource_name(name),
    }
}

/// `ExecuteCommand.checkRegions`: число сравнённых клеток или `None`.
fn same_blocks(
    plan: &PlayPlan,
    [start, end, to]: [[i32; 3]; 3],
    masked: bool,
) -> Result<Option<i32>, Outcome> {
    let min: [i32; 3] = std::array::from_fn(|axis| start[axis].min(end[axis]));
    let max: [i32; 3] = std::array::from_fn(|axis| start[axis].max(end[axis]));
    let area: i64 = (0..3)
        .map(|axis| i64::from(max[axis]) - i64::from(min[axis]) + 1)
        .product();
    if area > MAX_AREA {
        return Err(failed(
            "commands.execute.blocks.toobig",
            vec![json!(MAX_AREA), json!(area)],
        ));
    }
    let mut count = 0;
    for z in min[2]..=max[2] {
        for y in min[1]..=max[1] {
            for x in min[0]..=max[0] {
                let from = [x, y, z];
                // Точка сравнения — всегда нижний угол области.
                let other: [i32; 3] = std::array::from_fn(|axis| from[axis] - min[axis] + to[axis]);
                let state = plan.block(from);
                if masked && state.is_none_or(|state| plan.state_name(state) == "minecraft:air") {
                    continue;
                }
                if state != plan.block(other) {
                    return Ok(None);
                }
                if let Some(nbt) = plan.block_nbt(from)
                    && plan.block_nbt(other).map(contents) != Some(contents(nbt))
                {
                    return Ok(None);
                }
                count += 1;
            }
        }
    }
    Ok(Some(count))
}

/// Данные блок-сущности без её места (`saveCustomOnly`).
fn contents(mut nbt: Compound) -> Tag {
    for key in ["x", "y", "z"] {
        nbt.remove(key);
    }
    Tag::Compound(nbt)
}

fn predicate_error(error: EvalError) -> Outcome {
    match error {
        EvalError::Unknown(id) => failed("predicate.unknown", vec![json!({"text": id})]),
        EvalError::Syntax => failed("argument.nbt.expected.value", Vec::new()),
        EvalError::Message(text) => Outcome::Feedback(error_component(&text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_follow_min_max_bounds() {
        let parse = Range::<i32>::parse;
        assert!(parse("5").unwrap().holds(5));
        assert!(!parse("5").unwrap().holds(6));
        assert!(parse("..5").unwrap().holds(-100));
        assert!(parse("1..").unwrap().holds(1));
        assert!(!parse("1..3").unwrap().holds(4));
        assert_eq!(parse(".."), Err("argument.range.empty"));
        assert_eq!(parse("3..1"), Err("argument.range.swapped"));
        assert!(Range::<f64>::parse("0.5..1.5").unwrap().holds(1.0));
    }

    #[test]
    fn answers_pass_by_their_own_rule() {
        assert!(Answer::Region(Some(0)).passed());
        assert!(!Answer::Region(None).passed());
        assert!(!Answer::Count(0).passed());
    }
}
