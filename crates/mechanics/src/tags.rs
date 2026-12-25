//! Теги реестров из каталога данных и имена ресурсов.

use chunkwake_data::world::{TagMap, TagSet};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Теги `data/minecraft/tags/<folder>`, вместе с вложенными папками и `#тегами`.
pub fn load_registry_tags(data_dir: &std::path::Path, folder: &str) -> TagMap {
    let dir = data_dir.join("data/minecraft/tags").join(folder);
    let mut raw: HashMap<String, Vec<String>> = HashMap::new();
    collect_tag_files(&dir, "", &mut raw);
    let mut out = TagMap::new();
    let mut pool: TagSet = TagSet::new();
    for name in raw.keys() {
        let mut set = TagSet::new();
        let mut seen = HashSet::new();
        expand_tag(&raw, name, &mut set, &mut seen, &mut pool);
        out.insert(name.clone(), set);
    }
    out
}

pub fn intern_tag(pool: &mut TagSet, text: String) -> Arc<str> {
    if let Some(hit) = pool.get(text.as_str()) {
        return Arc::clone(hit);
    }
    let arc: Arc<str> = Arc::from(text);
    pool.insert(Arc::clone(&arc));
    arc
}

pub fn collect_tag_files(
    dir: &std::path::Path,
    prefix: &str,
    raw: &mut HashMap<String, Vec<String>>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                continue;
            };
            let next = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            collect_tag_files(&path, &next, raw);
            continue;
        }
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let id = if prefix.is_empty() {
            format!("minecraft:{stem}")
        } else {
            format!("minecraft:{prefix}/{stem}")
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let values = value["values"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                entry
                    .as_str()
                    .or_else(|| entry.get("id").and_then(|id| id.as_str()))
                    .map(str::to_owned)
            })
            .collect();
        raw.insert(id, values);
    }
}

pub fn expand_tag(
    raw: &HashMap<String, Vec<String>>,
    name: &str,
    set: &mut TagSet,
    seen: &mut HashSet<String>,
    pool: &mut TagSet,
) {
    if !seen.insert(name.to_owned()) {
        return;
    }
    let Some(values) = raw.get(name) else {
        return;
    };
    for value in values {
        if let Some(tag) = value.strip_prefix('#') {
            let tag = if tag.contains(':') {
                tag.to_owned()
            } else {
                format!("minecraft:{tag}")
            };
            expand_tag(raw, &tag, set, seen, pool);
        } else if value.contains(':') {
            set.insert(intern_tag(pool, value.clone()));
        } else if !value.is_empty() {
            set.insert(intern_tag(pool, format!("minecraft:{value}")));
        }
    }
}

/// Имя записи ресурса: без пространства имён — `minecraft:`.
pub fn resource_name(token: &str) -> String {
    if token.contains(':') {
        token.to_owned()
    } else {
        format!("minecraft:{token}")
    }
}
