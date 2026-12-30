//! Команды мира: `/setblock`, `/fill`, `/clone`, `/summon`, `/weather`,
//! `/gamerule`, `/time` живёт в [`super::meta`], `/forceload`, `/seed` тоже.

use super::Context;
use super::args;
use super::block_predicate::BlockPredicate;
use super::dispatch::{Call, Outcome, coordinates_with, report, success, syntax_error, translate};
use super::entity::usage;
use chunkwake_world::nbt::Tag;
use serde_json::{Value, json};

/// Предел `/fill` за раз (ванильный `MAX_BLOCK_MODIFICATIONS`, уменьшенный:
/// один тик не должен превращаться в замирание мира).
const FILL_LIMIT: i64 = 32_768;

/// Как `/setblock` обходится со старым блоком.
enum SetMode {
    Replace,
    Keep,
    Destroy,
    Strict,
}

/// Ошибка разбора позиции вместо общего «неверные координаты».
fn bad_pos(tokens: &[&str], dims: usize, block: bool) -> Outcome {
    let e = args::pos_error(tokens, dims, block);
    failed(e.key, e.with)
}

fn words(rest: &str) -> Vec<&str> {
    rest.split_whitespace().take(3).collect()
}

/// `/setblock <pos> <block> [destroy|keep|replace|strict]`.
pub(super) fn setblock(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
        return usage("/setblock <x> <y> <z> <block> [destroy|keep|replace|strict]");
    };
    let Some(coords) = args::coords3(x, y, z) else {
        return bad_pos(&[x, y, z], 3, true);
    };
    let base = call.position(ctx);
    let pos = args::block_pos(coords, base, ctx.basis(call.source));
    let Some((spec, tag)) = input.block() else {
        return usage("/setblock <x> <y> <z> <block> [destroy|keep|replace|strict]");
    };
    let tag = match tag.map(parse_tag).transpose() {
        Ok(tag) => tag,
        Err(outcome) => return outcome,
    };
    let Some(state) = ctx.plan.parse_block_state(spec) else {
        return Outcome::Feedback(translate(
            "argument.block.id.invalid",
            vec![Value::String(spec.to_owned())],
        ));
    };
    let mode = match input.word() {
        None | Some("replace") => SetMode::Replace,
        Some("keep") => SetMode::Keep,
        Some("destroy") => SetMode::Destroy,
        Some("strict") => SetMode::Strict,
        Some(_) => return usage("/setblock <x> <y> <z> <block> [destroy|keep|replace|strict]"),
    };
    if !ctx.plan.in_world(pos) {
        return failed("argument.pos.outofworld", Vec::new());
    }
    let before = ctx.plan.block_name_at(pos);
    if matches!(mode, SetMode::Keep) && before.as_deref().is_some_and(|n| !n.ends_with(":air")) {
        return failed("commands.setblock.failed", Vec::new());
    }
    let broke =
        matches!(mode, SetMode::Destroy) && before.as_deref().is_some_and(|n| !n.ends_with(":air"));
    if broke {
        ctx.plan.break_drops(pos);
    }
    let mut placed = ctx.plan.place_block(pos, state);
    // `BlockInput.place`: NBT загружается поверх и сам по себе считается правкой.
    if let Some(tag) = &tag
        && placed.is_some()
        && ctx.plan.merge_block_nbt(pos, tag)
    {
        placed = Some(true);
    }
    // `strict` и обычная постановка успешны, только если состояние сменилось.
    // `destroy` успешен и когда блок сломан и поставлен заново тем же состоянием.
    let ok = match mode {
        SetMode::Destroy => placed == Some(true) || broke,
        SetMode::Replace | SetMode::Keep | SetMode::Strict => placed == Some(true),
    };
    if ok {
        Outcome::Feedback(translate(
            "commands.setblock.success",
            vec![
                Value::from(pos[0]),
                Value::from(pos[1]),
                Value::from(pos[2]),
            ],
        ))
    } else {
        failed("commands.setblock.failed", Vec::new())
    }
}

/// `/fill <from> <to> <block> [destroy|hollow|keep|outline|replace]`.
pub(super) fn fill(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let tokens = (
        input.word(),
        input.word(),
        input.word(),
        input.word(),
        input.word(),
        input.word(),
    );
    let (Some(x1), Some(y1), Some(z1), Some(x2), Some(y2), Some(z2)) = tokens else {
        return usage("/fill <from> <to> <block> [destroy|hollow|keep|outline|replace]");
    };
    let (Some(from), Some(to)) = (args::coords3(x1, y1, z1), args::coords3(x2, y2, z2)) else {
        let bad = if args::coords3(x1, y1, z1).is_none() {
            [x1, y1, z1]
        } else {
            [x2, y2, z2]
        };
        return bad_pos(&bad, 3, true);
    };
    let base = call.position(ctx);
    let basis = ctx.basis(call.source);
    let from = args::block_pos(from, base, basis);
    let to = args::block_pos(to, base, basis);
    let Some((spec, tag)) = input.block() else {
        return usage("/fill <from> <to> <block> [destroy|hollow|keep|outline|replace]");
    };
    let tag = match tag.map(parse_tag).transpose() {
        Ok(tag) => tag,
        Err(outcome) => return outcome,
    };
    let Some(state) = ctx.plan.parse_block_state(spec) else {
        return Outcome::Feedback(translate(
            "argument.block.id.invalid",
            vec![Value::String(spec.to_owned())],
        ));
    };
    let (mode, filter) = match input.word() {
        None => (FillMode::Replace, None),
        Some("destroy") => (FillMode::Destroy, None),
        Some("hollow") => (FillMode::Hollow, None),
        Some("keep") => (FillMode::Keep, None),
        Some("outline") => (FillMode::Outline, None),
        Some("strict") => (FillMode::Strict, None),
        Some("replace") => match input.balanced() {
            None => (FillMode::Replace, None),
            Some(token) if fill_mode(token).is_some() => (fill_mode(token).unwrap(), None),
            Some(token) => {
                let mode = match input.word() {
                    None => FillMode::Replace,
                    Some(next) => match fill_mode(next) {
                        Some(mode) => mode,
                        None => {
                            return usage(
                                "/fill <from> <to> <block> [replace|destroy|hollow|keep|outline|strict]",
                            );
                        }
                    },
                };
                (mode, Some(token))
            }
        },
        Some(_) => {
            return usage("/fill <from> <to> <block> [replace|destroy|hollow|keep|outline|strict]");
        }
    };
    if !ctx.plan.in_world(from) || !ctx.plan.in_world(to) {
        return failed("argument.pos.outofworld", Vec::new());
    }
    let volume = (i64::from(to[0] - from[0]).abs() + 1)
        * (i64::from(to[1] - from[1]).abs() + 1)
        * (i64::from(to[2] - from[2]).abs() + 1);
    if volume > FILL_LIMIT {
        return Outcome::Feedback(translate(
            "commands.fill.toobig",
            vec![Value::from(FILL_LIMIT), Value::from(volume)],
        ));
    }
    let filter = match filter
        .map(|f| BlockPredicate::read(ctx, call, f))
        .transpose()
    {
        Ok(filter) => filter,
        Err(outcome) => return outcome,
    };
    let changed = ctx.plan.fill_region(from, to, state, mode, filter.as_ref());
    if let Some(tag) = &tag {
        ctx.plan.merge_region_nbt(from, to, state, tag);
    }
    // `FillCommand.ERROR_FAILED`: ничего не сменилось — это ошибка, а не «0».
    if changed == 0 && tag.is_none() {
        return failed("commands.fill.failed", Vec::new());
    }
    Outcome::Feedback(translate(
        "commands.fill.success",
        vec![Value::from(changed)],
    ))
}

