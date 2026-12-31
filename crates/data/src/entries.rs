//! Записи data-driven реестров из всех пространств имён каталога данных.
//!
//! У ванили пространство одно — `minecraft`, остальные приносят датапаки мира
//! и плагинов. Записи `minecraft` идут первыми: их порядок от пака не зависит.

use std::path::{Path, PathBuf};

/// `(ns:path, файл)` из `data/<ns>/<kind>/**/*.json` по возрастанию.
pub fn files(root: &Path, kind: &str) -> Vec<(String, PathBuf)> {
    let data = root.join("data");
    let mut spaces: Vec<String> = std::fs::read_dir(&data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join(kind).is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    spaces.sort_by_key(|ns| (ns != "minecraft", ns.clone()));
    let mut out = Vec::new();
    for ns in spaces {
        let start = out.len();
        walk(&data.join(&ns).join(kind), &mut format!("{ns}:"), &mut out);
        out[start..].sort();
    }
    out
}

fn walk(dir: &Path, id: &mut String, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let len = id.len();
        if path.is_dir() {
            id.push_str(&entry.file_name().to_string_lossy());
            id.push('/');
            walk(&path, id, out);
        } else if path.extension().is_some_and(|x| x == "json")
            && let Some(stem) = path.file_stem()
        {
            id.push_str(&stem.to_string_lossy());
            out.push((id.clone(), path));
        }
        id.truncate(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Свои записи ванили идут первыми, вложенный путь входит в имя.
    #[test]
    fn vanilla_entries_come_before_the_packs() {
        let root = std::env::temp_dir().join(format!("chunkwake-entries-{}", std::process::id()));
        for name in [
            "alpha/recipe/a/b",
            "minecraft/recipe/z",
            "beta/loot_table/x",
        ] {
            let path = root.join("data").join(format!("{name}.json"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        let ids: Vec<String> = files(&root, "recipe").into_iter().map(|e| e.0).collect();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(ids, ["minecraft:z", "alpha:a/b"]);
    }
}
