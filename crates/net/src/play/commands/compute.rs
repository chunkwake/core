//! `/compute`: посчитать `context_int_provider` или `context_float_provider`.
//!
//! Контекст `default` даёт исполнителя, `block` — блок в позиции, `entity` —
//! выбранную сущность как `target_entity`. Результат команды — целое: у
//! `float` это `floor(значение * масштаб)`. Сообщение повторяет 26.3, включая
//! сравнение уже округлённого результата с исходным, ещё не умноженным, числом.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, translate};
use super::nbt_path::NbtPath;
use super::registry::{GAMEMASTERS, block_pos, ent};
use super::selector::Target;
use super::snbt;
use crate::play::PlayPlan;
use chunkwake_protocol::text::Parser;
use chunkwake_world::nbt::Tag;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

const MAX_DEPTH: u32 = 32;
const USAGE: &str =
    "/compute <default|block <pos>|entity <target>> <integer|float> <provider> [<scale>]";

/// `/compute default|block|entity integer|float`.
pub(super) fn compute(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    run(ctx, call).unwrap_or_else(|error| error)
}

fn run(ctx: &Context<'_>, call: &Call<'_>) -> Result<Outcome, Outcome> {
    let mut input = args::Input::new(call.rest);
    let asked = Asked::read(ctx, call, &mut input)?;
    let scale = match input.word() {
        Some(word) if asked.float => match word.parse::<f32>() {
            Ok(scale) if scale.is_finite() => scale,
            _ => return Err(Outcome::error("Expected float")),
        },
        _ => 1.0,
    };
    if !input.is_empty() {
        return Err(Outcome::error(USAGE));
    }
    let name = asked.name.as_deref();
    Ok(match asked.value(ctx, call)? {
        // 26.3: `Mth.floor(original * scale)`, а «точное» сообщение —
        // если это целое совпало с ещё не умноженным `original`.
        Num::Float(original) => float_success(name, original, mth_floor(original * scale)),
        Num::Int(result) => exact_success(name, result),
    })
}

/// `compute` как источник `/data modify … compute …`.
pub(super) fn source(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut args::Input<'_>,
) -> Result<Tag, Outcome> {
    let asked = Asked::read(ctx, call, input)?;
    if !input.is_empty() {
        let key = "command.unknown.argument";
        return Err(call.syntax("data", input.rest(), false, key, Vec::new()));
    }
    Ok(match asked.value(ctx, call)? {
        Num::Float(value) => Tag::Float(value),
        Num::Int(value) => Tag::Int(value),
    })
}

/// Разобранный запрос: `default|block <pos>|entity <target>`, вид и провайдер.
struct Asked {
    block: Option<(String, u32)>,
    target_name: Option<String>,
    float: bool,
    roots: Vec<PathBuf>,
    name: Option<String>,
    provider: Value,
}

#[chunkwake_units::own_unit]
impl Asked {
    fn read(
        ctx: &Context<'_>,
        call: &Call<'_>,
        input: &mut args::Input<'_>,
    ) -> Result<Self, Outcome> {
        let (block, target_name) = match input.word() {
            Some("default") => (None, None),
            Some("block") => (block_at(ctx, call, input)?, None),
            Some("entity") => (None, Some(holder_name(&one_target(ctx, call, input)?))),
            _ => return Err(Outcome::error(USAGE)),
        };
        let float = match input.word() {
            Some("float") => true,
            Some("integer") => false,
            _ => return Err(Outcome::error(USAGE)),
        };
        let token = input.balanced().ok_or_else(|| Outcome::error(USAGE))?;
        let roots = data_roots(ctx.plan);
        let registry = if float {
            "context_float_provider"
        } else {
            "context_int_provider"
        };
        let (name, provider) = match parse_provider(token, float, &roots) {
            Ok(parsed) => parsed,
            Err(ParseFail::Syntax(text)) => return Err(Outcome::error(text)),
            Err(ParseFail::NotFound { id }) => {
                return Err(failed(
                    "argument.resource.not_found",
                    vec![json!(id), json!(format!("minecraft:{registry}"))],
                ));
            }
            Err(ParseFail::Bad(text)) => return Err(Outcome::error(text)),
        };
        Ok(Self {
            block,
            target_name,
            float,
            roots,
            name,
            provider,
        })
    }

    fn value(&self, ctx: &Context<'_>, call: &Call<'_>) -> Result<Num, Outcome> {
        let eval = Eval {
            plan: ctx.plan,
            roots: self.roots.clone(),
            block: self.block.clone(),
            origin: call.position(ctx),
            this_name: call.source.uuid.as_ref().map(|_| call.source.name.clone()),
            target_name: self.target_name.clone(),
        };
        let found = if self.float {
            eval_float(&eval, &self.provider, 0).and_then(|value| {
                if value.is_finite() {
                    Ok(Num::Float(value))
                } else {
                    Err(float_token(value))
                }
            })
        } else {
            eval_int(&eval, &self.provider, 0).map(Num::Int)
        };
        found.map_err(|error| invalid(self.name.as_deref(), &error))
    }
}

fn block_at(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut args::Input<'_>,
) -> Result<Option<(String, u32)>, Outcome> {
    let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
        return Err(Outcome::error(USAGE));
    };
    let Some(coords) = args::coords3(x, y, z) else {
        let e = args::pos_error(&[x, y, z], 3, true);
        return Err(super::dispatch::failed(e.key, e.with));
    };
    let pos = args::block_pos(coords, call.position(ctx), ctx.basis(call.source));
    Ok(ctx
        .plan
        .block_state_at(pos)
        .map(|state| (ctx.plan.state_name(state).to_owned(), state)))
}

fn one_target(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut args::Input<'_>,
) -> Result<Target, Outcome> {
    let Some(token) = input.balanced() else {
        return Err(Outcome::error(USAGE));
    };
    let list = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    <[Target; 1]>::try_from(list)
        .map(|[target]| target)
        .map_err(|_| failed("argument.entity.notfound.entity", Vec::new()))
}

fn holder_name(target: &Target) -> String {
    if target.game_mode.is_some() {
        target.name.clone()
    } else {
        target.uuid.to_string()
    }
}

/// Запись датапака или ванили: `folder` — реестр (`instrument`).
pub(crate) fn read_data(plan: &PlayPlan, folder: &str, id: &str) -> Option<Value> {
    load_json(&data_roots(plan), folder, id).ok()
}

