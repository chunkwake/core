//! `/datapack list|enable|disable|create`.
//!
//! Включённые паки хранятся в `<world>/datapacks/.chunkwake-enabled.json`;
//! серверный загрузчик читает этот файл при старте. Список и создание пака
//! работают сразу.

use super::Context;
use super::dispatch::{Call, Outcome, Spec};
use super::entity::usage;
use super::registry::GAMEMASTERS;
use crate::play::PlayPlan;
use chunkwake_protocol::text::{Parser, StringMode};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

const ENABLED_FILE: &str = ".chunkwake-enabled.json";

fn datapacks_dir(ctx: &Context<'_>) -> Option<PathBuf> {
    ctx.plan.world_dir.as_ref().map(|d| d.join("datapacks"))
}

fn pack_name(path: &Path) -> Option<String> {
    if path.is_dir() {
        path.file_name()?.to_str().map(str::to_owned)
    } else if path.extension().is_some_and(|e| e == "zip") {
        path.file_stem()?.to_str().map(str::to_owned)
    } else {
        None
    }
}

fn packs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ok = path.is_dir() && path.join("pack.mcmeta").is_file()
            || path.extension().is_some_and(|e| e == "zip");
        if ok && let Some(name) = pack_name(&path) {
            out.push((name, path));
        }
    }
    out.sort();
    out
}

fn enabled_path(dir: &Path) -> PathBuf {
    dir.join(ENABLED_FILE)
}

fn read_enabled(dir: &Path, all: &[(String, PathBuf)]) -> Vec<String> {
    match fs::read_to_string(enabled_path(dir)) {
        Ok(text) => serde_json::from_str::<Vec<String>>(&text).unwrap_or_default(),
        Err(_) => all.iter().map(|(n, _)| n.clone()).collect(),
    }
}

fn write_enabled(dir: &Path, names: &[String]) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let text = serde_json::to_vec_pretty(names).unwrap_or_else(|_| b"[]".to_vec());
    fs::write(enabled_path(dir), text)
}

fn list_text(ctx: &Context<'_>, available: bool) -> String {
    let Some(dir) = datapacks_dir(ctx) else {
        return "[vanilla]".into();
    };
    let all = packs(&dir);
    let enabled = read_enabled(&dir, &all);
    let mut names = vec!["vanilla".to_owned()];
    for (name, _) in &all {
        if available || enabled.contains(name) {
            names.push(format!("file/{name}"));
        }
    }
    format!(
        "There are {} data packs: [{}]",
        names.len(),
        names.join(", ")
    )
}

/// `/datapack list [available|enabled]`.
pub(super) fn list(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    Outcome::Feedback(json!({"text": list_text(ctx, true)}))
}

pub(super) fn list_available(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    list(ctx, call)
}

pub(super) fn list_enabled(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    Outcome::Feedback(json!({"text": list_text(ctx, false)}))
}

/// `DatapackManager` плагинов: строки `имя включён`, ваниль всегда включена.
pub(in crate::play) fn api_list(dir: Option<PathBuf>) -> String {
    let mut out = "vanilla 1".to_owned();
    if let Some(dir) = dir {
        let all = packs(&dir);
        let enabled = read_enabled(&dir, &all);
        for (name, _) in &all {
            let on = u8::from(enabled.contains(name));
            out.push_str(&format!("\nfile/{name} {on}"));
        }
    }
    out
}

/// `Datapack.setEnabled`: тот же файл, что и у `/datapack enable|disable`.
pub(in crate::play) fn api_set(dir: &Path, name: &str, enable: bool) -> Result<(), String> {
    let all = packs(dir);
    let mut enabled = read_enabled(dir, &all);
    enabled.retain(|n| all.iter().any(|(known, _)| known == n));
    if !all.iter().any(|(n, _)| n == name) {
        return Err(format!("unknown data pack {name}"));
    }
    if !enable {
        enabled.retain(|n| n != name);
    } else if !enabled.iter().any(|n| n == name) {
        enabled.push(name.to_owned());
    }
    write_enabled(dir, &enabled).map_err(|e| e.to_string())
}