/// `/fillbiome`.
pub(super) fn fillbiome(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let tokens = (
        input.word(),
        input.word(),
        input.word(),
        input.word(),
        input.word(),
        input.word(),
    );
    let (Some(x1), Some(y1), Some(z1), Some(x2), Some(y2), Some(z2)) = tokens else {
        return usage("/fillbiome <from> <to> <biome> [replace <filter>]");
    };
    let (Some(from_c), Some(to_c)) = (args::coords3(x1, y1, z1), args::coords3(x2, y2, z2)) else {
        let bad = if args::coords3(x1, y1, z1).is_none() {
            [x1, y1, z1]
        } else {
            [x2, y2, z2]
        };
        return bad_pos(&bad, 3, true);
    };
    let base = call.position(ctx);
    let basis = ctx.basis(call.source);
    let from = args::block_pos(from_c, base, basis);
    let to = args::block_pos(to_c, base, basis);
    let Some(biome_token) = input.word() else {
        return usage("/fillbiome <from> <to> <biome> [replace <filter>]");
    };
    let filter = match input.word() {
        None => None,
        Some("replace") => {
            let Some(token) = input.word() else {
                return usage("/fillbiome <from> <to> <biome> replace <filter>");
            };
            Some(token.to_owned())
        }
        Some(_) => return usage("/fillbiome <from> <to> <biome> [replace <filter>]"),
    };
    if input.word().is_some() {
        return usage("/fillbiome <from> <to> <biome> [replace <filter>]");
    }
    if !ctx.plan.in_world(from) || !ctx.plan.in_world(to) {
        return failed("argument.pos.outofworld", Vec::new());
    }
    let volume = (i64::from(to[0] - from[0]).abs() + 1)
        * (i64::from(to[1] - from[1]).abs() + 1)
        * (i64::from(to[2] - from[2]).abs() + 1);
    let limit = ctx.vars().number("max_block_modifications").max(0);
    if volume > limit {
        return failed(
            "commands.fillbiome.toobig",
            vec![Value::from(limit), Value::from(volume)],
        );
    }
    let biome_name = args::resource_name(biome_token);
    if biome_token.starts_with('#') {
        return failed(
            "argument.resource.not_found",
            vec![
                Value::String(biome_name),
                Value::String("minecraft:worldgen/biome".into()),
            ],
        );
    }
    let Some(biome) = biome_id(ctx, &biome_name) else {
        return failed(
            "argument.resource.not_found",
            vec![
                Value::String(biome_name),
                Value::String("minecraft:worldgen/biome".into()),
            ],
        );
    };
    let filter = match filter.as_deref() {
        None => None,
        Some(token) => match biome_filter(ctx, token) {
            Ok(ids) => Some(ids),
            Err(outcome) => return outcome,
        },
    };
    match ctx.plan.fill_biomes(from, to, biome, filter.as_ref()) {
        Err(key) => failed(key, Vec::new()),
        Ok(0) => failed("commands.fillbiome.no_changes", Vec::new()),
        Ok(count) => Outcome::Feedback(translate(
            "commands.fillbiome.success.count",
            vec![
                Value::from(count),
                Value::from(from[0].min(to[0])),
                Value::from(from[1].min(to[1])),
                Value::from(from[2].min(to[2])),
                Value::from(from[0].max(to[0])),
                Value::from(from[1].max(to[1])),
                Value::from(from[2].max(to[2])),
            ],
        )),
    }
}

fn biome_id(ctx: &Context<'_>, name: &str) -> Option<u32> {
    ctx.plan
        .survival
        .biome_names
        .iter()
        .position(|known| known == name)
        .map(|index| index as u32)
}

fn biome_filter(ctx: &Context<'_>, token: &str) -> Result<std::collections::HashSet<u32>, Outcome> {
    let mut ids = std::collections::HashSet::new();
    if let Some(tag) = token.strip_prefix('#') {
        let tag = args::resource_name(tag);
        let Some(names) = ctx.plan.survival.biome_tags.get(&tag) else {
            return Err(failed(
                "argument.resource_tag.not_found",
                vec![
                    Value::String(tag),
                    Value::String("minecraft:worldgen/biome".into()),
                ],
            ));
        };
        for name in names {
            if let Some(id) = biome_id(ctx, name) {
                ids.insert(id);
            }
        }
        return Ok(ids);
    }
    let name = args::resource_name(token);
    let Some(id) = biome_id(ctx, &name) else {
        return Err(failed(
            "argument.resource.not_found",
            vec![
                Value::String(name),
                Value::String("minecraft:worldgen/biome".into()),
            ],
        ));
    };
    ids.insert(id);
    Ok(ids)
}

/// `{nbt}` после блока: только compound.
fn parse_tag(text: &str) -> Result<chunkwake_world::nbt::Compound, Outcome> {
    match super::snbt::parse_value(text) {
        Some(chunkwake_world::nbt::Tag::Compound(tag)) => Ok(tag),
        _ => Err(failed("argument.nbt.expected.compound", Vec::new())),
    }
}

pub(super) fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), Value::String("red".into()));
    }
    Outcome::Feedback(value)
}

fn fill_mode(token: &str) -> Option<FillMode> {
    Some(match token {
        "replace" => FillMode::Replace,
        "destroy" => FillMode::Destroy,
        "hollow" => FillMode::Hollow,
        "keep" => FillMode::Keep,
        "outline" => FillMode::Outline,
        "strict" => FillMode::Strict,
        _ => return None,
    })
}

/// Какие блоки `/clone` берёт из источника.
#[derive(Clone, Copy)]
pub(crate) enum CloneMask<'a> {
    Replace,
    /// Воздух источника пропускается.
    Masked,
    Filtered(&'a BlockPredicate<'a>),
}

/// Можно ли накладывать области и стирать источник.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneMode {
    /// Пересечение областей — ошибка.
    Normal,
    /// Пересечение разрешено.
    Force,
    /// После копирования источник становится воздухом.
    Move,
}

/// Почему `/clone` не скопировал блоки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneError {
    Overlap,
    TooBig { limit: i64, volume: i64 },
    Unloaded,
    Failed,
    OutOfBounds,
    BadDimension,
}

/// Как `/fill` обходится с уже стоящими блоками.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillMode {
    Replace,
    Destroy,
    Hollow,
    Keep,
    Outline,
    /// Постановка как `replace`, но команда падает, если ни один блок не сменился.
    Strict,
}