fn data_roots(plan: &PlayPlan) -> Vec<PathBuf> {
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

enum ParseFail {
    Syntax(&'static str),
    NotFound { id: String },
    Bad(String),
}

fn parse_provider(
    token: &str,
    float_mode: bool,
    roots: &[PathBuf],
) -> Result<(Option<String>, Value), ParseFail> {
    let token = token.trim();
    if token.starts_with('{') {
        let tag = snbt::parse_value(token).ok_or(ParseFail::Syntax("Expected number provider"))?;
        return Ok((None, tag_to_json(&tag)));
    }
    if looks_numeric(token) {
        if float_mode {
            let number: f32 = token
                .parse()
                .map_err(|_| ParseFail::Syntax("Expected float"))?;
            if !number.is_finite() {
                return Err(ParseFail::Syntax("Expected float"));
            }
            return Ok((None, json!(number as f64)));
        }
        let token = token.strip_prefix('+').unwrap_or(token);
        let number: i32 = token
            .parse()
            .map_err(|_| ParseFail::Syntax("Expected integer"))?;
        return Ok((None, json!(number)));
    }
    let folder = provider_folder(float_mode);
    let id = args::resource_name(token);
    match load_json(roots, folder, &id) {
        Ok(value) => Ok((Some(args::resource_name(&id)), value)),
        Err(LoadError::Missing(id)) => Err(ParseFail::NotFound { id }),
        Err(LoadError::Bad(text)) => Err(ParseFail::Bad(text)),
    }
}

fn looks_numeric(token: &str) -> bool {
    token
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '+' || c == '-' || c == '.')
}

fn provider_folder(float_mode: bool) -> &'static str {
    if float_mode {
        "context_float_provider"
    } else {
        "context_int_provider"
    }
}

enum LoadError {
    Missing(String),
    Bad(String),
}

fn load_json(roots: &[PathBuf], folder: &str, raw_id: &str) -> Result<Value, LoadError> {
    let id = args::resource_name(raw_id.strip_prefix('#').unwrap_or(raw_id));
    let Some((namespace, path)) = id.split_once(':') else {
        return Err(LoadError::Bad(format!("invalid id '{id}'")));
    };
    if !part_ok(namespace, false) || !part_ok(path, true) {
        return Err(LoadError::Bad(format!("invalid id '{id}'")));
    }
    let relative = Path::new("data")
        .join(namespace)
        .join(folder)
        .join(format!("{path}.json"));
    for root in roots {
        let file = root.join(&relative);
        if !file.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|_| LoadError::Bad(format!("could not read '{id}'")))?;
        return serde_json::from_str(&text)
            .map_err(|_| LoadError::Bad(format!("invalid json '{id}'")));
    }
    Err(LoadError::Missing(id))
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

fn tag_to_json(tag: &Tag) -> Value {
    match tag {
        Tag::Byte(value) => json!(value),
        Tag::Short(value) => json!(value),
        Tag::Int(value) => json!(value),
        Tag::Long(value) => json!(value),
        Tag::Float(value) => json!(*value as f64),
        Tag::Double(value) => json!(value),
        Tag::String(value) => json!(value),
        Tag::List(items) => Value::Array(items.iter().map(tag_to_json).collect()),
        Tag::Compound(entries) => {
            let mut object = Map::new();
            for (key, value) in entries {
                object.insert(key.clone(), tag_to_json(value));
            }
            Value::Object(object)
        }
        Tag::ByteArray(items) => json!(items),
        Tag::IntArray(items) => json!(items),
        Tag::LongArray(items) => json!(items),
    }
}

struct Eval<'a> {
    plan: &'a PlayPlan,
    roots: Vec<PathBuf>,
    /// Имя блока и id состояния. Пусто вне `compute block`.
    block: Option<(String, u32)>,
    /// Точка выполнения: от неё берётся биом атрибута окружения.
    origin: [f64; 3],
    this_name: Option<String>,
    target_name: Option<String>,
}

fn eval_int(eval: &Eval<'_>, value: &Value, depth: u32) -> Result<i32, String> {
    match eval_num(eval, value, false, depth)? {
        Num::Int(value) => Ok(value),
        Num::Float(_) => Err("not an integer".into()),
    }
}

fn eval_float(eval: &Eval<'_>, value: &Value, depth: u32) -> Result<f32, String> {
    match eval_num(eval, value, true, depth)? {
        Num::Float(value) => Ok(value),
        Num::Int(_) => Err("not a float".into()),
    }
}

enum Num {
    Int(i32),
    Float(f32),
}

fn eval_num(eval: &Eval<'_>, value: &Value, float_mode: bool, depth: u32) -> Result<Num, String> {
    if depth > MAX_DEPTH {
        return Err("provider recursion".into());
    }
    match value {
        Value::Number(number) => {
            if float_mode {
                finite(number.as_f64().ok_or("invalid number")? as f32)
            } else {
                Ok(Num::Int(json_i32(number)?))
            }
        }
        Value::String(id) => {
            let loaded = load_json(&eval.roots, provider_folder(float_mode), id).map_err(
                |error| match error {
                    LoadError::Missing(id) => format!("unknown provider '{id}'"),
                    LoadError::Bad(text) => text,
                },
            )?;
            eval_num(eval, &loaded, float_mode, depth + 1)
        }
        Value::Object(object) => eval_object(eval, object, float_mode, depth),
        _ => Err("invalid provider".into()),
    }
}

fn eval_object(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .map(bare)
        .ok_or_else(|| "missing provider type".to_owned())?;
    let next = depth + 1;
    match kind {
        "constant" => {
            let value = object.get("value").ok_or("missing value")?;
            eval_num(eval, value, float_mode, next)
        }
        "add" | "mul" | "min" | "max" | "avg" => reduce(eval, object, float_mode, next, kind),
        "sub" | "div" | "mod" | "floor_div" | "floor_mod" => {
            binary(eval, object, float_mode, next, kind)
        }
        "abs" | "negate" | "floor" | "ceil" | "round" | "truncate" | "sqrt" | "sin" | "cos" => {
            unary(eval, object, float_mode, next, kind)
        }
        "pow" => power(eval, object, float_mode, next),
        "length" => length(eval, object, next),
        "from_float" => from_float(eval, object, float_mode, next),
        "from_int" => from_int(eval, object, float_mode, next),
        "conditional" => conditional(eval, object, float_mode, next),
        "number_dispatcher" => dispatcher(eval, object, float_mode, next),
        "weighted_list" => weighted(eval, object, float_mode, next),
        "uniform" => uniform(eval, object, float_mode, next),
        "binomial" => binomial(eval, object, float_mode, next),
        "score" => score(eval, object, float_mode, next),
        "storage" => storage(eval, object, float_mode, next),
        "environment_attribute" => environment_attribute(eval, object, float_mode),
        "enchantment_level" => {
            if float_mode {
                enchantment_level(object)
            } else {
                Err("unknown provider type 'enchantment_level'".into())
            }
        }
        other => Err(format!("unknown provider type '{other}'")),
    }
}