fn edit_enabled(ctx: &Context<'_>, name: &str, enable: bool) -> Result<(), String> {
    let Some(dir) = datapacks_dir(ctx) else {
        return Err("world directory is unavailable".into());
    };
    api_set(&dir, name, enable)
}

/// Место нового пака среди включённых (`Inserter`).
fn place(dir: &Path, name: &str, side: &str, existing: Option<&str>) -> Result<(), String> {
    let mut enabled = read_enabled(dir, &packs(dir));
    enabled.retain(|n| n != name);
    let beside = |existing: Option<&str>| {
        let existing = existing.unwrap_or("");
        // Ванильный пак всегда первый, его в списке нет.
        if existing == "vanilla" {
            return Ok(0);
        }
        let found = enabled.iter().position(|n| n == existing);
        found.ok_or_else(|| format!("unknown data pack {existing}"))
    };
    let at = match side {
        "first" => 0,
        "before" => beside(existing)?,
        "after" if existing == Some("vanilla") => 0,
        "after" => beside(existing)? + 1,
        _ => enabled.len(),
    };
    enabled.insert(at, name.to_owned());
    write_enabled(dir, &enabled).map_err(|e| e.to_string())
}

pub(super) fn enable(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage("/datapack enable <name>");
    };
    let name = name.strip_prefix("file/").unwrap_or(name);
    let done = edit_enabled(ctx, name, true).and_then(|()| match input.word() {
        Some(side) => {
            let existing = input.word();
            let existing = existing.map(|n| n.strip_prefix("file/").unwrap_or(n));
            let dir = datapacks_dir(ctx).ok_or("world directory is unavailable")?;
            place(&dir, name, side, existing)
        }
        None => Ok(()),
    });
    match done {
        Ok(()) => Outcome::Feedback(json!({"text": format!("Enabled data pack {name}")})),
        Err(e) => Outcome::Feedback(json!({"text": e})),
    }
}

pub(super) fn disable(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage("/datapack disable <name>");
    };
    let name = name.strip_prefix("file/").unwrap_or(name);
    if name == "vanilla" {
        return Outcome::Feedback(json!({"text": "The vanilla data pack cannot be disabled"}));
    }
    match edit_enabled(ctx, name, false) {
        Ok(()) => Outcome::Feedback(json!({"text": format!("Disabled data pack {name}")})),
        Err(e) => Outcome::Feedback(json!({"text": e})),
    }
}

/// Идентификатор пака — относительный путь внутри `datapacks/`: только
/// безопасные символы и ни одного `.`/`..`-сегмента, иначе `create` мог бы
/// создать каталог и записать `pack.mcmeta` за пределами мира.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.ends_with('.'))
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
}

pub(super) fn create(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(id) = input.word() else {
        return usage("/datapack create <id> <description>");
    };
    let description = input.greedy();
    if description.is_empty() {
        return usage("/datapack create <id> <description>");
    }
    if !valid_id(id) {
        return Outcome::Feedback(json!({"text": "Invalid data pack id"}));
    }
    let Some(dir) = datapacks_dir(ctx) else {
        return Outcome::Feedback(json!({"text": "world directory is unavailable"}));
    };
    let pack = dir.join(id);
    if pack.exists() {
        return Outcome::Feedback(json!({"text": format!("Data pack {id} already exists")}));
    }
    let meta = json!({
        "pack": {
            "description": super::text::parse(description)
                .unwrap_or_else(|| json!({"text": description})),
            "min_format": 121,
            "max_format": 121
        }
    });
    let result = (|| -> std::io::Result<()> {
        fs::create_dir_all(pack.join("data"))?;
        fs::write(
            pack.join("pack.mcmeta"),
            serde_json::to_vec_pretty(&meta).unwrap_or_default(),
        )
    })();
    match result {
        Ok(()) => Outcome::Feedback(json!({"text": format!("Created data pack {id}")})),
        Err(e) => Outcome::Feedback(json!({"text": e.to_string()})),
    }
}