/// Ответ `/summon`: имя сущности с подсказкой, как в остальных командах.
fn summoned(ctx: &Context<'_>, id: i32, kind: &str) -> Outcome {
    let target = ctx.plan.command_target(crate::play::entity_uuid(id));
    let shown = match target {
        Some(target) => ctx.plan.target_component(&target),
        None => ctx.plan.summoned_name(id, kind),
    };
    Outcome::Feedback(translate("commands.summon.success", vec![shown]))
}

/// `/summon <entity> [pos] [nbt]`.
pub(super) fn summon(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage("/summon <entity> [pos]");
    };
    let name = args::resource_name(name);
    let coords = match (input.word(), input.word(), input.word()) {
        (Some(x), Some(y), Some(z)) => {
            let Some(c) = args::vec3(x, y, z) else {
                return bad_pos(&[x, y, z], 3, false);
            };
            ctx.basis(call.source).resolve(c, call.position(ctx))
        }
        (Some(_), _, _) => return usage("/summon <entity> [x] [y] [z]"),
        _ => call.position(ctx),
    };
    // `/summon <entity> <pos> <nbt>`: NBT применяется после создания, как в
    // `SummonCommand.createEntity` (`finalizeSpawn` при этом не вызывается).
    let nbt = if input.rest().is_empty() {
        None
    } else {
        match super::snbt::parse_value(input.rest()) {
            Some(Tag::Compound(mut c)) => {
                crate::play::entities::full_ids(&mut c);
                Some(c)
            }
            _ => return failed("argument.nbt.expected.compound", Vec::new()),
        }
    };
    match create(ctx, &name, coords, nbt.as_ref()) {
        Ok(id) => summoned(ctx, id, &name),
        Err(outcome) => outcome,
    }
}

/// `SummonCommand.createEntity`: номер новой сущности.
pub(super) fn create(
    ctx: &Context<'_>,
    name: &str,
    coords: [f64; 3],
    nbt: Option<&chunkwake_world::nbt::Compound>,
) -> Result<i32, Outcome> {
    let refused = || failed("commands.summon.failed", Vec::new());
    // Рамку и картину команда читает из пустого NBT и опору не ищет.
    let empty = chunkwake_world::nbt::Compound::new();
    let hanging = name.ends_with("item_frame") || name == "minecraft:painting";
    let nbt = nbt.or(hanging.then_some(&empty));
    // `/summon` в ванили принимает и не-живых: стрелу, лодку, вагонетку.
    let spawned = match name {
        "minecraft:wandering_trader" => ctx.plan.summon_wandering_trader(coords, nbt),
        _ => ctx.plan.summon_object(name, coords, 0.0, nbt),
    };
    // Остальной NBT (`Tags`, `CustomName`, …) хранится как после `/data merge`.
    if let (Some(id), Some(nbt)) = (spawned, nbt)
        && let Some(target) = ctx.plan.command_target(crate::play::entity_uuid(id))
    {
        ctx.plan.keep_summoned_nbt(&target, nbt);
    }
    if let Some(id) = spawned {
        if let Some(nbt) = nbt {
            ctx.plan.board_summoned(id, nbt);
        }
        return Ok(id);
    }
    let Some(species) = crate::mobs::Species::from_name(name) else {
        // Тип известен, но здесь не ставится (рамка без опоры).
        if ctx.plan.survival.entity_types.contains_key(name) {
            return Err(refused());
        }
        return Err(Outcome::Feedback(translate(
            "argument.resource.not_found",
            vec![name.into(), "minecraft:entity_type".into()],
        )));
    };
    match nbt {
        Some(nbt) => ctx.plan.summon_mob_nbt(species, coords, nbt),
        None => ctx.plan.summon_mob(species, coords),
    }
    .ok_or_else(refused)
}

/// `/weather <clear|rain|thunder> [duration]`.
///
/// Вид погоды совпадает с литералом дерева (`/weather rain`), поэтому он
/// приходит в [`Call::path`], а не в аргументах.
pub(super) fn weather(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let kind = match call.path.first().map(String::as_str) {
        Some(kind @ ("clear" | "rain" | "thunder")) => kind,
        _ => match input.word() {
            Some(kind @ ("clear" | "rain" | "thunder")) => kind,
            _ => return usage("/weather <clear|rain|thunder> [duration]"),
        },
    };
    let ticks = match input.word() {
        Some(token) => match args::time_ticks(token).filter(|t| *t > 0) {
            Some(t) => t,
            None => return usage("/weather <clear|rain|thunder> [duration]"),
        },
        None => 6_000,
    };
    let weather = match kind {
        "clear" => super::state::Weather {
            rain: false,
            thunder: false,
            ticks,
            ..Default::default()
        },
        "rain" => super::state::Weather {
            rain: true,
            thunder: false,
            ticks,
            ..Default::default()
        },
        "thunder" => super::state::Weather {
            rain: true,
            thunder: true,
            ticks,
            ..Default::default()
        },
        _ => return usage("/weather <clear|rain|thunder> [duration]"),
    };
    ctx.vars().set_weather(weather);
    Outcome::Feedback(translate(
        &format!("commands.weather.set.{}", kind),
        Vec::new(),
    ))
}

/// `/gamerule [rule] [value]`.
///
/// Имя правила — литерал дерева (`/gamerule keep_inventory`), поэтому оно
/// приходит в [`Call::path`], а значение — в аргументах.
pub(super) fn gamerule(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = call
        .path
        .first()
        .map(String::as_str)
        .or_else(|| input.word())
    else {
        // Голый `/gamerule` в ванили не исполняется: перечень — наше удобство.
        let mut rules = ctx.plan.gamerules();
        rules.sort_by(|a, b| a.0.cmp(&b.0));
        let lines: Vec<String> = rules
            .into_iter()
            .map(|(name, value)| format!("{name} = {}", value.render()))
            .collect();
        return Outcome::text(lines.join("\n"));
    };
    // Ваниль заводит литерал и с пространством имён, и без него.
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let Some(current) = ctx.vars().rule(name) else {
        let line = format!("gamerule {name}");
        return syntax_error(&line, 9, "command.unknown.argument", Vec::new());
    };
    let number = |value: &str| match value {
        "true" => 1,
        "false" => 0,
        other => other.parse().unwrap_or(0),
    };
    let query = |shown: String| {
        let result = number(&shown);
        report(
            "commands.gamerule.query",
            vec![json!({"text": name}), json!({"text": shown})],
            result,
        )
    };
    let Some(token) = input.word() else {
        return query(current.render());
    };
    let Some(value) = current.parse_like(token) else {
        let key = if matches!(current.render().as_str(), "true" | "false") {
            "parsing.bool.invalid"
        } else {
            "parsing.int.invalid"
        };
        return failed(key, vec![json!(token)]);
    };
    if value == current {
        return failed(
            "commands.gamerule.not_set",
            vec![json!(name), json!(value.render())],
        );
    }
    // `WorldGameRuleChangeEvent`: отмена или другое значение от плагина.
    let Some(value) = ctx
        .plan
        .gamerule_event(name, &value.render(), call.source.uuid)
        .and_then(|v| current.parse_like(&v))
    else {
        return query(current.render());
    };
    let previous = ctx.vars().set_rule(name, value.clone());
    if previous.as_ref() != Some(&value) {
        ctx.plan.on_gamerule_changed(name);
    }
    success(
        "commands.gamerule.set",
        vec![json!({"text": name}), json!({"text": value.render()})],
        number(&value.render()),
    )
}

