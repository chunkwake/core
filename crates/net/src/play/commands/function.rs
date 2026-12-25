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

use super::dispatch::{Call, Outcome, Source, Spec, failed, success, syntax_error, translate};
use super::execute::command_result;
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

/// Чем закончился запуск функции или тега.
pub(super) struct Ran {
    pub(super) lines: usize,
    pub(super) value: i32,
    pub(super) failed: bool,
    /// Кадр остановил `/return`: ваниль тогда называет результат.
    pub(super) returned: bool,
}

/// Сейчас выполняется `.mcfunction` (внешний `/return` ещё не внутри кадра).
pub(super) fn in_function() -> bool {
    DEPTH.with(Cell::get) > 0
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
        return call.syntax("function", name, true, missing.0, vec![json!(missing.1)]);
    }
    match run_with(ctx.plan, call.source, name, args.as_ref()) {
        Ok(_) if super::execute::take_refused() => Outcome::Silent,
        Ok(done) => {
            let shown = json!({"text": name.strip_prefix('#').map_or_else(
                || super::args::resource_name(name),
                super::args::resource_name,
            )});
            if done.failed {
                // `/return fail`: то же сообщение с нулём, но это провал.
                return failed("commands.function.result", vec![shown, json!(0)]);
            }
            if done.returned {
                success(
                    "commands.function.result",
                    vec![shown, json!(done.value)],
                    done.value,
                )
            } else {
                success(
                    "commands.function.scheduled.single",
                    vec![shown],
                    done.value,
                )
            }
        }
        Err(error) => Outcome::Feedback(json!({"text": error, "color": "red"})),
    }
}

/// Ключ и имя, если функции или тега нет в датапаках.
fn unknown_function(plan: &PlayPlan, name: &str) -> Option<(&'static str, String)> {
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

/// Выполнить функцию или тег функций без аргументов макроса.
pub(super) fn run(plan: &PlayPlan, source: &Source, name: &str) -> Result<Ran, String> {
    run_with(plan, source, name, None)
}

fn run_with(
    plan: &PlayPlan,
    source: &Source,
    name: &str,
    args: Option<&Compound>,
) -> Result<Ran, String> {
    // Планировщик зовёт функцию мимо диспетчера: у неё свой бюджет. Из
    // `/function` бюджет уже открыт, и эта плата — `CallFunction`.
    let _limits = super::execute::LimitsGuard::open(plan);
    if !super::execute::spend_sequence() {
        return Ok(Ran {
            lines: 0,
            value: 0,
            failed: false,
            returned: false,
        });
    }
    let _guard = DepthGuard::enter()?;
    if let Some(tag) = name.strip_prefix('#') {
        if args.is_some() {
            return Err(format!("function tag #{tag} does not take macro arguments"));
        }
        run_tag(plan, source, tag)
    } else {
        run_file(plan, source, name, args)
    }
}

fn run_file(
    plan: &PlayPlan,
    source: &Source,
    name: &str,
    args: Option<&Compound>,
) -> Result<Ran, String> {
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
    let mut lines = 0;
    let mut last = 0;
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
        let outcome = plan.run_command(source, line);
        if super::execute::take_refused() || super::execute::sequence_exhausted() {
            break;
        }
        lines += 1;
        // `/return` ставит флаг текущего кадра и не должен считаться «последней строкой».
        if let Some(stop) = pending_return() {
            return Ok(Ran {
                lines,
                value: stop.value,
                failed: stop.failed,
                returned: true,
            });
        }
        last = match outcome {
            Some(outcome) => command_result(&outcome),
            None => 0,
        };
    }
    Ok(Ran {
        lines,
        value: last,
        failed: false,
        returned: false,
    })
}