/// Имена паков для подсказок: включённые или остальные
/// (`StringArgumentType.escapeIfRequired` берёт имя с `/` в кавычки).
pub(super) fn names(plan: &PlayPlan, enabled: bool) -> Vec<String> {
    let list = api_list(plan.world_dir.as_ref().map(|d| d.join("datapacks")));
    list.lines()
        .filter_map(|line| line.rsplit_once(' '))
        .filter(|(_, on)| (*on == "1") == enabled)
        .map(|(name, _)| {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+');
            if name.chars().all(plain) {
                name.to_owned()
            } else {
                format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
            }
        })
        .collect()
}

pub(super) fn specs() -> Vec<Spec> {
    let name = || Parser::String(StringMode::Quotable);
    let beside = |side: &str| {
        let existing = Spec::arg_leaf("existing", GAMEMASTERS, name(), enable);
        Spec::group(side, GAMEMASTERS, vec![existing])
    };
    vec![
        Spec::group(
            "datapack",
            GAMEMASTERS,
            vec![
                Spec::exec(
                    "list",
                    GAMEMASTERS,
                    list,
                    vec![
                        Spec::literal_leaf("available", GAMEMASTERS, list_available),
                        Spec::literal_leaf("enabled", GAMEMASTERS, list_enabled),
                    ],
                ),
                Spec::group(
                    "enable",
                    GAMEMASTERS,
                    vec![
                        Spec::arg_leaf("name", GAMEMASTERS, name(), enable).with_children(vec![
                            beside("after"),
                            beside("before"),
                            Spec::literal_leaf("first", GAMEMASTERS, enable),
                            Spec::literal_leaf("last", GAMEMASTERS, enable),
                        ]),
                    ],
                )
                .with_handler(enable),
                Spec::group(
                    "disable",
                    GAMEMASTERS,
                    vec![Spec::arg_leaf("name", GAMEMASTERS, name(), disable)],
                )
                .with_handler(disable),
                Spec::group(
                    "create",
                    GAMEMASTERS,
                    vec![Spec::arg(
                        "id",
                        GAMEMASTERS,
                        name(),
                        vec![Spec::arg_leaf(
                            "description",
                            GAMEMASTERS,
                            Parser::Component,
                            create,
                        )],
                    )],
                )
                .with_handler(create),
            ],
        )
        .with_handler(list),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_rejects_path_traversal_ids() {
        for id in [
            "..",
            "../escape",
            "a/../../escape",
            "/absolute",
            "a//b",
            "./pack",
            "pack.",
            "pack\\escape",
            "pack:stream",
        ] {
            assert!(!valid_id(id), "id must be rejected: {id:?}");
        }
        for id in ["pack", "my_pack-1.2", "namespace/pack"] {
            assert!(valid_id(id), "id must be accepted: {id:?}");
        }
    }

    #[test]
    fn packs_and_enabled_file_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "chunkwake-datapack-test-{}-{}",
            std::process::id(),
            std::line!()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::write(dir.join("a").join("pack.mcmeta"), "{}").unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::write(dir.join("b").join("pack.mcmeta"), "{}").unwrap();
        fs::write(dir.join("ignore.txt"), "").unwrap();
        let all = packs(&dir);
        assert_eq!(
            all.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(read_enabled(&dir, &all), ["a", "b"]);
        write_enabled(&dir, &["b".to_owned()]).unwrap();
        assert_eq!(read_enabled(&dir, &all), ["b"]);
        // `enable <name> first|last|before|after`.
        place(&dir, "a", "first", None).unwrap();
        assert_eq!(read_enabled(&dir, &all), ["a", "b"]);
        place(&dir, "a", "after", Some("b")).unwrap();
        assert_eq!(read_enabled(&dir, &all), ["b", "a"]);
        place(&dir, "a", "before", Some("b")).unwrap();
        assert_eq!(read_enabled(&dir, &all), ["a", "b"]);
        assert!(place(&dir, "a", "after", Some("нет")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