/// `/clone [from <dimension>] <begin> <end> [to <dimension>] <destination> …`.
pub(super) fn clone(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let source_dim = if call.path.first().map(String::as_str) == Some("from") {
        let Some(dim) = input.word() else {
            return usage("/clone [from <dimension>] <begin> <end> [to <dimension>] <destination>");
        };
        Some(dim.to_owned())
    } else {
        None
    };
    if let Some(dim) = source_dim.as_deref()
        && !ctx.plan.is_current_dimension(dim)
    {
        return Outcome::Feedback(translate(
            "argument.dimension.invalid",
            vec![Value::String(args::resource_name(dim))],
        ));
    }
    let at_begin = input.rest();
    let Some(begin) = read_block(&mut input, call, ctx) else {
        return if input.rest().is_empty() {
            usage("/clone [from <dimension>] <begin> <end> [to <dimension>] <destination>")
        } else {
            bad_pos(&words(at_begin), 3, true)
        };
    };
    let at_end = input.rest();
    let Some(end) = read_block(&mut input, call, ctx) else {
        return bad_pos(&words(at_end), 3, true);
    };
    let dest_dim = if input.rest().split_whitespace().next() == Some("to") {
        input.word();
        input.word().map(str::to_owned)
    } else {
        None
    };
    if let Some(dim) = dest_dim.as_deref()
        && !ctx.plan.is_current_dimension(dim)
    {
        return Outcome::Feedback(translate(
            "argument.dimension.invalid",
            vec![Value::String(args::resource_name(dim))],
        ));
    }
    let at_dest = input.rest();
    let Some(dest) = read_block(&mut input, call, ctx) else {
        return bad_pos(&words(at_dest), 3, true);
    };
    let mut strict = false;
    let mut masked = false;
    let mut filter = None;
    let mut mode = CloneMode::Normal;
    let mut word = input.word();
    if word == Some("strict") {
        strict = true;
        word = input.word();
    }
    match word {
        None => {}
        Some("replace") => {}
        Some("masked") => masked = true,
        Some("filtered") => {
            let Some(name) = input.balanced() else {
                return usage("/clone … filtered <filter> [force|move|normal]");
            };
            filter = match BlockPredicate::read(ctx, call, name) {
                Ok(filter) => Some(filter),
                Err(outcome) => return outcome,
            };
        }
        Some(_) => {
            return usage(
                "/clone … <destination> [replace|masked|filtered|strict] [force|move|normal]",
            );
        }
    }
    if !read_clone_mode(&mut input, &mut mode) {
        return usage("/clone … [force|move|normal]");
    }
    let mask = if let Some(filter) = &filter {
        CloneMask::Filtered(filter)
    } else if masked {
        CloneMask::Masked
    } else {
        CloneMask::Replace
    };
    match ctx.plan.clone_blocks(begin, end, dest, mask, mode, strict) {
        Ok(count) => Outcome::Feedback(translate(
            "commands.clone.success",
            vec![Value::from(count)],
        )),
        Err(CloneError::Overlap) => {
            Outcome::Feedback(translate("commands.clone.overlap", Vec::new()))
        }
        Err(CloneError::TooBig { limit, volume }) => Outcome::Feedback(translate(
            "commands.clone.toobig",
            vec![Value::from(limit), Value::from(volume)],
        )),
        Err(CloneError::Unloaded) => failed("argument.pos.unloaded", Vec::new()),
        Err(CloneError::OutOfBounds) => failed("argument.pos.outofworld", Vec::new()),
        Err(CloneError::Failed | CloneError::BadDimension) => {
            failed("commands.clone.failed", Vec::new())
        }
    }
}

fn read_block(input: &mut args::Input<'_>, call: &Call<'_>, ctx: &Context<'_>) -> Option<[i32; 3]> {
    let (x, y, z) = (input.word()?, input.word()?, input.word()?);
    let coords = args::coords3(x, y, z)?;
    Some(args::block_pos(
        coords,
        call.position(ctx),
        ctx.basis(call.source),
    ))
}

fn read_clone_mode(input: &mut args::Input<'_>, mode: &mut CloneMode) -> bool {
    match input.word() {
        None => true,
        Some("force") => {
            *mode = CloneMode::Force;
            true
        }
        Some("move") => {
            *mode = CloneMode::Move;
            true
        }
        Some("normal") => {
            *mode = CloneMode::Normal;
            true
        }
        Some(_) => false,
    }
}

/// `/worldborder`.
pub(super) fn worldborder(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let now = ctx.plan.border_now();
    let route: Vec<&str> = call.path.iter().map(String::as_str).collect();
    match route.as_slice() {
        ["get"] => {
            let size = ctx
                .vars()
                .border_at(ctx.plan.active_dimension(), now)
                .size_at(now);
            Outcome::Feedback(translate(
                "commands.worldborder.get",
                vec![json!(format!("{size:.0}"))],
            ))
        }
        ["set"] => resize_border(ctx, &mut input, now, false),
        ["add"] => resize_border(ctx, &mut input, now, true),
        ["center"] => {
            let (Some(x), Some(z)) = (input.word(), input.word()) else {
                return usage("/worldborder center <pos>");
            };
            let Some((x, z)) = column_xz(x, z, call, ctx) else {
                return failed("argument.pos2d.incomplete", Vec::new());
            };
            // `Math.abs(x) > 2.9999984E7`: центр за краем мира.
            if x.abs().max(z.abs()) > 29_999_984.0 {
                return failed(
                    "commands.worldborder.set.failed.far",
                    vec![json!("2.9999984E7")],
                );
            }
            let dim = ctx.plan.active_dimension();
            let Some((x, z)) = ctx.plan.border_center_event(dim, x, z) else {
                return Outcome::Feedback(translate(
                    "commands.worldborder.center.failed",
                    Vec::new(),
                ));
            };
            if !ctx.vars().set_border_center(dim, x, z) {
                return Outcome::Feedback(translate(
                    "commands.worldborder.center.failed",
                    Vec::new(),
                ));
            }
            ctx.plan.broadcast_border_center(x, z);
            Outcome::Feedback(translate(
                "commands.worldborder.center.success",
                vec![json!(format!("{x:.2}")), json!(format!("{z:.2}"))],
            ))
        }
        ["damage", "amount"] => border_damage(ctx, &mut input, true),
        ["damage", "buffer"] => border_damage(ctx, &mut input, false),
        ["warning", "distance"] => border_warning(ctx, &mut input, true),
        ["warning", "time"] => border_warning(ctx, &mut input, false),
        _ => usage("/worldborder <set|add|center|damage|warning|get>"),
    }
}