/// `minecraft:environment_attribute`: число атрибута в точке выполнения.
///
/// Слои, как у ванили, от слабого к сильному: значение по умолчанию, измерение,
/// биом, таймлайны по времени суток. Погода затемняет только
/// `gameplay/sky_light_level` в обычном мире.
fn environment_attribute(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
) -> Result<Num, String> {
    let raw = object
        .get("attribute")
        .and_then(Value::as_str)
        .ok_or("missing attribute")?;
    let value = resolve_environment(eval, raw)?;
    if float_mode {
        finite(value)
    } else {
        Ok(Num::Int(mth_floor(value)))
    }
}

/// `minecraft:enchantment_level`: `amount` — величина от уровня чар.
///
/// Уровень берётся из параметра контекста лута `enchantment_level`. Команда
/// `/compute` этот параметр не задаёт, поэтому провайдер недействителен.
fn enchantment_level(object: &Map<String, Value>) -> Result<Num, String> {
    let amount = object.get("amount").ok_or("missing amount")?;
    level_amount(amount, 0)?;
    Err("missing parameter enchantment_level".into())
}

fn resolve_environment(eval: &Eval<'_>, raw: &str) -> Result<f32, String> {
    let mut value = float_default(bare(raw));
    let dim = eval.plan.active_dimension().key();
    let mut timelines = None;
    if let Ok(dimension) = load_json(&eval.roots, "dimension_type", dim) {
        if let Some(layer) = dimension.get("attributes").and_then(Value::as_object) {
            value = fold_attribute(layer, raw, value)?;
        }
        timelines = dimension.get("timelines").cloned();
    }
    let block = [
        eval.origin[0].floor() as i32,
        eval.origin[1].floor() as i32,
        eval.origin[2].floor() as i32,
    ];
    if let Some(biome) = eval.plan.biome_name_at(block)
        && let Ok(biome) = load_json(&eval.roots, "worldgen/biome", &biome)
        && let Some(layer) = biome.get("attributes").and_then(Value::as_object)
    {
        value = fold_attribute(layer, raw, value)?;
    }
    if let Some(listed) = timelines {
        let ticks = eval.plan.day_time() as f64;
        for id in timeline_ids(&eval.roots, &listed) {
            let Ok(timeline) = load_json(&eval.roots, "timeline", &id) else {
                continue;
            };
            value = fold_timeline(&timeline, raw, value, ticks)?;
        }
    }
    if bare(raw) == "gameplay/sky_light_level" && dim == "minecraft:overworld" {
        let (rain, thunder) = *eval.plan.weather_levels.lock().unwrap();
        value = value.map(|level| weather_sky_light(level, rain, thunder));
    }
    value.ok_or_else(|| format!("attribute '{raw}' is not numeric"))
}

/// Числовые атрибуты окружения и их значения по умолчанию (26.3).
fn float_default(name: &str) -> Option<f32> {
    Some(match name {
        "audio/music_volume" => 1.0,
        "gameplay/cat_waking_up_gift_chance" => 0.0,
        "gameplay/sky_light_level" => 15.0,
        "gameplay/surface_slime_spawn_chance" => 0.0,
        "gameplay/turtle_egg_hatch_chance" => 0.002,
        "visual/cloud_fog_end_distance" => 2048.0,
        "visual/cloud_height" => 192.33,
        "visual/fog_end_distance" => 1024.0,
        "visual/fog_start_distance" => 0.0,
        "visual/moon_angle" => 0.0,
        "visual/sky_fog_end_distance" => 512.0,
        "visual/sky_light_factor" => 1.0,
        "visual/star_angle" => 0.0,
        "visual/star_brightness" => 0.0,
        "visual/sun_angle" => 0.0,
        "visual/water_fog_end_distance" => 96.0,
        "visual/water_fog_start_distance" => -8.0,
        _ => return None,
    })
}

fn fold_attribute(
    layer: &Map<String, Value>,
    raw: &str,
    current: Option<f32>,
) -> Result<Option<f32>, String> {
    let Some(entry) = attribute_entry(layer, raw) else {
        return Ok(current);
    };
    read_attribute(entry, current).map(Some)
}

fn fold_timeline(
    timeline: &Value,
    raw: &str,
    current: Option<f32>,
    ticks: f64,
) -> Result<Option<f32>, String> {
    let Some(tracks) = timeline.get("tracks").and_then(Value::as_object) else {
        return Ok(current);
    };
    let Some(track) = attribute_entry(tracks, raw) else {
        return Ok(current);
    };
    let Some(sample) = sample_track(track, ticks, timeline.get("period_ticks")) else {
        return Ok(current);
    };
    let modifier = track
        .get("modifier")
        .and_then(Value::as_str)
        .unwrap_or("override");
    let base = current.ok_or_else(|| "attribute has no numeric base".to_owned())?;
    apply_modifier(modifier, base, sample).map(Some)
}

fn attribute_entry<'a>(layer: &'a Map<String, Value>, raw: &str) -> Option<&'a Value> {
    let prefixed;
    let key = if raw.contains(':') {
        raw
    } else {
        prefixed = format!("minecraft:{raw}");
        prefixed.as_str()
    };
    layer.get(key).or_else(|| layer.get(bare(raw)))
}

fn read_attribute(entry: &Value, current: Option<f32>) -> Result<f32, String> {
    if let Some(number) = entry.as_f64() {
        return Ok(number as f32);
    }
    let object = entry
        .as_object()
        .ok_or_else(|| "attribute is not numeric".to_owned())?;
    if let Some(modifier) = object.get("modifier").and_then(Value::as_str) {
        let argument = object
            .get("argument")
            .and_then(Value::as_f64)
            .ok_or_else(|| "attribute is not numeric".to_owned())? as f32;
        let base = current.ok_or_else(|| "attribute has no numeric base".to_owned())?;
        return apply_modifier(modifier, base, argument);
    }
    Err("attribute is not numeric".into())
}

fn apply_modifier(name: &str, current: f32, argument: f32) -> Result<f32, String> {
    Ok(match bare(name) {
        "add" => current + argument,
        "subtract" => current - argument,
        "multiply" => current * argument,
        "minimum" => current.min(argument),
        "maximum" => current.max(argument),
        "override" => argument,
        other => return Err(format!("unsupported modifier '{other}'")),
    })
}

/// Дождь и гроза тянут `gameplay/sky_light_level` к 4, как `WeatherAttributes`.
fn weather_sky_light(mut level: f32, rain: f32, thunder: f32) -> f32 {
    let lerp = |share: f32, from: f32, to: f32| from + share * (to - from);
    let rain_only = (rain - thunder).max(0.0);
    if rain_only > 0.0 {
        level = lerp(rain_only, level, lerp(0.3125, level, 4.0));
    }
    if thunder > 0.0 {
        level = lerp(thunder, level, lerp(0.52734375, level, 4.0));
    }
    level
}

