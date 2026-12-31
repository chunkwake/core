//! Теги реестров из каталога данных и имена ресурсов.

use chunkwake_data::world::{TagMap, TagSet};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Теги `data/<ns>/tags/<folder>`, вместе с вложенными папками и `#тегами`.
pub fn load_registry_tags(data_dir: &std::path::Path, folder: &str) -> TagMap {
    let raw: HashMap<String, Vec<String>> =
        chunkwake_data::entries::files(data_dir, &format!("tags/{folder}"))
            .into_iter()
            .filter_map(|(id, path)| Some((id, tag_values(&path)?)))
            .collect();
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

fn tag_values(path: &std::path::Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let value = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    let entries = value["values"].as_array().into_iter().flatten();
    let ids = entries.filter_map(|entry| {
        entry
            .as_str()
            .or_else(|| entry.get("id").and_then(|id| id.as_str()))
            .map(str::to_owned)
    });
    Some(ids.collect())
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