fn resize_border(
    ctx: &Context<'_>,
    input: &mut args::Input<'_>,
    now: i64,
    adding: bool,
) -> Outcome {
    let Some(distance) = input.word().and_then(|token| token.parse::<f64>().ok()) else {
        return usage("/worldborder <set|add> <distance> [<time>]");
    };
    let ticks = match input.word() {
        None => 0,
        Some(token) => match args::time_ticks(token).filter(|ticks| *ticks >= 0) {
            Some(ticks) => ticks,
            None => return usage("/worldborder <set|add> <distance> [<time>]"),
        },
    };
    let dim = ctx.plan.active_dimension();
    let before = ctx.vars().border_at(dim, now).size_at(now);
    let (distance, ticks, adding) = {
        let target = if adding { before + distance } else { distance };
        match ctx.plan.border_bounds_event(dim, before, target, ticks) {
            Some((size, ticks)) if (size - target).abs() > 1e-9 => (size, ticks, false),
            Some((_, ticks)) => (distance, ticks, adding),
            // Отменённую границу ваниль всё равно подтверждает: размер прежний.
            None => (before, 0, false),
        }
    };
    match ctx.vars().resize_border(dim, distance, ticks, now, adding) {
        super::state::BorderResize::Immediate(size) => {
            ctx.plan.broadcast_border_size(size);
            Outcome::Feedback(translate(
                "commands.worldborder.set.immediate",
                vec![json!(format!("{size:.1}"))],
            ))
        }
        super::state::BorderResize::Grow { size, ticks } => {
            ctx.plan.broadcast_border_lerp(before, size, ticks);
            Outcome::Feedback(translate(
                "commands.worldborder.set.grow",
                vec![json!(format!("{size:.1}")), seconds(ticks)],
            ))
        }
        super::state::BorderResize::Shrink { size, ticks } => {
            ctx.plan.broadcast_border_lerp(before, size, ticks);
            Outcome::Feedback(translate(
                "commands.worldborder.set.shrink",
                vec![json!(format!("{size:.1}")), seconds(ticks)],
            ))
        }
        super::state::BorderResize::NoChange => Outcome::Feedback(translate(
            "commands.worldborder.set.failed.nochange",
            Vec::new(),
        )),
        super::state::BorderResize::TooSmall => Outcome::Feedback(translate(
            "commands.worldborder.set.failed.small",
            Vec::new(),
        )),
        super::state::BorderResize::TooBig => {
            failed("commands.worldborder.set.failed.big", Vec::new())
        }
    }
}

fn border_damage(ctx: &Context<'_>, input: &mut args::Input<'_>, amount: bool) -> Outcome {
    let Some(value) = input
        .word()
        .and_then(|token| token.parse::<f32>().ok())
        .filter(|v| *v >= 0.0)
    else {
        return usage("/worldborder damage <amount|buffer> <value>");
    };
    let changed = if amount {
        ctx.vars()
            .set_border_damage(ctx.plan.active_dimension(), Some(value), None)
    } else {
        ctx.vars()
            .set_border_damage(ctx.plan.active_dimension(), None, Some(value))
    };
    if !changed {
        let key = if amount {
            "commands.worldborder.damage.amount.failed"
        } else {
            "commands.worldborder.damage.buffer.failed"
        };
        return Outcome::Feedback(translate(key, Vec::new()));
    }
    let key = if amount {
        "commands.worldborder.damage.amount.success"
    } else {
        "commands.worldborder.damage.buffer.success"
    };
    success(key, vec![json!(format!("{value:.2}"))], value as i32)
}

fn border_warning(ctx: &Context<'_>, input: &mut args::Input<'_>, distance: bool) -> Outcome {
    let value = if distance {
        input
            .word()
            .and_then(|token| token.parse::<i32>().ok())
            .filter(|v| *v >= 0)
    } else {
        input
            .word()
            .and_then(args::time_ticks)
            .filter(|ticks| *ticks >= 0)
            .and_then(|ticks| i32::try_from(ticks).ok())
    };
    let Some(value) = value else {
        return usage("/worldborder warning <distance|time> <value>");
    };
    let changed = if distance {
        ctx.vars()
            .set_border_warning(ctx.plan.active_dimension(), Some(value), None)
    } else {
        ctx.vars()
            .set_border_warning(ctx.plan.active_dimension(), None, Some(value))
    };
    if !changed {
        let key = if distance {
            "commands.worldborder.warning.distance.failed"
        } else {
            "commands.worldborder.warning.time.failed"
        };
        return Outcome::Feedback(translate(key, Vec::new()));
    }
    ctx.plan
        .broadcast_border_warning(distance.then_some(value), (!distance).then_some(value));
    let key = if distance {
        "commands.worldborder.warning.distance.success"
    } else {
        "commands.worldborder.warning.time.success"
    };
    let shown = if distance {
        Value::from(value)
    } else {
        seconds(i64::from(value))
    };
    success(key, vec![shown], value)
}

/// `formatTicksToSeconds`.
fn seconds(ticks: i64) -> Value {
    json!(format!("{:.2}", ticks as f64 / 20.0))
}

/// `Vec2Argument` с выравниванием: целое число — центр блока.
fn column_xz(x: &str, z: &str, call: &Call<'_>, ctx: &Context<'_>) -> Option<(f64, f64)> {
    let coords = [args::Coord::parse(x)?, args::Coord::parse(z)?];
    let base = call.position(ctx);
    let world = ctx
        .basis(call.source)
        .resolve([coords[0], args::Coord::Abs(base[1]), coords[1]], base);
    let centre = |token: &str, value: f64| {
        let whole = !token.starts_with(['~', '^']) && !token.contains('.');
        // `Vec2` хранит float.
        f64::from((if whole { value + 0.5 } else { value }) as f32)
    };
    Some((centre(x, world[0]), centre(z, world[2])))
}

fn fillbiome_spec() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos};
    let filter = Spec::arg_leaf(
        "filter",
        GAMEMASTERS,
        chunkwake_protocol::text::Parser::ResourceOrTag("minecraft:worldgen/biome"),
        fillbiome,
    );
    // Биом исполняем: `replace` — продолжение, а не обязательный хвост.
    let biome = Spec::arg_leaf(
        "biome",
        GAMEMASTERS,
        chunkwake_protocol::text::Parser::Resource("minecraft:worldgen/biome"),
        fillbiome,
    )
    .with_children(vec![Spec::group("replace", GAMEMASTERS, vec![filter])]);
    Spec::group(
        "fillbiome",
        GAMEMASTERS,
        vec![Spec::arg(
            "from",
            GAMEMASTERS,
            block_pos(),
            vec![Spec::arg("to", GAMEMASTERS, block_pos(), vec![biome])],
        )],
    )
    .with_handler(fillbiome)
}

/// Узел-аргумент с обработчиком, но без `executable`: строка продолжается
/// дальше (`/setblock <pos> <block>`).
fn arg_group(
    name: &str,
    level: i32,
    parser: chunkwake_protocol::text::Parser,
    handler: super::dispatch::Handler,
) -> super::dispatch::Spec {
    super::dispatch::Spec::arg_group(name, level, parser, handler)
}

fn clone_modes(handler: super::dispatch::Handler) -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::GAMEMASTERS;
    ["force", "move", "normal"]
        .into_iter()
        .map(|mode| Spec::literal_leaf(mode, GAMEMASTERS, handler))
        .collect()
}