fn timeline_ids(roots: &[PathBuf], value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    collect_timelines(roots, value, &mut out, &mut seen);
    out
}

fn collect_timelines(
    roots: &[PathBuf],
    value: &Value,
    out: &mut Vec<String>,
    seen: &mut Vec<String>,
) {
    match value {
        Value::String(id) if id.starts_with('#') => {
            if seen.iter().any(|item| item == id) {
                return;
            }
            seen.push(id.clone());
            let Ok(tag) = load_json(roots, "tags/timeline", id) else {
                return;
            };
            if let Some(values) = tag.get("values").and_then(Value::as_array) {
                for item in values {
                    collect_timelines(roots, item, out, seen);
                }
            }
        }
        Value::String(id) => out.push(id.clone()),
        Value::Array(items) => {
            for item in items {
                collect_timelines(roots, item, out, seen);
            }
        }
        Value::Object(object) => {
            if let Some(id) = object.get("id") {
                collect_timelines(roots, id, out, seen);
            }
        }
        _ => {}
    }
}

/// Кадр таймлайна. `period == 0` — без повтора. Сглаживание `linear`, `constant`
/// или `cubic_bezier` из четырёх чисел.
fn sample_track(track: &Value, ticks: f64, period: Option<&Value>) -> Option<f32> {
    let listed = track.get("keyframes")?.as_array()?;
    let frames: Vec<(f64, f64)> = listed
        .iter()
        .filter_map(|frame| {
            let tick = frame.get("ticks")?.as_f64()?;
            let value = frame.get("value")?.as_f64()?;
            Some((tick, value))
        })
        .collect();
    if frames.is_empty() || frames.len() != listed.len() {
        return None;
    }
    if frames.len() == 1 {
        return Some(frames[0].1 as f32);
    }
    let period = period.and_then(Value::as_f64).unwrap_or(0.0);
    let (from_tick, from, to_tick, to) = if period > 0.0 {
        track_segment(&frames, ticks.rem_euclid(period), period)
    } else {
        open_segment(&frames, ticks)
    };
    let span = to_tick - from_tick;
    if span <= 0.0 || ease_name(track.get("ease")) == "constant" {
        return Some(from as f32);
    }
    let local = if period > 0.0 {
        ticks.rem_euclid(period)
    } else {
        ticks
    };
    let x = ((local - from_tick) / span).clamp(0.0, 1.0);
    let eased = ease_progress(track.get("ease"), x);
    Some((from + (to - from) * eased) as f32)
}

/// Отрезок зацикленного трека: предыдущий кадр и следующий, через границу периода.
fn track_segment(frames: &[(f64, f64)], ticks: f64, period: f64) -> (f64, f64, f64, f64) {
    let mut prev = None;
    for (index, frame) in frames.iter().enumerate() {
        if frame.0 <= ticks {
            prev = Some(index);
        }
    }
    match prev {
        Some(index) => {
            let (from_tick, from) = frames[index];
            let (to_tick, to) = if index + 1 < frames.len() {
                frames[index + 1]
            } else {
                (frames[0].0 + period, frames[0].1)
            };
            (from_tick, from, to_tick, to)
        }
        None => {
            let (tick, value) = frames[frames.len() - 1];
            (tick - period, value, frames[0].0, frames[0].1)
        }
    }
}

/// Трек без периода: до первого кадра — он сам, после последнего — он сам.
fn open_segment(frames: &[(f64, f64)], ticks: f64) -> (f64, f64, f64, f64) {
    if ticks <= frames[0].0 {
        let (tick, value) = frames[0];
        return (tick, value, tick, value);
    }
    let last = frames.len() - 1;
    if ticks >= frames[last].0 {
        let (tick, value) = frames[last];
        return (tick, value, tick, value);
    }
    let mut index = 0;
    for (i, frame) in frames.iter().enumerate() {
        if frame.0 <= ticks {
            index = i;
        }
    }
    let (from_tick, from) = frames[index];
    let (to_tick, to) = frames[index + 1];
    (from_tick, from, to_tick, to)
}

fn ease_name(ease: Option<&Value>) -> &str {
    match ease {
        Some(Value::String(name)) => bare(name),
        _ => "linear",
    }
}

fn ease_progress(ease: Option<&Value>, x: f64) -> f64 {
    match ease {
        Some(Value::String(name)) if bare(name) == "constant" => 0.0,
        Some(Value::Object(object)) => object
            .get("cubic_bezier")
            .and_then(Value::as_array)
            .and_then(|points| cubic_bezier_y(points))
            .map(|points| bezier_y(points, x))
            .unwrap_or(x),
        _ => x,
    }
}

fn cubic_bezier_y(points: &[Value]) -> Option<[f64; 4]> {
    if points.len() != 4 {
        return None;
    }
    Some([
        points[0].as_f64()?,
        points[1].as_f64()?,
        points[2].as_f64()?,
        points[3].as_f64()?,
    ])
}

/// `cubic-bezier(x1, y1, x2, y2)`: доля времени `x` → доля значения.
fn bezier_y(points: [f64; 4], x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    let mut t = x;
    for _ in 0..8 {
        let slope = bezier_slope(t, points[0], points[2]);
        if slope.abs() < 1.0e-6 {
            break;
        }
        let error = bezier_component(t, points[0], points[2]) - x;
        t = (t - error / slope).clamp(0.0, 1.0);
    }
    bezier_component(t, points[1], points[3])
}