fn run_tag(plan: &PlayPlan, source: &Source, name: &str) -> Result<Ran, String> {
    let canonical = resource(name).ok_or_else(|| format!("invalid function tag: #{name}"))?;
    let (namespace, path) = canonical
        .split_once(':')
        .ok_or_else(|| format!("invalid function tag: #{name}"))?;
    let root = data_root(plan)?;
    let file = root
        .join("data")
        .join(namespace)
        .join("tags")
        .join("function")
        .join(format!("{path}.json"));
    let text =
        std::fs::read_to_string(&file).map_err(|error| format!("function tag #{name}: {error}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("function tag #{name}: {error}"))?;
    let Some(values) = value.get("values").and_then(Value::as_array) else {
        return Ok(Ran {
            lines: 0,
            value: 0,
            failed: false,
            returned: false,
        });
    };
    let mut lines = 0;
    let mut value_sum: i32 = 0;
    for entry in values {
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
        match run(plan, source, id) {
            Ok(ran) if ran.failed && required => {
                return Ok(Ran {
                    lines: lines + ran.lines,
                    value: 0,
                    failed: true,
                    returned: false,
                });
            }
            Ok(ran) if ran.failed => {}
            Ok(ran) => {
                lines += ran.lines;
                value_sum = value_sum.saturating_add(ran.value);
            }
            Err(error) if required => return Err(error),
            Err(_) => {}
        }
    }
    Ok(Ran {
        lines,
        value: value_sum,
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
    let root = match kind {
        "block" => block_args(ctx, call, input)?,
        "entity" => entity_args(ctx, call, input)?,
        "storage" => storage_args(ctx.plan, input)?,
        _ => {
            return Err(bad("/function <name> with <block|entity|storage> <source>"));
        }
    };
    let path = input.balanced();
    if !input.rest().trim().is_empty() {
        return Err(bad("Expected compound"));
    }
    match path {
        None => Ok(Some(root)),
        Some(path) => compound_at(&Tag::Compound(root), path).map(Some),
    }
}

fn compound_tag(text: &str) -> Result<Compound, Outcome> {
    match super::snbt::parse_value(text) {
        Some(Tag::Compound(map)) => Ok(map),
        _ => Err(bad("Expected compound")),
    }
}

fn compound_at(root: &Tag, path: &str) -> Result<Compound, Outcome> {
    let Some(steps) = super::snbt::parse_path(path) else {
        return Err(bad("Expected nbt path"));
    };
    match super::snbt::get_path(root, &steps) {
        Some(Tag::Compound(map)) => Ok(map),
        Some(_) => Err(bad("Macro arguments must be a compound")),
        None => Err(bad("Expected nbt path")),
    }
}

fn block_args(
    ctx: &super::Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<Compound, Outcome> {
    let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
        return Err(bad("/function <name> with block <pos> [<path>]"));
    };
    let Some(coords) = super::args::coords3(x, y, z) else {
        return Err(bad("/function <name> with block <pos> [<path>]"));
    };
    let pos = super::args::block_pos(
        coords,
        call.position(ctx),
        super::args::Basis::from_rotation(0.0, 0.0),
    );
    ctx.plan.block_nbt(pos).ok_or_else(|| {
        Outcome::Feedback(translate(
            "commands.data.block.invalid",
            vec![
                Value::from(pos[0]),
                Value::from(pos[1]),
                Value::from(pos[2]),
            ],
        ))
    })
}

fn entity_args(
    ctx: &super::Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<Compound, Outcome> {
    let Some(token) = input.balanced() else {
        return Err(bad("/function <name> with entity <target> [<path>]"));
    };
    let list = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    let Ok([target]) = <[_; 1]>::try_from(list) else {
        return Err(Outcome::Feedback(translate(
            "argument.entity.notfound.entity",
            Vec::new(),
        )));
    };
    Ok(ctx.plan.entity_nbt(&target))
}

fn storage_args(plan: &PlayPlan, input: &mut super::args::Input<'_>) -> Result<Compound, Outcome> {
    let Some(token) = input.word() else {
        return Err(bad("/function <name> with storage <id> [<path>]"));
    };
    let Some(id) = crate::play::command_storage::storage_id(token) else {
        return Err(bad("/function <name> with storage <id> [<path>]"));
    };
    Ok(crate::play::command_storage::command_storage_get(plan, &id))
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