fn clone_masks(handler: super::dispatch::Handler, with_strict: bool) -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_predicate};
    let filter = Spec::arg_leaf("filter", GAMEMASTERS, block_predicate(), handler)
        .with_children(clone_modes(handler));
    let mut nodes = vec![
        Spec::group("filtered", GAMEMASTERS, vec![filter]),
        Spec::exec("masked", GAMEMASTERS, handler, clone_modes(handler)),
        Spec::exec("replace", GAMEMASTERS, handler, clone_modes(handler)),
    ];
    if with_strict {
        nodes.push(Spec::exec(
            "strict",
            GAMEMASTERS,
            handler,
            clone_masks(handler, false),
        ));
    }
    nodes
}

fn clone_destination(handler: super::dispatch::Handler) -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos};
    Spec::arg_leaf("destination", GAMEMASTERS, block_pos(), handler)
        .with_children(clone_masks(handler, true))
}

fn clone_end(handler: super::dispatch::Handler) -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos, dimension};
    Spec::arg(
        "end",
        GAMEMASTERS,
        block_pos(),
        vec![
            clone_destination(handler),
            Spec::group(
                "to",
                GAMEMASTERS,
                vec![Spec::arg(
                    "targetDimension",
                    GAMEMASTERS,
                    dimension(),
                    vec![clone_destination(handler)],
                )],
            ),
        ],
    )
}

fn clone_spec() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos, dimension};
    let begin = Spec::arg("begin", GAMEMASTERS, block_pos(), vec![clone_end(clone)]);
    Spec::group(
        "clone",
        GAMEMASTERS,
        vec![
            begin,
            Spec::group(
                "from",
                GAMEMASTERS,
                vec![Spec::arg(
                    "sourceDimension",
                    GAMEMASTERS,
                    dimension(),
                    vec![Spec::arg(
                        "begin",
                        GAMEMASTERS,
                        block_pos(),
                        vec![clone_end(clone)],
                    )],
                )],
            ),
        ],
    )
    .with_handler(clone)
}

fn worldborder_distance(handler: super::dispatch::Handler) -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, double, time};
    use super::state::BORDER_MAX_SIZE;
    Spec::arg_leaf(
        "distance",
        GAMEMASTERS,
        double(-BORDER_MAX_SIZE, BORDER_MAX_SIZE),
        handler,
    )
    .with_children(vec![Spec::arg_leaf("time", GAMEMASTERS, time(0), handler)])
}

fn worldborder_spec() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, float, int, time};
    Spec::group(
        "worldborder",
        GAMEMASTERS,
        vec![
            Spec::group("add", GAMEMASTERS, vec![worldborder_distance(worldborder)]),
            Spec::group(
                "center",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "pos",
                    GAMEMASTERS,
                    chunkwake_protocol::text::Parser::Vec2(true),
                    worldborder,
                )],
            ),
            Spec::group(
                "damage",
                GAMEMASTERS,
                vec![
                    Spec::group(
                        "amount",
                        GAMEMASTERS,
                        vec![Spec::arg_leaf(
                            "damagePerBlock",
                            GAMEMASTERS,
                            float(0.0, f32::MAX as f64),
                            worldborder,
                        )],
                    ),
                    Spec::group(
                        "buffer",
                        GAMEMASTERS,
                        vec![Spec::arg_leaf(
                            "distance",
                            GAMEMASTERS,
                            float(0.0, f32::MAX as f64),
                            worldborder,
                        )],
                    ),
                ],
            ),
            Spec::literal_leaf("get", GAMEMASTERS, worldborder),
            Spec::group("set", GAMEMASTERS, vec![worldborder_distance(worldborder)]),
            Spec::group(
                "warning",
                GAMEMASTERS,
                vec![
                    Spec::group(
                        "distance",
                        GAMEMASTERS,
                        vec![Spec::arg_leaf(
                            "distance",
                            GAMEMASTERS,
                            int(0, i32::MAX),
                            worldborder,
                        )],
                    ),
                    Spec::group(
                        "time",
                        GAMEMASTERS,
                        vec![Spec::arg_leaf("time", GAMEMASTERS, time(0), worldborder)],
                    ),
                ],
            ),
        ],
    )
    .with_handler(worldborder)
}

/// Узлы дерева команд мира: форма сверена с ванильным `commands.json` 26.3.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, column_pos};

    let duration = |handler: super::dispatch::Handler| {
        Spec::arg_leaf("duration", GAMEMASTERS, super::registry::time(1), handler)
    };
    vec![
        clone_spec(),
        worldborder_spec(),
        Spec::group(
            "setblock",
            GAMEMASTERS,
            vec![
                arg_group("pos", GAMEMASTERS, super::registry::block_pos(), setblock)
                    .with_children(vec![
                        Spec::arg_leaf(
                            "block",
                            GAMEMASTERS,
                            super::registry::block_state(),
                            setblock,
                        )
                        .with_children(
                            ["destroy", "keep", "replace", "strict"]
                                .into_iter()
                                .map(|mode| Spec::literal_leaf(mode, GAMEMASTERS, setblock))
                                .collect(),
                        ),
                    ]),
            ],
        ),
        Spec::group(
            "fill",
            GAMEMASTERS,
            vec![
                arg_group("from", GAMEMASTERS, super::registry::block_pos(), fill).with_children(
                    vec![
                        arg_group("to", GAMEMASTERS, super::registry::block_pos(), fill)
                            .with_children(vec![fill_block()]),
                    ],
                ),
            ],
        ),
        fillbiome_spec(),
        Spec::group(
            "summon",
            GAMEMASTERS,
            vec![
                Spec::arg_leaf(
                    "entity",
                    GAMEMASTERS,
                    super::registry::entity_type(),
                    summon,
                )
                .with_children(vec![
                    Spec::arg_leaf("pos", GAMEMASTERS, super::registry::vec3(), summon)
                        .with_children(vec![Spec::arg_leaf(
                            "nbt",
                            GAMEMASTERS,
                            super::registry::nbt_compound(),
                            summon,
                        )]),
                ]),
            ],
        ),
        // weather: корень не исполняем (нужен вид погоды), как в ванили.
        Spec::group(
            "weather",
            GAMEMASTERS,
            ["clear", "rain", "thunder"]
                .into_iter()
                .map(|kind| Spec::exec(kind, GAMEMASTERS, weather, vec![duration(weather)]))
                .collect(),
        ),
        Spec::exec("gamerule", GAMEMASTERS, gamerule, gamerule_nodes()),
        Spec::exec(
            "setworldspawn",
            GAMEMASTERS,
            setworldspawn,
            vec![
                Spec::arg_leaf(
                    "pos",
                    GAMEMASTERS,
                    super::registry::block_pos(),
                    setworldspawn,
                )
                .with_children(vec![Spec::arg_leaf(
                    "rotation",
                    GAMEMASTERS,
                    super::registry::rotation(),
                    setworldspawn,
                )]),
            ],
        ),
        Spec::group(
            "forceload",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "add",
                    GAMEMASTERS,
                    vec![
                        Spec::arg_leaf("from", GAMEMASTERS, column_pos(), forceload).with_children(
                            vec![Spec::arg_leaf("to", GAMEMASTERS, column_pos(), forceload)],
                        ),
                    ],
                ),
                Spec::group(
                    "remove",
                    GAMEMASTERS,
                    vec![
                        Spec::literal_leaf("all", GAMEMASTERS, forceload),
                        Spec::arg_leaf("from", GAMEMASTERS, column_pos(), forceload).with_children(
                            vec![Spec::arg_leaf("to", GAMEMASTERS, column_pos(), forceload)],
                        ),
                    ],
                ),
                Spec::exec(
                    "query",
                    GAMEMASTERS,
                    forceload,
                    vec![Spec::arg_leaf("pos", GAMEMASTERS, column_pos(), forceload)],
                ),
            ],
        ),
        locate_spec(),
    ]
}