fn bezier_component(t: f64, p1: f64, p2: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

fn bezier_slope(t: f64, p1: f64, p2: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * p1 + 6.0 * u * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

/// `LevelBasedValue`: число, `linear`, `levels_squared`, `fraction`, `clamped`, `lookup`.
fn level_amount(value: &Value, level: i32) -> Result<f32, String> {
    if let Some(number) = value.as_f64() {
        return Ok(number as f32);
    }
    let object = value
        .as_object()
        .ok_or_else(|| "invalid level based value".to_owned())?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .map(bare)
        .ok_or_else(|| "invalid level based value".to_owned())?;
    let field = |name: &str| object.get(name).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    match kind {
        "linear" => Ok(field("base") + field("per_level_above_first") * (level - 1) as f32),
        "levels_squared" => Ok((level * level) as f32 + field("added")),
        "fraction" => {
            let numerator =
                level_amount(object.get("numerator").ok_or("missing numerator")?, level)?;
            let denominator = level_amount(
                object.get("denominator").ok_or("missing denominator")?,
                level,
            )?;
            if denominator == 0.0 {
                Ok(0.0)
            } else {
                Ok(numerator / denominator)
            }
        }
        "clamped" => {
            let inner = level_amount(object.get("value").ok_or("missing value")?, level)?;
            Ok(inner.clamp(field("min"), field("max")))
        }
        "lookup" => {
            let values = object
                .get("values")
                .and_then(Value::as_array)
                .ok_or("missing values")?;
            let index = level - 1;
            if (0..values.len() as i32).contains(&index) {
                level_amount(&values[index as usize], level)
            } else if let Some(fallback) = object.get("fallback") {
                level_amount(fallback, level)
            } else {
                Ok(0.0)
            }
        }
        _ => Err("invalid level based value".into()),
    }
}

fn reduce(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
    kind: &str,
) -> Result<Num, String> {
    let inputs = inputs(eval, object, float_mode, depth)?;
    if inputs.is_empty() {
        return Err("requires at least one value".into());
    }
    if float_mode {
        let mut values = Vec::with_capacity(inputs.len());
        for input in &inputs {
            values.push(eval_float(eval, input, depth)?);
        }
        let result = match kind {
            "add" => values
                .iter()
                .try_fold(0.0f32, |acc, value| finite_op(acc + value)),
            "mul" => values
                .iter()
                .try_fold(1.0f32, |acc, value| finite_op(acc * value)),
            "min" => Ok(values.into_iter().reduce(f32::min).unwrap_or(0.0)),
            "max" => Ok(values.into_iter().reduce(f32::max).unwrap_or(0.0)),
            "avg" => finite_op(values.iter().sum::<f32>() / values.len() as f32),
            _ => Err("unknown provider type".into()),
        }?;
        finite(result)
    } else {
        let mut values = Vec::with_capacity(inputs.len());
        for input in &inputs {
            values.push(eval_int(eval, input, depth)?);
        }
        let result = match kind {
            "add" => values.iter().try_fold(0i32, |acc, value| {
                acc.checked_add(*value)
                    .ok_or_else(|| "integer overflow".to_owned())
            }),
            "mul" => values.iter().try_fold(1i32, |acc, value| {
                acc.checked_mul(*value)
                    .ok_or_else(|| "integer overflow".to_owned())
            }),
            "min" => Ok(values.into_iter().min().unwrap_or(0)),
            "max" => Ok(values.into_iter().max().unwrap_or(0)),
            "avg" => {
                let sum = values.iter().try_fold(0i32, |acc, value| {
                    acc.checked_add(*value)
                        .ok_or_else(|| "integer overflow".to_owned())
                })?;
                Ok(sum / values.len() as i32)
            }
            _ => Err("unknown provider type".to_owned()),
        }?;
        Ok(Num::Int(result))
    }
}

fn binary(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
    kind: &str,
) -> Result<Num, String> {
    if float_mode && matches!(kind, "floor_div" | "floor_mod") {
        return Err(format!("unknown provider type '{kind}'"));
    }
    let left = object.get("left").ok_or("missing left")?;
    let right = object.get("right").ok_or("missing right")?;
    if float_mode {
        let left = eval_float(eval, left, depth)?;
        let right = eval_float(eval, right, depth)?;
        let result = match kind {
            "sub" => left - right,
            "div" | "mod" if right == 0.0 => return Err("/ by zero".into()),
            "div" => left / right,
            "mod" => left % right,
            _ => return Err(format!("unknown provider type '{kind}'")),
        };
        finite(result)
    } else {
        let left = eval_int(eval, left, depth)?;
        let right = eval_int(eval, right, depth)?;
        let result = match kind {
            "sub" => left.checked_sub(right).ok_or("integer overflow")?,
            "div" => trunc_div(left, right)?,
            "mod" => trunc_mod(left, right)?,
            "floor_div" => floor_div(left, right)?,
            "floor_mod" => floor_mod(left, right)?,
            _ => return Err(format!("unknown provider type '{kind}'")),
        };
        Ok(Num::Int(result))
    }
}

fn unary(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
    kind: &str,
) -> Result<Num, String> {
    let float_only = matches!(
        kind,
        "floor" | "ceil" | "round" | "truncate" | "sqrt" | "sin" | "cos"
    );
    if float_only && !float_mode {
        return Err(format!("unknown provider type '{kind}'"));
    }
    let input = object.get("input").ok_or("missing input")?;
    if float_mode {
        let value = eval_float(eval, input, depth)?;
        let result = match kind {
            "abs" => value.abs(),
            "negate" => -value,
            "floor" => value.floor(),
            "ceil" => value.ceil(),
            "round" => round_half_up(value),
            "truncate" => value.trunc(),
            "sqrt" => value.sqrt(),
            "sin" => value.sin(),
            "cos" => value.cos(),
            _ => return Err(format!("unknown provider type '{kind}'")),
        };
        finite(result)
    } else {
        let value = eval_int(eval, input, depth)?;
        let result = match kind {
            "abs" => value.checked_abs().ok_or("integer overflow")?,
            "negate" => value.checked_neg().ok_or("integer overflow")?,
            _ => return Err(format!("unknown provider type '{kind}'")),
        };
        Ok(Num::Int(result))
    }
}

fn power(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let base = object.get("base").ok_or("missing base")?;
    let exponent = object.get("exponent").ok_or("missing exponent")?;
    if float_mode {
        let base = eval_float(eval, base, depth)?;
        let exponent = eval_float(eval, exponent, depth)?;
        if base == 0.0 && exponent == 0.0 {
            return Err("zero to the power of zero".into());
        }
        finite(base.powf(exponent))
    } else {
        let base = eval_int(eval, base, depth)?;
        let exponent = eval_int(eval, exponent, depth)?;
        Ok(Num::Int(ipow(base, exponent)?))
    }
}

fn length(eval: &Eval<'_>, object: &Map<String, Value>, depth: u32) -> Result<Num, String> {
    let inputs = inputs(eval, object, true, depth)?;
    if inputs.is_empty() {
        return Err("requires at least one value".into());
    }
    let mut sum = 0.0f32;
    for input in &inputs {
        let axis = eval_float(eval, input, depth)?;
        sum = finite_op(sum + axis * axis)?;
    }
    finite(sum.sqrt())
}

fn from_float(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    if float_mode {
        return Err("unknown provider type 'from_float'".into());
    }
    let input = object.get("input").ok_or("missing input")?;
    let value = eval_float(eval, input, depth)?;
    if !value.is_finite() {
        return Err(float_token(value));
    }
    if value < i32::MIN as f32 || value >= 2147483648.0 {
        return Err("integer overflow".into());
    }
    Ok(Num::Int(value as i32))
}

fn from_int(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    if !float_mode {
        return Err("unknown provider type 'from_int'".into());
    }
    let input = object.get("input").ok_or("missing input")?;
    finite(eval_int(eval, input, depth)? as f32)
}

fn conditional(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let condition = object
        .get("condition")
        .or_else(|| object.get("conditions"))
        .ok_or("missing condition")?;
    let branch = if predicate(eval, condition, depth)? {
        "on_true"
    } else {
        "on_false"
    };
    match object.get(branch) {
        Some(value) => eval_num(eval, value, float_mode, depth),
        None => zero(float_mode),
    }
}

fn dispatcher(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let cases = object
        .get("cases")
        .and_then(Value::as_array)
        .ok_or("missing cases")?;
    for case in cases {
        let case = case.as_object().ok_or("invalid case")?;
        let condition = case.get("condition").ok_or("missing condition")?;
        if predicate(eval, condition, depth)? {
            let value = case.get("value").ok_or("missing value")?;
            return eval_num(eval, value, float_mode, depth);
        }
    }
    match object.get("default") {
        Some(value) => eval_num(eval, value, float_mode, depth),
        None => zero(float_mode),
    }
}

fn weighted(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let distribution = object
        .get("distribution")
        .and_then(Value::as_array)
        .ok_or("missing distribution")?;
    let mut weights = Vec::with_capacity(distribution.len());
    let mut total = 0u64;
    for entry in distribution {
        let entry = entry.as_object().ok_or("invalid distribution")?;
        let weight = entry
            .get("weight")
            .and_then(Value::as_u64)
            .filter(|weight| *weight > 0 && *weight <= i32::MAX as u64)
            .ok_or("invalid weight")?;
        total = total.saturating_add(weight);
        weights.push(weight);
    }
    if total == 0 {
        return Err("empty distribution".into());
    }
    let mut roll = if total == 1 {
        0
    } else {
        rand::random::<u64>() % total
    };
    for (index, weight) in weights.iter().copied().enumerate() {
        if roll < weight {
            let data = distribution[index].get("data").ok_or("missing data")?;
            return eval_num(eval, data, float_mode, depth);
        }
        roll -= weight;
    }
    Err("empty distribution".into())
}

fn uniform(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let min = object.get("min").ok_or("missing min")?;
    let max = object.get("max").ok_or("missing max")?;
    if float_mode {
        let min = eval_float(eval, min, depth)?;
        let max = eval_float(eval, max, depth)?;
        if max <= min {
            return finite(min);
        }
        finite(min + rand::random::<f32>() * (max - min))
    } else {
        let min = eval_int(eval, min, depth)?;
        let max = eval_int(eval, max, depth)?;
        if max < min {
            return Ok(Num::Int(min));
        }
        let span = (max as i64 - min as i64) as u64 + 1;
        let pick = if span == 1 {
            0
        } else {
            rand::random::<u64>() % span
        };
        Ok(Num::Int((min as i64 + pick as i64) as i32))
    }
}

fn binomial(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    if float_mode {
        return Err("unknown provider type 'binomial'".into());
    }
    let trials = eval_int(eval, object.get("n").ok_or("missing n")?, depth)?;
    let chance = eval_float(eval, object.get("p").ok_or("missing p")?, depth)?;
    if trials < 0 {
        return Err("negative trials".into());
    }
    if !(0.0..=1.0).contains(&chance) {
        return Err("invalid probability".into());
    }
    if trials > 100_000 {
        return Err("too many trials".into());
    }
    let mut count = 0i32;
    for _ in 0..trials {
        if rand::random::<f32>() < chance {
            count += 1;
        }
    }
    Ok(Num::Int(count))
}

fn score(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    if float_mode {
        return Err("unknown provider type 'score'".into());
    }
    let objective = object
        .get("score")
        .and_then(Value::as_str)
        .ok_or("missing score")?;
    let holder = score_holder(eval, object.get("target").ok_or("missing target")?)?;
    if let Some(holder) = holder
        && let Some(value) = eval.plan.score(&holder, objective)
    {
        return Ok(Num::Int(value));
    }
    fallback(eval, object, false, depth)
}

fn storage(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    let id = object
        .get("storage")
        .and_then(Value::as_str)
        .ok_or("missing storage")?;
    let Some(id) = crate::play::command_storage::storage_id(id) else {
        return fallback(eval, object, float_mode, depth);
    };
    let path = object
        .get("path")
        .and_then(Value::as_str)
        .ok_or("missing path")?;
    let path = NbtPath::parse(path).map_err(|_| "invalid nbt path")?;
    let root = Tag::Compound(crate::play::command_storage::command_storage_get(
        eval.plan, &id,
    ));
    let found = path.first(&root);
    let number = match found {
        Some(tag)
            if !matches!(
                tag,
                Tag::List(_) | Tag::ByteArray(_) | Tag::IntArray(_) | Tag::LongArray(_)
            ) =>
        {
            snbt::number(&tag).filter(|number| number.is_finite())
        }
        _ => None,
    };
    if let Some(number) = number {
        if float_mode {
            let value = number as f32;
            if value.is_finite() {
                return Ok(Num::Float(value));
            }
        } else if let Some(value) = whole_i32(number) {
            return Ok(Num::Int(value));
        }
    }
    fallback(eval, object, float_mode, depth)
}

fn fallback(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Num, String> {
    match object.get("fallback") {
        Some(value) => eval_num(eval, value, float_mode, depth),
        None => zero(float_mode),
    }
}

fn score_holder(eval: &Eval<'_>, target: &Value) -> Result<Option<String>, String> {
    match target {
        Value::String(name) => Ok(context_holder(eval, name)),
        Value::Object(object) => {
            let kind = object
                .get("type")
                .and_then(Value::as_str)
                .map(bare)
                .ok_or("invalid score target")?;
            match kind {
                "fixed" => object
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|name| Some(name.to_owned()))
                    .ok_or_else(|| "missing score name".to_owned()),
                "context" => {
                    let which = object
                        .get("target")
                        .or_else(|| object.get("name"))
                        .and_then(Value::as_str)
                        .ok_or("missing score target")?;
                    Ok(context_holder(eval, which))
                }
                _ => Err("invalid score target".into()),
            }
        }
        _ => Err("invalid score target".into()),
    }
}

fn context_holder(eval: &Eval<'_>, which: &str) -> Option<String> {
    match bare(which) {
        "this" => eval.this_name.clone(),
        "target_entity" => eval.target_name.clone(),
        _ => None,
    }
}

fn inputs(
    eval: &Eval<'_>,
    object: &Map<String, Value>,
    float_mode: bool,
    depth: u32,
) -> Result<Vec<Value>, String> {
    let value = object.get("inputs").ok_or("missing inputs")?;
    flatten(eval, value, provider_folder(float_mode), depth)
}

fn flatten(eval: &Eval<'_>, value: &Value, folder: &str, depth: u32) -> Result<Vec<Value>, String> {
    if depth > MAX_DEPTH {
        return Err("provider recursion".into());
    }
    match value {
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                out.extend(flatten(eval, item, folder, depth + 1)?);
            }
            Ok(out)
        }
        Value::String(id) if id.starts_with('#') => {
            let loaded = load_json(&eval.roots, &format!("tags/{folder}"), id).map_err(
                |error| match error {
                    LoadError::Missing(id) => format!("unknown tag '{id}'"),
                    LoadError::Bad(text) => text,
                },
            )?;
            let values = loaded
                .get("values")
                .and_then(Value::as_array)
                .ok_or("invalid tag")?;
            let mut out = Vec::new();
            for entry in values {
                let id = entry.get("id").unwrap_or(entry);
                out.extend(flatten(eval, id, folder, depth + 1)?);
            }
            Ok(out)
        }
        other => Ok(vec![other.clone()]),
    }
}

