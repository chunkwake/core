//! `/function <name>`: выполнение `.mcfunction` из датапаков.

use std::cell::Cell;

use super::dispatch::{Call, Outcome, Source, Spec, translate};
use super::registry::{GAMEMASTERS, greedy};
use crate::play::PlayPlan;
use serde_json::{Value, json};

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

const MAX_DEPTH: u32 = 64;

/// Имя ресурса `namespace:path` (без ведущего `#`).
fn resource(name: &str) -> Option<(&str, &str)> {
    let name = name.trim();
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    if namespace.is_empty()
        || path.is_empty()
        || namespace.contains('/')
        || path.contains("..")
        || path.starts_with('/')
    {
        return None;
    }
    Some((namespace, path))
}

fn usage() -> Outcome {
    Outcome::Feedback(translate(
        "commands.function.usage",
        vec![Value::String("/function <name>".into())],
    ))
}

fn function(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage();
    };
    match run(ctx.plan, call.source, name) {
        Ok(count) => Outcome::Feedback(translate(
            "commands.function.success",
            vec![json!(count), json!({ "text": name })],
        )),
        Err(error) => Outcome::Feedback(json!({"text": error, "color": "red"})),
    }
}

/// Выполнить функцию или тег функций. Возвращает число выполненных функций.
pub(super) fn run(plan: &PlayPlan, source: &Source, name: &str) -> Result<usize, String> {
    let stack = DEPTH.with(Cell::get);
    if stack >= MAX_DEPTH {
        return Err(format!("function recursion limit ({MAX_DEPTH}) reached"));
    }
    DEPTH.with(|depth| depth.set(stack + 1));
    let result = if let Some(tag) = name.strip_prefix('#') {
        run_tag(plan, source, tag)
    } else {
        run_file(plan, source, name)
    };
    DEPTH.with(|depth| depth.set(stack));
    result
}

fn run_file(plan: &PlayPlan, source: &Source, name: &str) -> Result<usize, String> {
    let (namespace, path) =
        resource(name).ok_or_else(|| format!("invalid function name: {name}"))?;
    let root = data_root(plan)?;
    let file = root
        .join("data")
        .join(namespace)
        .join("function")
        .join(format!("{path}.mcfunction"));
    let text =
        std::fs::read_to_string(&file).map_err(|error| format!("function {name}: {error}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut count = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix('/').unwrap_or(line);
        // Макросы (`$... $(...)`) требуют `with`-аргументов; строку без них
        // выполнять нельзя, поэтому пропускаем.
        if line.starts_with('$') {
            continue;
        }
        let _ = plan.run_command(source, line);
        count += 1;
    }
    Ok(count)
}

fn run_tag(plan: &PlayPlan, source: &Source, name: &str) -> Result<usize, String> {
    let (namespace, path) =
        resource(name).ok_or_else(|| format!("invalid function tag: #{name}"))?;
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
        return Ok(0);
    };
    let mut count = 0;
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
            Ok(n) => count += n,
            Err(error) if required => return Err(error),
            Err(_) => {}
        }
    }
    Ok(count)
}

fn data_root(plan: &PlayPlan) -> Result<std::path::PathBuf, String> {
    let dir = plan
        .world_dir
        .as_deref()
        .ok_or_else(|| "world directory is not configured".to_owned())?;
    Ok(dir.join(".chunkwake-datapack-data"))
}

pub(super) fn specs() -> Vec<Spec> {
    vec![
        Spec::group(
            "function",
            GAMEMASTERS,
            vec![Spec::arg_leaf("name", GAMEMASTERS, greedy(), function)],
        )
        .with_handler(function),
    ]
}