/// `/locate biome|poi|structure` в форме ванили 26.3.
fn locate_spec() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::GAMEMASTERS;
    use chunkwake_protocol::text::Parser;
    let arg = |name: &str, parser: Parser| Spec::arg_leaf(name, GAMEMASTERS, parser, locate);
    Spec::group(
        "locate",
        GAMEMASTERS,
        vec![
            Spec::group(
                "biome",
                GAMEMASTERS,
                vec![arg(
                    "biome",
                    Parser::ResourceOrTag("minecraft:worldgen/biome"),
                )],
            ),
            Spec::group(
                "poi",
                GAMEMASTERS,
                vec![arg(
                    "poi",
                    Parser::ResourceOrTag("minecraft:point_of_interest_type"),
                )],
            ),
            Spec::group(
                "structure",
                GAMEMASTERS,
                vec![arg(
                    "structure",
                    Parser::ResourceOrTag("minecraft:worldgen/structure"),
                )],
            ),
        ],
    )
    .with_handler(locate)
}

/// Хвост `/fill … <block>`: режимы и фильтр `replace`.
fn fill_block() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_predicate};
    let plain = |mode: &str| Spec::literal_leaf(mode, GAMEMASTERS, fill);
    let filter =
        Spec::arg_leaf("filter", GAMEMASTERS, block_predicate(), fill).with_children(vec![
            plain("destroy"),
            plain("hollow"),
            plain("outline"),
            plain("strict"),
        ]);
    Spec::arg_leaf("block", GAMEMASTERS, super::registry::block_state(), fill).with_children(vec![
        plain("destroy"),
        plain("hollow"),
        plain("keep"),
        plain("outline"),
        Spec::exec("replace", GAMEMASTERS, fill, vec![filter]),
        plain("strict"),
    ])
}

/// Правила объявлены в дереве поимённо, как в ванили: клиент подсказывает их.
fn gamerule_nodes() -> Vec<super::dispatch::Spec> {
    use super::registry::GAMEMASTERS;
    super::state::rule_specs()
        .into_iter()
        .flat_map(|(name, parser)| {
            [
                (format!("minecraft:{name}"), parser.clone()),
                (name, parser),
            ]
        })
        .map(|(name, parser)| {
            super::dispatch::Spec::exec(
                &name,
                GAMEMASTERS,
                gamerule,
                vec![super::dispatch::Spec::arg_leaf(
                    "value",
                    GAMEMASTERS,
                    parser,
                    gamerule,
                )],
            )
        })
        .collect()
}

/// `/setworldspawn [<pos> [<rotation>]]`.
fn setworldspawn(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let pos = match (input.word(), input.word(), input.word()) {
        (Some(x), Some(y), Some(z)) => {
            let Some(c) = args::coords3(x, y, z) else {
                return usage("/setworldspawn [x] [y] [z]");
            };
            ctx.basis(call.source).resolve(c, call.position(ctx))
        }
        _ => call.position(ctx),
    };
    let look = match (input.word(), input.word()) {
        (None, _) => (0.0, 0.0),
        (Some(yaw), None) => {
            return call.syntax(
                "setworldspawn",
                yaw,
                false,
                "argument.rotation.incomplete",
                Vec::new(),
            );
        }
        (Some(yaw), Some(pitch)) => {
            let own = call
                .source
                .uuid
                .and_then(|uuid| ctx.pose(uuid))
                .map_or((0.0, 0.0), |(_, yaw, pitch)| (yaw, pitch));
            let axis = |token: &str, base: f32| match token.strip_prefix('~') {
                Some("") => Some(base),
                Some(rest) => rest.parse::<f32>().ok().map(|v| base + v),
                None => token.parse().ok(),
            };
            let (Some(yaw), Some(pitch)) = (axis(yaw, own.0), axis(pitch, own.1)) else {
                return usage("/setworldspawn [<pos>] [<rotation>]");
            };
            // `RespawnData.of`.
            let mut yaw = yaw.rem_euclid(360.0);
            if yaw >= 180.0 {
                yaw -= 360.0;
            }
            (yaw, pitch.clamp(-90.0, 90.0))
        }
    };
    let pos = pos.map(f64::floor);
    let dim = ctx.plan.active_dimension();
    ctx.plan.spawn_change_event();
    if ctx.vars().set_world_spawn(dim.key(), pos, look) {
        ctx.plan.broadcast_world_spawn();
    }
    success(
        "commands.setworldspawn.success",
        vec![
            Value::from(pos[0] as i64),
            Value::from(pos[1] as i64),
            Value::from(pos[2] as i64),
            json!(look.0),
            json!(look.1),
            json!(dim.key()),
        ],
        1,
    )
}

/// `/locate biome` ищет по климату. `structure` — по сиду среди поставленных
/// наборов. `poi` — по блокам уже загруженных чанков.
fn locate(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(kind) = call.path.first().map(String::as_str) else {
        return usage("/locate <biome|poi|structure> <id>");
    };
    let Some(name) = input.word() else {
        return usage("/locate <biome|poi|structure> <id>");
    };
    let mut name = args::resource_name(name);
    let here = call.position(ctx);
    let origin = [
        here[0].floor() as i32,
        here[1].floor() as i32,
        here[2].floor() as i32,
    ];
    let (key, found) = match kind {
        "biome" if name.starts_with('#') => {
            // `showLocateResult`: у тега в скобках — найденный биом.
            let found = ctx.plan.locate_biome_tag(&name, origin);
            (
                "commands.locate.biome.success",
                found.map(|(biome, at)| {
                    name = format!("{name} ({biome})");
                    at
                }),
            )
        }
        "biome" => (
            "commands.locate.biome.success",
            ctx.plan.locate_biome(&name, origin),
        ),
        "poi" => (
            "commands.locate.poi.success",
            ctx.plan.locate_poi(&name, origin),
        ),
        "structure" => (
            "commands.locate.structure.success",
            ctx.plan.locate_structure(&name, origin),
        ),
        _ => return usage("/locate <biome|poi|structure> <id>"),
    };
    let Some(found) = found else {
        return failed(
            &format!("commands.locate.{kind}.not_found"),
            vec![json!({"text": name})],
        );
    };
    // `showLocateResult`: высота только у биома; расстояние — `Mth.floor` от
    // `float`-корня, по горизонтали без высоты.
    let include_y = kind == "biome";
    let d = |i: usize| (found[i] - origin[i]) as i64;
    let square = if include_y {
        d(0) * d(0) + d(1) * d(1) + d(2) * d(2)
    } else {
        d(0) * d(0) + d(2) * d(2)
    };
    let distance = ((square as f32).sqrt()).floor() as i32;
    Outcome::Feedback(translate(
        key,
        vec![
            json!({"text": name}),
            coordinates_with(found, include_y),
            Value::from(distance),
        ],
    ))
}