fn predicate(eval: &Eval<'_>, value: &Value, depth: u32) -> Result<bool, String> {
    if depth > MAX_DEPTH {
        return Err("provider recursion".into());
    }
    match value {
        Value::String(id) => {
            let loaded = load_json(&eval.roots, "predicate", id).map_err(|error| match error {
                LoadError::Missing(id) => format!("unknown predicate '{id}'"),
                LoadError::Bad(text) => text,
            })?;
            predicate(eval, &loaded, depth + 1)
        }
        Value::Object(object) => {
            let kind = object
                .get("type")
                .and_then(Value::as_str)
                .map(bare)
                .ok_or("missing predicate type")?;
            match kind {
                "match_block" => match_block(eval, object),
                "all_of" => {
                    let terms = object
                        .get("terms")
                        .and_then(Value::as_array)
                        .ok_or("missing terms")?;
                    for term in terms {
                        if !predicate(eval, term, depth + 1)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                "any_of" => {
                    let terms = object
                        .get("terms")
                        .and_then(Value::as_array)
                        .ok_or("missing terms")?;
                    for term in terms {
                        if predicate(eval, term, depth + 1)? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                "inverted" => {
                    let term = object.get("term").ok_or("missing term")?;
                    Ok(!predicate(eval, term, depth + 1)?)
                }
                other => Err(format!("unsupported predicate '{other}'")),
            }
        }
        _ => Err("invalid predicate".into()),
    }
}

fn match_block(eval: &Eval<'_>, object: &Map<String, Value>) -> Result<bool, String> {
    let Some((name, state)) = eval.block.as_ref() else {
        return Ok(false);
    };
    let blocks = object.get("blocks").ok_or("missing blocks")?;
    if !block_listed(eval, blocks, name)? {
        return Ok(false);
    }
    let Some(wanted) = object.get("state") else {
        return Ok(true);
    };
    let wanted = wanted.as_object().ok_or("invalid block state")?;
    for (key, value) in wanted {
        let want = prop_text(value).ok_or_else(|| format!("invalid state {key}"))?;
        if eval.plan.survival.placement.prop(*state, key) != Some(want.as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn block_listed(eval: &Eval<'_>, value: &Value, name: &str) -> Result<bool, String> {
    match value {
        Value::String(token) if token.starts_with('#') => {
            let tag = args::resource_name(token.trim_start_matches('#'));
            Ok(eval
                .plan
                .survival
                .block_tags
                .get(&tag)
                .is_some_and(|set| set.contains(name)))
        }
        Value::String(token) => Ok(args::resource_name(token) == name),
        Value::Array(items) => {
            for item in items {
                if block_listed(eval, item, name)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err("invalid block list".into()),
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

fn zero(float_mode: bool) -> Result<Num, String> {
    if float_mode {
        Ok(Num::Float(0.0))
    } else {
        Ok(Num::Int(0))
    }
}

fn finite(value: f32) -> Result<Num, String> {
    if value.is_finite() {
        Ok(Num::Float(value))
    } else {
        Err(float_token(value))
    }
}

fn finite_op(value: f32) -> Result<f32, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err("non-finite result".into())
    }
}

fn json_i32(number: &serde_json::Number) -> Result<i32, String> {
    if let Some(value) = number.as_i64() {
        return i32::try_from(value).map_err(|_| "integer overflow".to_owned());
    }
    if let Some(value) = number.as_u64() {
        return i32::try_from(value).map_err(|_| "integer overflow".to_owned());
    }
    if let Some(value) = number.as_f64()
        && value.fract() == 0.0
        && (i32::MIN as f64..=i32::MAX as f64).contains(&value)
    {
        return Ok(value as i32);
    }
    Err("not an integer".into())
}

fn whole_i32(number: f64) -> Option<i32> {
    if number.fract() == 0.0 && (i32::MIN as f64..=i32::MAX as f64).contains(&number) {
        Some(number as i32)
    } else {
        None
    }
}

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn trunc_div(left: i32, right: i32) -> Result<i32, String> {
    if right == 0 {
        return Err("/ by zero".into());
    }
    let (value, overflow) = left.overflowing_div(right);
    if overflow {
        Err("integer overflow".into())
    } else {
        Ok(value)
    }
}

fn trunc_mod(left: i32, right: i32) -> Result<i32, String> {
    if right == 0 {
        return Err("/ by zero".into());
    }
    let (value, overflow) = left.overflowing_rem(right);
    if overflow {
        Err("integer overflow".into())
    } else {
        Ok(value)
    }
}

fn floor_div(left: i32, right: i32) -> Result<i32, String> {
    let quotient = trunc_div(left, right)?;
    let remainder = trunc_mod(left, right)?;
    if remainder != 0 && (left < 0) != (right < 0) {
        quotient
            .checked_sub(1)
            .ok_or_else(|| "integer overflow".to_owned())
    } else {
        Ok(quotient)
    }
}

fn floor_mod(left: i32, right: i32) -> Result<i32, String> {
    let remainder = trunc_mod(left, right)?;
    if remainder != 0 && (left < 0) != (right < 0) {
        remainder
            .checked_add(right)
            .ok_or_else(|| "integer overflow".to_owned())
    } else {
        Ok(remainder)
    }
}

fn ipow(mut base: i32, mut exponent: i32) -> Result<i32, String> {
    if exponent < 0 {
        return Err("negative exponent".into());
    }
    if base == 0 && exponent == 0 {
        return Err("zero to the power of zero".into());
    }
    let mut acc = 1i32;
    while exponent > 0 {
        if exponent & 1 == 1 {
            acc = acc
                .checked_mul(base)
                .ok_or_else(|| "integer overflow".to_owned())?;
        }
        exponent /= 2;
        if exponent > 0 {
            base = base
                .checked_mul(base)
                .ok_or_else(|| "integer overflow".to_owned())?;
        }
    }
    Ok(acc)
}

/// `Mth.floor`: усечение к нулю, затем шаг вниз, если число было меньше.
fn mth_floor(value: f32) -> i32 {
    let truncated = java_f32_to_i32(value);
    if value < truncated as f32 {
        truncated.wrapping_sub(1)
    } else {
        truncated
    }
}

fn java_f32_to_i32(value: f32) -> i32 {
    if value.is_nan() {
        0
    } else if value >= 2147483648.0 {
        i32::MAX
    } else if value < i32::MIN as f32 {
        i32::MIN
    } else {
        value as i32
    }
}

/// Связи к +∞: `-1.5` становится `-1`.
fn round_half_up(value: f32) -> f32 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

fn float_token(value: f32) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() && value.is_sign_negative() {
        "-Infinity".into()
    } else if value.is_infinite() {
        "Infinity".into()
    } else {
        value.to_string()
    }
}

/// `result == original` в Java поднимает целое до float и не смотрит на масштаб.
fn float_is_exact(result: i32, original: f32) -> bool {
    result as f32 == original
}

fn exact_success(name: Option<&str>, result: i32) -> Outcome {
    let (key, with) = match name {
        Some(name) => (
            "command.compute.result.named.exact",
            vec![json!(name), json!(result)],
        ),
        None => ("command.compute.result.unnamed.exact", vec![json!(result)]),
    };
    Outcome::Feedback(translate(key, with))
}

fn float_success(name: Option<&str>, original: f32, result: i32) -> Outcome {
    if float_is_exact(result, original) {
        return exact_success(name, result);
    }
    let shown = serde_json::Number::from_f64(original as f64)
        .map(Value::Number)
        .unwrap_or_else(|| json!(0));
    let (key, with) = match name {
        Some(name) => (
            "command.compute.result.named.rounded",
            vec![json!(name), shown, json!(result)],
        ),
        None => (
            "command.compute.result.unnamed.rounded",
            vec![shown, json!(result)],
        ),
    };
    Outcome::Feedback(translate(key, with))
}

fn invalid(name: Option<&str>, message: &str) -> Outcome {
    match name {
        Some(name) => failed(
            "command.compute.result.named.invalid",
            vec![json!(name), json!(message)],
        ),
        None => failed(
            "command.compute.result.unnamed.invalid",
            vec![json!(message)],
        ),
    }
}

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), json!("red"));
    }
    Outcome::Feedback(value)
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    vec![Spec::group("compute", GAMEMASTERS, contexts(true, compute)).with_handler(compute)]
}

/// Те же узлы внутри `/data modify … compute`: без множителя.
pub(super) fn source_specs(handler: super::dispatch::Handler) -> Vec<super::dispatch::Spec> {
    contexts(false, handler)
}

/// `LootContextSources.addContextSources`.
fn contexts(scaled: bool, handler: super::dispatch::Handler) -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    let values = |context| value_nodes(context, scaled, handler);
    let position = values("minecraft:command_compute_position");
    let position = Spec::arg("computePos", GAMEMASTERS, block_pos(), position);
    let target = values("minecraft:command_compute_entity");
    let target = Spec::arg("computeTarget", GAMEMASTERS, ent(false, true), target);
    vec![
        Spec::group("block", GAMEMASTERS, vec![position]),
        Spec::group(
            "default",
            GAMEMASTERS,
            values("minecraft:command_compute_default"),
        ),
        Spec::group("entity", GAMEMASTERS, vec![target]),
    ]
}

fn value_nodes(
    context: &'static str,
    scaled: bool,
    handler: super::dispatch::Handler,
) -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    let provider = |parser| Spec::arg_leaf("provider", GAMEMASTERS, parser, handler);
    let mut float_provider = provider(Parser::Loot("minecraft:context_float_provider", context));
    if scaled {
        let scale = Parser::Float(f32::MIN, f32::MAX);
        float_provider = float_provider.with_children(vec![Spec::arg_leaf(
            "scale",
            GAMEMASTERS,
            scale,
            handler,
        )]);
    }
    let int_provider = provider(Parser::Loot("minecraft:context_int_provider", context));
    vec![
        Spec::group("float", GAMEMASTERS, vec![float_provider]),
        Spec::group("integer", GAMEMASTERS, vec![int_provider]),
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        float_is_exact, floor_div, floor_mod, ipow, level_amount, mth_floor, sample_track,
        trunc_div, weather_sky_light,
    };
    use serde_json::json;

    #[test]
    fn floor_matches_java() {
        assert_eq!(mth_floor(2.0), 2);
        assert_eq!(mth_floor(2.5), 2);
        assert_eq!(mth_floor(-1.5), -2);
        assert_eq!(mth_floor(-2.0), -2);
    }

    #[test]
    fn float_message_compares_the_unscaled_value() {
        assert!(float_is_exact(2, 2.0));
        assert!(!float_is_exact(1, 2.0));
        assert!(!float_is_exact(5, 2.5));
    }

    #[test]
    fn environment_track_samples_the_day() {
        let sky = json!({
            "keyframes": [
                {"ticks": 133, "value": 1.0},
                {"ticks": 11867, "value": 1.0},
                {"ticks": 13670, "value": 0.26666668},
                {"ticks": 22330, "value": 0.26666668}
            ]
        });
        let period = json!(24000);
        let noon = sample_track(&sky, 6000.0, Some(&period)).unwrap();
        assert!((noon - 1.0).abs() < 1.0e-5, "{noon}");
        let night = sample_track(&sky, 18000.0, Some(&period)).unwrap();
        assert!((night - 0.26666668).abs() < 1.0e-5, "{night}");
        let darkened = weather_sky_light(15.0, 1.0, 0.0);
        assert!((darkened - 11.5625).abs() < 1.0e-4, "{darkened}");
    }

    #[test]
    fn level_amount_scales_with_the_enchantment() {
        let linear = json!({"type": "linear", "base": 1.0, "per_level_above_first": 0.5});
        assert_eq!(level_amount(&linear, 1).unwrap(), 1.0);
        assert_eq!(level_amount(&linear, 3).unwrap(), 2.0);
        let lookup = json!({"type": "lookup", "values": [1.0, 4.0], "fallback": 9.0});
        assert_eq!(level_amount(&lookup, 2).unwrap(), 4.0);
        assert_eq!(level_amount(&lookup, 0).unwrap(), 9.0);
    }

    #[test]
    fn integer_division_follows_vanilla() {
        assert_eq!(trunc_div(-5, 2).unwrap(), -2);
        assert_eq!(floor_div(-5, 2).unwrap(), -3);
        assert_eq!(floor_mod(-5, 2).unwrap(), 1);
        assert!(trunc_div(1, 0).is_err());
        assert_eq!(ipow(2, 10).unwrap(), 1024);
        assert!(ipow(0, 0).is_err());
    }
}
