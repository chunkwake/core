//! `/function <name>`: выполнение `.mcfunction` из датапаков.
//!
//! `/return` останавливает только текущий кадр. Число для `execute store`
//! лежит отдельно от текста `commands.function.success`: в сообщении по-прежнему
//! число выполненных строк.
//!
//! Строка с `$` — макрос. Без аргументов она пропускается. Аргументы — составной
//! тег сразу после имени или `with block|entity|storage`. `$(ключ)` подставляет
//! значение, `$$` — один `$`.

use std::cell::{Cell, RefCell};

use super::data::{self, Place};
use super::dispatch::{Call, Outcome, Source, Spec, failed, success, syntax_error, unsuccessful};
use super::registry::GAMEMASTERS;
use crate::play::PlayPlan;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// Кадры от внешней функции к внутренней. `Some` — `/return` уже остановил кадр.
    static FRAMES: RefCell<Vec<Option<Stop>>> = const { RefCell::new(Vec::new()) };
}

/// Остановка кадра: число и провал раздельно, чтобы `/return 0` оставался успехом.
#[derive(Clone, Copy)]
struct Stop {
    value: i32,
    failed: bool,
}

/// Чем закончился запуск функции.
struct Ran {
    value: i32,
    failed: bool,
    /// Кадр остановил `/return`: только тогда у функции есть результат.
    returned: bool,
}

/// Записать остановку текущего кадра. Повтор не затирает уже запрошенный выход.
pub(super) fn request_return(value: i32, failed: bool) {
    FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        let Some(slot) = frames.last_mut() else {
            return;
        };
        if slot.is_none() {
            *slot = Some(Stop { value, failed });
        }
    });
}

fn pending_return() -> Option<Stop> {
    FRAMES.with(|frames| frames.borrow().last().copied().flatten())
}

/// Вход в кадр. Снимается при выходе из [`run`], в том числе по ошибке.
struct DepthGuard;

