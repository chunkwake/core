//! Все ключи переводов в исходниках крейта есть в языковых данных сервера.

use std::path::{Path, PathBuf};

/// Начала ключей, которые клиент получает переводом.
const PREFIXES: [&str; 13] = [
    "advancement.",
    "argument.",
    "arguments.",
    "chat.",
    "command.",
    "commands.",
    "container.",
    "death.",
    "multiplayer.",
    "parsing.",
    "permissions.",
    "recipe.",
    "slot.",
];

/// Та же выгрузка, что читает `command_language` сервера.
fn language() -> Option<serde_json::Map<String, serde_json::Value>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    ["debug", "release"].iter().find_map(|profile| {
        let file = root
            .join(profile)
            .join("generated/26.4.1/assets/minecraft/lang/en_us.json");
        serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
    })
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Литералы строки, похожие на целый ключ перевода.
fn keys_in(line: &str) -> Vec<&str> {
    let code = line.trim_start();
    // Префиксы для `starts_with`/`ends_with` и комментарии ключами не являются.
    if code.starts_with("//") || code.contains("starts_with(") || code.contains("ends_with(") {
        return Vec::new();
    }
    line.split('"')
        .skip(1)
        .step_by(2)
        .filter(|text| {
            PREFIXES.iter().any(|prefix| text.starts_with(prefix))
                && !text.ends_with('.')
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
        })
        .collect()
}

#[test]
fn literals_are_taken_whole() {
    assert_eq!(
        keys_in(r#"failed("commands.ban.failed", x)"#),
        ["commands.ban.failed"]
    );
    assert!(keys_in(r#"key.starts_with("commands.bossbar.get.")"#).is_empty());
    assert!(keys_in(r#"format!("commands.title.{shape}")"#).is_empty());
}

#[test]
fn translation_keys_exist_in_vanilla_language() {
    let Some(language) = language() else {
        return;
    };
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut missing = Vec::new();
    for file in files {
        if file.ends_with("lang_keys_tests.rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            for key in keys_in(line) {
                if !language.contains_key(key) {
                    missing.push(format!("{}:{}: {key}", file.display(), number + 1));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "нет в en_us.json:\n{}",
        missing.join("\n")
    );
}