/// Прямоугольник `/forceload` не больше этого числа чанков.
const FORCELOAD_LIMIT: i64 = 256;

/// `/forceload add|remove|query`: подкоманда — литерал дерева, поэтому
/// берётся из [`Call::path`]. Координаты — `column_pos` (блок X Z → чанк).
fn forceload(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let sub = call
        .path
        .first()
        .map(String::as_str)
        .or_else(|| input.word());
    match sub {
        Some("add") => forceload_rect(ctx, call, &mut input, true),
        Some("remove") => {
            if call.path.iter().any(|p| p == "all") || input.peek_word() == Some("all") {
                let _ = input.word();
                if input.word().is_some() {
                    return usage("/forceload remove all");
                }
                let count = ctx.plan.clear_force_loads();
                if count == 0 {
                    return failed("commands.forceload.removed.failure", Vec::new());
                }
                let dim = Value::from(ctx.plan.active_dimension().key());
                return Outcome::Feedback(translate(
                    "commands.forceload.removed.all",
                    vec![Value::from(count as i32), dim],
                ));
            }
            forceload_rect(ctx, call, &mut input, false)
        }
        Some("query") => forceload_query(ctx, call, &mut input),
        _ => usage("/forceload add|remove|query"),
    }
}

fn forceload_rect(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut args::Input<'_>,
    add: bool,
) -> Outcome {
    let (from, to) = match forceload_area(call, ctx, input) {
        Ok(Some(area)) => area,
        Ok(None) => {
            return usage(if add {
                "/forceload add <from> [<to>]"
            } else {
                "/forceload remove <from> [<to>]"
            });
        }
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage(if add {
            "/forceload add <from> [<to>]"
        } else {
            "/forceload remove <from> [<to>]"
        });
    }
    let area = rect_count(from, to);
    if area > FORCELOAD_LIMIT {
        return failed(
            "commands.forceload.toobig",
            vec![
                Value::from(FORCELOAD_LIMIT),
                Value::from(area.min(i32::MAX as i64) as i32),
            ],
        );
    }
    let chunks = chunk_rect(from, to);
    let count = ctx.plan.force_load_chunks(&chunks, add);
    let dim = Value::from(ctx.plan.active_dimension().key());
    if count == 0 {
        let key = if add {
            "commands.forceload.added.failure"
        } else {
            "commands.forceload.removed.failure"
        };
        return failed(key, Vec::new());
    }
    let single = from == to;
    if add {
        if single {
            Outcome::Feedback(translate(
                "commands.forceload.added.single",
                vec![chunk_label(from), dim],
            ))
        } else {
            Outcome::Feedback(translate(
                "commands.forceload.added.multiple",
                vec![
                    Value::from(count as i32),
                    dim,
                    chunk_label(from),
                    chunk_label(to),
                ],
            ))
        }
    } else if single {
        Outcome::Feedback(translate(
            "commands.forceload.removed.single",
            vec![chunk_label(from), dim],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.forceload.removed.multiple",
            vec![
                Value::from(count as i32),
                dim,
                chunk_label(from),
                chunk_label(to),
            ],
        ))
    }
}

fn forceload_query(ctx: &Context<'_>, call: &Call<'_>, input: &mut args::Input<'_>) -> Outcome {
    let dim = Value::from(ctx.plan.active_dimension().key());
    if input.peek_word().is_none() {
        let chunks = ctx.plan.forced_chunk_list();
        let count = chunks.len();
        if count == 0 {
            return failed("commands.forceload.added.none", vec![dim]);
        }
        let shown = chunks
            .iter()
            .map(|chunk| format!("[{}, {}]", chunk.0, chunk.1))
            .collect::<Vec<_>>()
            .join(", ");
        let (key, with) = if count == 1 {
            ("commands.forceload.list.single", vec![dim, json!(shown)])
        } else {
            (
                "commands.forceload.list.multiple",
                vec![Value::from(count), dim, json!(shown)],
            )
        };
        return report(key, with, count as i32);
    }
    let pos = match forceload_area(call, ctx, input) {
        Ok(Some((pos, _))) => pos,
        Ok(None) => return usage("/forceload query [<pos>]"),
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage("/forceload query [<pos>]");
    }
    if ctx.plan.chunk_forced(pos) {
        Outcome::Feedback(translate(
            "commands.forceload.query.success",
            vec![chunk_label(pos), dim],
        ))
    } else {
        failed(
            "commands.forceload.query.failure",
            vec![chunk_label(pos), dim],
        )
    }
}

/// Пара чанковых координат `(from, to)` для `/forceload`.
type ForceloadArea = ((i32, i32), (i32, i32));

/// `Some(None)` — координат нет. `Err` — они битые.
fn forceload_area(
    call: &Call<'_>,
    ctx: &Context<'_>,
    input: &mut args::Input<'_>,
) -> Result<Option<ForceloadArea>, Outcome> {
    let (Some(x), Some(z)) = (input.word(), input.word()) else {
        return Ok(None);
    };
    let Some((x, z)) = column_xz(x, z, call, ctx) else {
        return Err(bad_pos(&[x, z], 2, false));
    };
    let from = (x.floor() as i32 >> 4, z.floor() as i32 >> 4);
    if input.peek_word().is_none() {
        return Ok(Some((from, from)));
    }
    let (Some(x2), Some(z2)) = (input.word(), input.word()) else {
        return Err(usage("/forceload <from> [<to>]"));
    };
    let Some((x2, z2)) = column_xz(x2, z2, call, ctx) else {
        return Err(bad_pos(&[x2, z2], 2, false));
    };
    let to = (x2.floor() as i32 >> 4, z2.floor() as i32 >> 4);
    Ok(Some((from, to)))
}

fn rect_count(from: (i32, i32), to: (i32, i32)) -> i64 {
    let dx = i64::from(from.0.max(to.0)) - i64::from(from.0.min(to.0)) + 1;
    let dz = i64::from(from.1.max(to.1)) - i64::from(from.1.min(to.1)) + 1;
    dx.saturating_mul(dz)
}

fn chunk_rect(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (x0, x1) = (from.0.min(to.0), from.0.max(to.0));
    let (z0, z1) = (from.1.min(to.1), from.1.max(to.1));
    let mut out = Vec::new();
    for x in x0..=x1 {
        for z in z0..=z1 {
            out.push((x, z));
        }
    }
    out
}

fn chunk_label(chunk: (i32, i32)) -> Value {
    json!({"text": format!("[{}, {}]", chunk.0, chunk.1)})
}