#[chunkwake_units::own_unit]
impl DepthGuard {
    fn enter() -> Result<Self, String> {
        let stack = DEPTH.with(Cell::get);
        if stack >= MAX_DEPTH {
            return Err(format!("function recursion limit ({MAX_DEPTH}) reached"));
        }
        DEPTH.with(|depth| depth.set(stack + 1));
        FRAMES.with(|frames| frames.borrow_mut().push(None));
        Ok(Self)
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        FRAMES.with(|frames| {
            frames.borrow_mut().pop();
        });
        DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

const MAX_DEPTH: u32 = 64;

/// Имя ресурса `namespace:path` (без ведущего `#`).
fn resource(name: &str) -> Option<String> {
    super::args::safe_resource(name.trim())
}

fn usage(call: &Call<'_>) -> Outcome {
    let line = format!("function {}", call.rest);
    syntax_error(
        line.trim(),
        line.trim().len(),
        "command.unknown.command",
        Vec::new(),
    )
}

fn function(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage(call);
    };
    let args = match macro_args(ctx, call, &mut input) {
        Ok(args) => args,
        Err(outcome) => return outcome,
    };
    if let Some(missing) = unknown_function(ctx.plan, name) {
        return failed(missing.0, vec![json!(missing.1)]);
    }
    let error = |error: String| Outcome::Feedback(json!({"text": error, "color": "red"}));
    let ids = match members(ctx.plan, name) {
        Ok(ids) => ids,
        Err(text) => return error(text),
    };
    let shown = |id: &String| json!({"text": id});
    let started = match ids.as_slice() {
        [] => {
            let id = super::args::resource_name(name.trim_start_matches('#'));
            let key = "commands.function.scheduled.no_functions";
            return failed(key, vec![json!({"text": id})]);
        }
        [one] => success("commands.function.scheduled.single", vec![shown(one)], 0),
        many => {
            let names = super::text::list(many.iter().map(shown).collect());
            success("commands.function.scheduled.multiple", vec![names], 0)
        }
    };
    let mut replies = vec![started];
    let mut total = 0_i32;
    for id in &ids {
        match run_file(ctx, call.source, id, args.as_ref()) {
            Ok(_) if super::execute::take_refused() => break,
            Ok(ran) if ran.returned => {
                total = total.wrapping_add(ran.value);
                let with = vec![shown(id), json!(ran.value)];
                let key = "commands.function.result";
                // Число команды с несколькими функциями — сумма их `/return`.
                replies.push(if ran.failed && ids.len() == 1 {
                    unsuccessful(key, with)
                } else {
                    success(key, with, total)
                });
                // `/return run function #тег`: первая вернувшая и есть ответ.
                if ctx.returning {
                    break;
                }
            }
            Ok(_) => {}
            Err(text) => return error(text),
        }
    }
    super::replies::keep_last(replies)
}

/// Функции за именем: сама функция или всё, что собрал тег.
fn members(plan: &PlayPlan, name: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    collect(plan, name, 0, &mut out)?;
    Ok(out)
}

fn collect(plan: &PlayPlan, name: &str, depth: u32, out: &mut Vec<String>) -> Result<(), String> {
    let Some(tag) = name.strip_prefix('#') else {
        let id = resource(name).ok_or_else(|| format!("invalid function name: {name}"))?;
        if !out.contains(&id) {
            out.push(id);
        }
        return Ok(());
    };
    if depth > MAX_DEPTH {
        return Err(format!("function tag #{tag} is nested too deeply"));
    }
    let canonical = resource(tag).ok_or_else(|| format!("invalid function tag: #{tag}"))?;
    let (namespace, path) = canonical
        .split_once(':')
        .ok_or_else(|| format!("invalid function tag: #{tag}"))?;
    let file = data_root(plan)?
        .join("data")
        .join(namespace)
        .join("tags")
        .join("function")
        .join(format!("{path}.json"));
    let text =
        std::fs::read_to_string(&file).map_err(|error| format!("function tag #{tag}: {error}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("function tag #{tag}: {error}"))?;
    for entry in value
        .get("values")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (id, required) = match entry {
            Value::String(id) => (id.as_str(), true),
            Value::Object(object) => (
                object.get("id").and_then(Value::as_str).unwrap_or(""),
                object
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            ),
            _ => continue,
        };
        if id.is_empty() {
            continue;
        }
        if unknown_function(plan, id).is_some() {
            if required {
                return Err(format!("function tag #{tag}: missing {id}"));
            }
            continue;
        }
        collect(plan, id, depth + 1, out)?;
    }
    Ok(())
}

/// Ключ и имя, если функции или тега нет в датапаках.
pub(super) fn unknown_function(plan: &PlayPlan, name: &str) -> Option<(&'static str, String)> {
    let (tag, id) = match name.strip_prefix('#') {
        Some(id) => (true, id),
        None => (false, name),
    };
    let key = if tag {
        "arguments.function.tag.unknown"
    } else {
        "arguments.function.unknown"
    };
    let Some(canonical) = resource(id) else {
        return Some((key, id.to_owned()));
    };
    let root = data_root(plan).ok()?;
    let (namespace, path) = canonical.split_once(':')?;
    let base = root.join("data").join(namespace);
    let file = if tag {
        base.join("tags")
            .join("function")
            .join(format!("{path}.json"))
    } else {
        base.join("function").join(format!("{path}.mcfunction"))
    };
    (!file.is_file()).then_some((key, canonical))
}

/// Выполнить функцию или тег без аргументов макроса; ответа нет.
pub(in crate::play) fn run(
    ctx: &super::Context<'_>,
    source: &Source,
    name: &str,
) -> Result<(), String> {
    for id in members(ctx.plan, name)? {
        run_file(ctx, source, &id, None)?;
    }
    Ok(())
}

/// `execute if function`: число первого `/return` среди функций имени. Ни
/// одна не вернула — провал, то есть ноль.
pub(super) fn first_return(
    ctx: &super::Context<'_>,
    source: &Source,
    name: &str,
) -> Result<i32, String> {
    for id in members(ctx.plan, name)? {
        let ran = run_file(ctx, source, &id, None)?;
        if ran.returned {
            return Ok(ran.value);
        }
    }
    Ok(0)
}

/// `CallFunction`: строки функции от имени `source` из точки `ctx`.
fn run_file(
    ctx: &super::Context<'_>,
    source: &Source,
    name: &str,
    args: Option<&Compound>,
) -> Result<Ran, String> {
    let plan = ctx.plan;
    // Планировщик зовёт функцию мимо диспетчера: у неё свой бюджет. Из
    // `/function` бюджет уже открыт, и эта плата — `CallFunction`.
    let _limits = super::execute::LimitsGuard::open(plan);
    if !super::execute::spend_sequence() {
        return Ok(Ran {
            value: 0,
            failed: false,
            returned: false,
        });
    }
    let _guard = DepthGuard::enter()?;
    // Источник функции один на все строки: она не едет за сущностью.
    let (pos, yaw, pitch) = ctx.look(source);
    let ctx = super::Context::at(plan, pos, yaw, pitch).anchored(ctx.anchor);
    // `withSuppressedOutput`: строки функции не отвечают и админам.
    let source = &Source {
        inform_admins: false,
        ..source.clone()
    };
    let canonical = resource(name).ok_or_else(|| format!("invalid function name: {name}"))?;
    let (namespace, path) = canonical
        .split_once(':')
        .ok_or_else(|| format!("invalid function name: {name}"))?;
    let root = data_root(plan)?;
    let file = root
        .join("data")
        .join(namespace)
        .join("function")
        .join(format!("{path}.mcfunction"));
    let text =
        std::fs::read_to_string(&file).map_err(|error| format!("function {name}: {error}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix('/').unwrap_or(line);
        // Без аргументов макрос не выполняется. С аргументами `$(ключ)` подставляется.
        let expanded;
        let line = if let Some(body) = line.strip_prefix('$') {
            let Some(args) = args else {
                continue;
            };
            expanded = expand_macro(body, args)?;
            expanded.as_str()
        } else {
            line
        };
        let queued = super::replies::mark();
        let _ = ctx.run(source, line);
        super::replies::forget_after(queued);
        if super::execute::take_refused() || super::execute::sequence_exhausted() {
            break;
        }
        // `/return` ставит флаг текущего кадра.
        if let Some(stop) = pending_return() {
            return Ok(Ran {
                value: stop.value,
                failed: stop.failed,
                returned: true,
            });
        }
    }
    Ok(Ran {
        value: 0,
        failed: false,
        returned: false,
    })
}

/// `$(ключ)` из составного тега. Строка вставляется без кавычек, остальное — SNBT.
/// `$$` становится одним `$`.
fn expand_macro(body: &str, args: &Compound) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = body;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(tail) = rest.strip_prefix('$') {
            out.push('$');
            rest = tail;
            continue;
        }
        let Some(tail) = rest.strip_prefix('(') else {
            out.push('$');
            continue;
        };
        let Some(end) = tail.find(')') else {
            return Err("unclosed macro".into());
        };
        let key = &tail[..end];
        let Some(tag) = args.get(key) else {
            return Err(format!("unknown macro variable '{key}'"));
        };
        out.push_str(&macro_value(tag));
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn macro_value(tag: &Tag) -> String {
    match tag {
        Tag::String(text) => text.clone(),
        other => super::snbt::format_tag(other),
    }
}

/// Составной тег после имени, либо `with block|entity|storage`.
fn macro_args(
    ctx: &super::Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<Option<Compound>, Outcome> {
    if input.rest().trim().is_empty() {
        return Ok(None);
    }
    if input.peek_word().is_some_and(|word| word.starts_with('{')) {
        let Some(token) = input.balanced() else {
            return Err(bad("Expected compound"));
        };
        if !input.rest().trim().is_empty() {
            return Err(bad("Expected compound"));
        }
        return compound_tag(token).map(Some);
    }
    if input.word() != Some("with") {
        return Err(bad(
            "/function <name> [{nbt}|with block|entity|storage <source>]",
        ));
    }
    let Some(kind) = input.word() else {
        return Err(bad("/function <name> with <block|entity|storage> <source>"));
    };
    let place = Place::parse(call, "function", kind, input)?;
    let path = match input.is_empty() {
        true => None,
        false => Some(data::read_path(call, "function", input)?),
    };
    if !input.is_empty() {
        let key = "command.unknown.argument";
        return Err(call.syntax("function", input.rest(), false, key, Vec::new()));
    }
    let root = place.open(ctx, call.source)?.nbt(ctx.plan)?;
    let tag = match &path {
        None => root,
        Some(path) => data::single(&root, path)?,
    };
    match tag {
        Tag::Compound(map) => Ok(Some(map)),
        other => Err(failed(
            "commands.function.error.argument_not_compound",
            vec![type_name(&other).into()],
        )),
    }
}

/// `TagType.getName`.
fn type_name(tag: &Tag) -> &'static str {
    match tag {
        Tag::Byte(_) => "BYTE",
        Tag::Short(_) => "SHORT",
        Tag::Int(_) => "INT",
        Tag::Long(_) => "LONG",
        Tag::Float(_) => "FLOAT",
        Tag::Double(_) => "DOUBLE",
        Tag::ByteArray(_) => "BYTE[]",
        Tag::String(_) => "STRING",
        Tag::List(_) => "LIST",
        Tag::Compound(_) => "COMPOUND",
        Tag::IntArray(_) => "INT[]",
        Tag::LongArray(_) => "LONG[]",
    }
}

fn compound_tag(text: &str) -> Result<Compound, Outcome> {
    match super::snbt::parse_value(text) {
        Some(Tag::Compound(map)) => Ok(map),
        _ => Err(bad("Expected compound")),
    }
}

fn bad(text: &str) -> Outcome {
    Outcome::Feedback(json!({"text": text, "color": "red"}))
}

fn data_root(plan: &PlayPlan) -> Result<std::path::PathBuf, String> {
    let dir = plan
        .world_dir
        .as_deref()
        .ok_or_else(|| "world directory is not configured".to_owned())?;
    Ok(dir.join(".chunkwake-datapack-data"))
}

pub(super) fn specs() -> Vec<Spec> {
    use super::registry::{block_pos, ent, nbt_compound, nbt_path, resource_location};
    let path = || Spec::arg_leaf("path", GAMEMASTERS, nbt_path(), function);
    let source = |parser| {
        Spec::arg_leaf("source", GAMEMASTERS, parser, function).with_children(vec![path()])
    };
    vec![
        Spec::group(
            "function",
            GAMEMASTERS,
            vec![
                Spec::arg_leaf(
                    "name",
                    GAMEMASTERS,
                    chunkwake_protocol::text::Parser::Function,
                    function,
                )
                .with_children(vec![
                    Spec::arg_leaf("arguments", GAMEMASTERS, nbt_compound(), function),
                    Spec::group(
                        "with",
                        GAMEMASTERS,
                        vec![
                            Spec::group("block", GAMEMASTERS, vec![source(block_pos())]),
                            Spec::group("entity", GAMEMASTERS, vec![source(ent(false, true))]),
                            Spec::group("storage", GAMEMASTERS, vec![source(resource_location())]),
                        ],
                    ),
                ]),
            ],
        )
        .with_handler(function),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_rejects_path_traversal() {
        assert_eq!(resource("demo:pack/run").as_deref(), Some("demo:pack/run"));
        assert_eq!(resource("run").as_deref(), Some("minecraft:run"));
        for bad in [
            "",
            "..:x",
            "..\\..:x",
            "minecraft:../x",
            "minecraft:a\\..\\b",
            "minecraft:/abs",
            "minecraft:a//b",
            "Minecraft:x",
        ] {
            assert!(resource(bad).is_none(), "must reject {bad:?}");
        }
    }
}
