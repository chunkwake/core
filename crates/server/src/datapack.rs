//! `worldgen/*` из датапаков поверх встроенных данных.
//!
//! Ваниль после встроенного датапака читает паки из `<world>/datapacks`
//! (каталог или `.zip`). Здесь для генерации собирается временный каталог:
//! встроенные данные копируются как есть, затем из паков накладываются
//! `data/<ns>/worldgen/**`, `data/<ns>/tags/worldgen/**`, а также функции
//! (`data/<ns>/function/**` и `data/<ns>/tags/function/**`) для `/function`.
//! Теги без `"replace": true` дополняются, как в ванили.
//!
//! Паки плагинов (`LifecycleEvents.DATAPACK_DISCOVERY`) накладываются так же:
//! Java распаковывает включённые в каталог мира и передаёт их пути.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value};

/// Каталог собранных данных внутри мира. Пересоздаётся на каждом запуске,
/// чтобы правка пака не оставляла старый `worldgen`.
const MERGED_DIR: &str = ".chunkwake-datapack-data";

/// Корень данных для генерации: встроенный, если паков нет, иначе собранный.
pub fn merged_data_dir(generated: &Path, world: &Path) -> Result<PathBuf, String> {
    let packs = pack_paths(&world.join("datapacks"))?;
    if packs.is_empty() {
        return Ok(generated.to_path_buf());
    }
    let target = world.join(MERGED_DIR);
    if target.exists() {
        fs::remove_dir_all(&target)
            .map_err(|e| format!("datapacks: remove {}: {e}", target.display()))?;
    }
    fs::create_dir_all(&target)
        .map_err(|e| format!("datapacks: create {}: {e}", target.display()))?;
    copy_tree(generated, &target)?;
    for pack in packs {
        // `pack.mcmeta.filter.block` скрывает ресурсы паков ниже по приоритету;
        // собственные файлы пака применяются уже после фильтра.
        let filters = pack_filter(&pack)?;
        if !filters.is_empty() {
            remove_filtered(&target, &filters)?;
        }
        if pack.is_dir() {
            overlay_dir(&pack, &target)?;
        } else {
            overlay_zip(&pack, &target)?;
        }
    }
    Ok(target)
}

/// Записи реестров и теги из `RegistryEvents` плагинов поверх `data` (тот же
/// вид, что у датапака). Возвращает каталог данных и признак «изменена запись
/// `minecraft`»: тогда клиенту нужны сами данные, а не ссылка на его пак.
pub fn plugin_entries(data: &Path, world: &Path, entries: &str) -> Result<(PathBuf, bool), String> {
    let value: Value =
        serde_json::from_str(entries).map_err(|e| format!("plugin registry entries: {e}"))?;
    let empty = Map::new();
    // Паки из `DATAPACK_DISCOVERY`: Java распаковала их в каталог мира.
    let packs: Vec<&str> = value["packs"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let files = value["files"].as_object().unwrap_or(&empty);
    let tags = value["tags"].as_object().unwrap_or(&empty);
    if files.is_empty() && tags.is_empty() && packs.is_empty() {
        return Ok((data.to_path_buf(), false));
    }
    let target = world.join(MERGED_DIR);
    if data != target {
        if target.exists() {
            fs::remove_dir_all(&target)
                .map_err(|e| format!("datapacks: remove {}: {e}", target.display()))?;
        }
        fs::create_dir_all(&target)
            .map_err(|e| format!("datapacks: create {}: {e}", target.display()))?;
        copy_tree(data, &target)?;
    }
    let place = |name: &str| -> Result<PathBuf, String> {
        let path = safe_zip_path(name)
            .filter(|p| p.starts_with("data"))
            .ok_or_else(|| format!("plugin registry entries: bad path {name}"))?;
        let to = target.join(path);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("datapacks: create {}: {e}", parent.display()))?;
        }
        Ok(to)
    };
    let mut changed = false;
    for pack in packs {
        let pack = Path::new(pack);
        let filters = pack_filter(pack)?;
        if !filters.is_empty() {
            remove_filtered(&target, &filters)?;
        }
        // Клиент знает свои биомы и измерения сам: правленые шлём целиком.
        changed |= !filters.is_empty()
            || ["worldgen/biome", "dimension_type"].iter().any(|kind| {
                let dir = Path::new("data/minecraft").join(kind);
                pack.join(&dir).is_dir()
            });
        overlay_dir(pack, &target)?;
    }
    for (name, json) in files {
        let to = place(name)?;
        changed |= to.exists() && name.starts_with("data/minecraft/");
        fs::write(&to, json.to_string())
            .map_err(|e| format!("datapacks: write {}: {e}", to.display()))?;
    }
    for (name, values) in tags {
        merge_tag_text(
            &serde_json::json!({ "values": values }).to_string(),
            &place(name)?,
        )?;
    }
    Ok((target, changed))
}

/// Паки в порядке применения: имена по возрастанию, как в `DatapackRepository`.
fn pack_paths(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("datapacks: read {}: {error}", dir.display())),
    };
    let mut packs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.join("pack.mcmeta").is_file() {
                packs.push(path);
            }
        } else if path.extension().is_some_and(|ext| ext == "zip") {
            packs.push(path);
        }
    }
    packs.sort();
    // `/datapack disable` пишет список включённых паков; без файла включены все.
    if let Ok(text) = fs::read_to_string(dir.join(".chunkwake-enabled.json"))
        && let Ok(names) = serde_json::from_str::<Vec<String>>(&text)
    {
        packs.retain(|p| {
            let name = if p.is_dir() {
                p.file_name().and_then(|n| n.to_str())
            } else {
                p.file_stem().and_then(|n| n.to_str())
            };
            name.is_some_and(|n| names.iter().any(|e| e == n))
        });
    }
    Ok(packs)
}

/// Правило `pack.mcmeta.filter.block`: `namespace`/`path` — regex.
struct Filter {
    namespace: Option<Regex>,
    path: Option<Regex>,
}

impl Filter {
    fn matches(&self, namespace: &str, path: &str) -> bool {
        self.namespace
            .as_ref()
            .is_none_or(|re| re.is_match(namespace))
            && self.path.as_ref().is_none_or(|re| re.is_match(path))
    }
}

fn compile_pattern(text: &str) -> Option<Regex> {
    // `IdentifierPattern` сравнивает строку целиком.
    Regex::new(&format!("^(?:{text})$")).ok()
}

/// `filter.block` из `pack.mcmeta` пака (каталог или zip).
fn pack_filter(pack: &Path) -> Result<Vec<Filter>, String> {
    let text = if pack.is_dir() {
        match fs::read_to_string(pack.join("pack.mcmeta")) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(format!(
                    "datapacks: {}: {error}",
                    pack.join("pack.mcmeta").display()
                ));
            }
        }
    } else {
        let file =
            File::open(pack).map_err(|e| format!("datapacks: open {}: {e}", pack.display()))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("datapacks: zip {}: {e}", pack.display()))?;
        match archive.by_name("pack.mcmeta") {
            Ok(mut entry) => {
                let mut text = String::new();
                entry
                    .read_to_string(&mut text)
                    .map_err(|e| format!("datapacks: zip {}: {e}", pack.display()))?;
                Some(text)
            }
            Err(_) => None,
        }
    };
    let Some(text) = text else {
        return Ok(Vec::new());
    };
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("datapacks: pack.mcmeta: {e}"))?;
    let Some(block) = value
        .get("filter")
        .and_then(|f| f.get("block"))
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for rule in block {
        let namespace = rule.get("namespace").and_then(Value::as_str);
        let path = rule.get("path").and_then(Value::as_str);
        if namespace.is_none() && path.is_none() {
            continue;
        }
        out.push(Filter {
            namespace: namespace.and_then(compile_pattern),
            path: path.and_then(compile_pattern),
        });
    }
    Ok(out)
}

/// Удаляет из уже собранного каталога ресурсы, попавшие под фильтр пака.
fn remove_filtered(root: &Path, filters: &[Filter]) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path, filters: &[Filter]) -> Result<(), String> {
        for entry in
            fs::read_dir(dir).map_err(|e| format!("datapacks: read {}: {e}", dir.display()))?
        {
            let entry = entry.map_err(|e| format!("datapacks: read {}: {e}", dir.display()))?;
            let path = entry.path();
            let ty = entry
                .file_type()
                .map_err(|e| format!("datapacks: type {}: {e}", path.display()))?;
            if ty.is_dir() {
                walk(root, &path, filters)?;
                continue;
            }
            if !ty.is_file() {
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.with_extension("").to_string_lossy().replace('\\', "/");
            let mut parts = rel.splitn(3, '/');
            let Some(kind) = parts.next() else {
                continue;
            };
            if kind != "data" && kind != "assets" {
                continue;
            }
            let Some(namespace) = parts.next() else {
                continue;
            };
            let Some(resource) = parts.next() else {
                continue;
            };
            if filters
                .iter()
                .any(|filter| filter.matches(namespace, resource))
            {
                fs::remove_file(&path)
                    .map_err(|e| format!("datapacks: remove {}: {e}", path.display()))?;
            }
        }
        Ok(())
    }
    walk(root, root, filters)
}

/// Встроенные данные в собранный каталог. Кэши не копируются: иначе
/// `worldgen.v1.bin` перекрыл бы файлы пака.
fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    for entry in fs::read_dir(src).map_err(|e| format!("datapacks: read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("datapacks: read {}: {e}", src.display()))?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with("chunkwake-derived-") || text.starts_with(".chunkwake-") {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        let ty = entry
            .file_type()
            .map_err(|e| format!("datapacks: type {}: {e}", from.display()))?;
        if ty.is_dir() {
            fs::create_dir_all(&to)
                .map_err(|e| format!("datapacks: create {}: {e}", to.display()))?;
            copy_tree(&from, &to)?;
        } else if ty.is_file() {
            fs::copy(&from, &to).map_err(|e| {
                format!("datapacks: copy {} → {}: {e}", from.display(), to.display())
            })?;
        }
    }
    Ok(())
}

/// Файл пака, который влияет на генерацию: `minecraft/worldgen`, его теги,
/// `dimension_type`, описания измерений `dimension` и шаблоны
/// `structure/*.nbt`. Остальные данные пака сюда не попадают.
fn worldgen_path(rel: &Path) -> bool {
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    matches!(parts.as_slice(), [data, ns, worldgen, ..]
        if data == "data" && !ns.is_empty() && worldgen == "worldgen")
        || matches!(parts.as_slice(), [data, ns, tags, worldgen, ..]
            if data == "data" && !ns.is_empty() && tags == "tags" && worldgen == "worldgen")
        || matches!(parts.as_slice(), [data, ns, kind, ..]
            if data == "data" && !ns.is_empty() && (kind == "dimension_type" || kind == "dimension"))
        || matches!(parts.as_slice(), [data, ns, kind, .., file]
            if data == "data" && !ns.is_empty() && kind == "structure" && file.ends_with(".nbt"))
}

/// Функции и их теги: их читает `/function`, на генерацию они не влияют.
fn function_path(rel: &Path) -> bool {
    let parts: Vec<_> = rel.iter().filter_map(|s| s.to_str()).collect();
    match parts.as_slice() {
        ["data", _, "function", .., file] => file.ends_with(".mcfunction"),
        ["data", _, "tags", "function", .., file] => file.ends_with(".json"),
        _ => false,
    }
}

fn tag_path(rel: &Path) -> bool {
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    matches!(parts.as_slice(), [data, ns, tags, worldgen, ..]
        if data == "data" && !ns.is_empty() && tags == "tags"
            && (worldgen == "worldgen" || worldgen == "function"))
}

fn overlay_dir(pack: &Path, target: &Path) -> Result<(), String> {
    let mut stack = vec![pack.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in
            fs::read_dir(&dir).map_err(|e| format!("datapacks: read {}: {e}", dir.display()))?
        {
            let entry = entry.map_err(|e| format!("datapacks: read {}: {e}", dir.display()))?;
            let path = entry.path();
            let ty = entry
                .file_type()
                .map_err(|e| format!("datapacks: type {}: {e}", path.display()))?;
            if ty.is_dir() {
                stack.push(path);
                continue;
            }
            if !ty.is_file() {
                continue;
            }
            let Ok(rel) = path.strip_prefix(pack) else {
                continue;
            };
            if !worldgen_path(rel) && !function_path(rel) {
                continue;
            }
            let to = target.join(rel);
            if tag_path(rel) {
                merge_tag(&path, &to)?;
            } else {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("datapacks: create {}: {e}", parent.display()))?;
                }
                fs::copy(&path, &to).map_err(|e| {
                    format!("datapacks: copy {} → {}: {e}", path.display(), to.display())
                })?;
            }
        }
    }
    Ok(())
}

fn overlay_zip(pack: &Path, target: &Path) -> Result<(), String> {
    let file = File::open(pack).map_err(|e| format!("datapacks: open {}: {e}", pack.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("datapacks: zip {}: {e}", pack.display()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("datapacks: zip {} #{i}: {e}", pack.display()))?;
        if entry.is_dir() {
            continue;
        }
        let Some(rel) = safe_zip_path(entry.name()) else {
            continue;
        };
        if !worldgen_path(&rel) && !function_path(&rel) {
            continue;
        }
        let to = target.join(&rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("datapacks: create {}: {e}", parent.display()))?;
        }
        if tag_path(&rel) {
            let mut text = String::new();
            entry
                .read_to_string(&mut text)
                .map_err(|e| format!("datapacks: zip {}: {e}", pack.display()))?;
            merge_tag_text(&text, &to)?;
        } else {
            let mut out = File::create(&to)
                .map_err(|e| format!("datapacks: create {}: {e}", to.display()))?;
            io::copy(&mut entry, &mut out)
                .map_err(|e| format!("datapacks: unzip {}: {e}", to.display()))?;
        }
    }
    Ok(())
}

/// Путь из zip без `..`, абсолютных корней и префиксов диска.
fn safe_zip_path(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(name.replace('\\', "/"));
    if path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return None;
    }
    Some(path)
}

fn merge_tag(from: &Path, to: &Path) -> Result<(), String> {
    let text =
        fs::read_to_string(from).map_err(|e| format!("datapacks: tag {}: {e}", from.display()))?;
    merge_tag_text(&text, to)
}

/// Ванильный тег: `replace: true` перекрывает файл целиком, иначе значения
/// дополняются к уже собранным.
fn merge_tag_text(text: &str, to: &Path) -> Result<(), String> {
    let incoming: Value =
        serde_json::from_str(text).map_err(|e| format!("datapacks: tag {}: {e}", to.display()))?;
    let replace = incoming
        .get("replace")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut merged = if !replace && to.is_file() {
        let old =
            fs::read_to_string(to).map_err(|e| format!("datapacks: tag {}: {e}", to.display()))?;
        serde_json::from_str(&old).map_err(|e| format!("datapacks: tag {}: {e}", to.display()))?
    } else {
        Value::Object(Map::new())
    };
    let object = merged
        .as_object_mut()
        .ok_or_else(|| format!("datapacks: tag {}: not an object", to.display()))?;
    let values = object
        .entry("values")
        .or_insert_with(|| Value::Array(Vec::new()));
    let list = values
        .as_array_mut()
        .ok_or_else(|| format!("datapacks: tag {}: values not an array", to.display()))?;
    if replace {
        list.clear();
    }
    if let Some(more) = incoming.get("values").and_then(Value::as_array) {
        for value in more {
            if replace || !list.contains(value) {
                list.push(value.clone());
            }
        }
    }
    if replace {
        object.insert("replace".into(), Value::Bool(true));
    }
    let encoded =
        serde_json::to_vec(&merged).map_err(|e| format!("datapacks: tag {}: {e}", to.display()))?;
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("datapacks: create {}: {e}", parent.display()))?;
    }
    fs::write(to, encoded).map_err(|e| format!("datapacks: tag {}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use zip::write::SimpleFileOptions;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "chunkwake-datapack-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Пак плагина накладывается целиком; правка биомов `minecraft` — повод
    /// отдать клиенту сами данные.
    #[test]
    fn plugin_packs_are_overlaid() {
        let (root, world, pack) = (temp("base"), temp("world"), temp("pack"));
        write(
            &root.join("data/minecraft/dimension_type/overworld.json"),
            "{}",
        );
        write(
            &pack.join("data/test/dimension_type/deep.json"),
            "{\"height\":1024}",
        );
        write(&pack.join("data/test/structure/ship.nbt"), "nbt");
        let entries = serde_json::json!({ "packs": [pack] }).to_string();
        let (merged, changed) = plugin_entries(&root, &world, &entries).unwrap();
        assert!(!changed);
        // Шаблон пака виден `/place template` и пулам.
        assert!(merged.join("data/test/structure/ship.nbt").is_file());
        let deep = fs::read_to_string(merged.join("data/test/dimension_type/deep.json")).unwrap();
        assert_eq!(deep, "{\"height\":1024}");
        assert!(
            merged
                .join("data/minecraft/dimension_type/overworld.json")
                .is_file()
        );

        write(
            &pack.join("data/minecraft/worldgen/biome/plains.json"),
            "{}",
        );
        assert!(plugin_entries(&root, &world, &entries).unwrap().1);
        for dir in [root, world, pack] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    fn generated(root: &Path) {
        write(
            &root.join("data/minecraft/worldgen/noise_settings/overworld.json"),
            r#"{"seed":1}"#,
        );
        write(
            &root.join("data/minecraft/tags/worldgen/structure/test.json"),
            r#"{"replace":false,"values":["minecraft:a"]}"#,
        );
        write(
            &root.join("chunkwake-derived-v2/worldgen.v1.bin"),
            "stale cache",
        );
    }

    #[test]
    fn no_packs_uses_generated_data() {
        let root = temp("none");
        generated(&root.join("generated"));
        let merged = merged_data_dir(&root.join("generated"), &root.join("world")).unwrap();
        assert_eq!(merged, root.join("generated"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn directory_pack_overrides_worldgen_and_merges_tags() {
        let root = temp("dir");
        let generated_dir = root.join("generated");
        generated(&generated_dir);
        let pack = root.join("world/datapacks/pack");
        write(&pack.join("pack.mcmeta"), r#"{"pack":{"pack_format":61}}"#);
        write(
            &pack.join("data/minecraft/worldgen/noise_settings/overworld.json"),
            r#"{"seed":2}"#,
        );
        write(
            &pack.join("data/minecraft/tags/worldgen/structure/test.json"),
            r#"{"replace":false,"values":["minecraft:b"]}"#,
        );
        write(
            &pack.join("data/custom/worldgen/noise_settings/custom.json"),
            r#"{"seed":4}"#,
        );
        write(
            &pack.join("data/custom/dimension_type/custom.json"),
            r#"{"min_y":0,"height":256}"#,
        );
        write(
            &pack.join("data/custom/dimension/custom.json"),
            r#"{"type":"custom:custom"}"#,
        );
        // Данные вне worldgen пак не накладывает.
        write(&pack.join("data/minecraft/recipe/unrelated.json"), "{}");

        let merged = merged_data_dir(&generated_dir, &root.join("world")).unwrap();
        let noise = fs::read_to_string(
            merged.join("data/minecraft/worldgen/noise_settings/overworld.json"),
        )
        .unwrap();
        assert_eq!(noise, r#"{"seed":2}"#);
        let tag: Value = serde_json::from_str(
            &fs::read_to_string(merged.join("data/minecraft/tags/worldgen/structure/test.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            tag["values"],
            serde_json::json!(["minecraft:a", "minecraft:b"])
        );
        assert_eq!(
            fs::read_to_string(merged.join("data/custom/worldgen/noise_settings/custom.json"))
                .unwrap(),
            r#"{"seed":4}"#
        );
        assert_eq!(
            fs::read_to_string(merged.join("data/custom/dimension_type/custom.json")).unwrap(),
            r#"{"min_y":0,"height":256}"#
        );
        assert_eq!(
            fs::read_to_string(merged.join("data/custom/dimension/custom.json")).unwrap(),
            r#"{"type":"custom:custom"}"#
        );
        assert!(!merged.join("data/minecraft/recipe/unrelated.json").exists());
        assert!(!merged.join("chunkwake-derived-v2/worldgen.v1.bin").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn filter_pack_hides_lower_priority_resources() {
        let root = temp("filter");
        let generated_dir = root.join("generated");
        generated(&generated_dir);
        // Эти файлы не подпадают под фильтр и должны остаться.
        write(
            &generated_dir.join("data/minecraft/worldgen/noise_settings/keep.json"),
            r#"{"seed":9}"#,
        );
        write(
            &generated_dir.join("data/minecraft/worldgen/noise_settings/removed.json"),
            r#"{"seed":8}"#,
        );
        write(
            &generated_dir.join("data/custom/worldgen/biome/hidden.json"),
            "{}",
        );
        let pack = root.join("world/datapacks/a-filter");
        write(
            &pack.join("pack.mcmeta"),
            r#"{"pack":{"pack_format":61},"filter":{"block":[
                {"namespace":"minecraft","path":"worldgen/noise_settings/overworld"},
                {"namespace":"minecraft","path":"worldgen/noise_settings/removed"},
                {"namespace":"custom"}
            ]}}"#,
        );
        // Пак выше приоритетом возвращает отфильтрованный ресурс.
        let provider = root.join("world/datapacks/b-provider");
        write(
            &provider.join("pack.mcmeta"),
            r#"{"pack":{"pack_format":61}}"#,
        );
        write(
            &provider.join("data/minecraft/worldgen/noise_settings/overworld.json"),
            r#"{"seed":3}"#,
        );
        let merged = merged_data_dir(&generated_dir, &root.join("world")).unwrap();
        assert_eq!(
            fs::read_to_string(
                merged.join("data/minecraft/worldgen/noise_settings/overworld.json")
            )
            .unwrap(),
            r#"{"seed":3}"#
        );
        assert!(
            !merged
                .join("data/minecraft/worldgen/noise_settings/removed.json")
                .exists()
        );
        assert!(
            merged
                .join("data/minecraft/worldgen/noise_settings/keep.json")
                .exists()
        );
        assert!(
            !merged
                .join("data/custom/worldgen/biome/hidden.json")
                .exists()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn zip_pack_overrides_worldgen() {
        let root = temp("zip");
        let generated_dir = root.join("generated");
        generated(&generated_dir);
        let world = root.join("world");
        fs::create_dir_all(world.join("datapacks")).unwrap();
        let zip_path = world.join("datapacks/pack.zip");
        let file = File::create(&zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        zip.start_file("pack.mcmeta", opts).unwrap();
        io::Write::write_all(&mut zip, br#"{"pack":{"pack_format":61}}"#).unwrap();
        zip.start_file(
            "data/minecraft/worldgen/noise_settings/overworld.json",
            opts,
        )
        .unwrap();
        io::Write::write_all(&mut zip, br#"{"seed":3}"#).unwrap();
        zip.finish().unwrap();

        let merged = merged_data_dir(&generated_dir, &world).unwrap();
        let noise = fs::read_to_string(
            merged.join("data/minecraft/worldgen/noise_settings/overworld.json"),
        )
        .unwrap();
        assert_eq!(noise, r#"{"seed":3}"#);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn functions_reach_the_merged_directory() {
        let generated_dir = temp("fn-gen");
        generated(&generated_dir);
        let world = temp("fn-world");
        for (name, value) in [("a", "r:one"), ("b", "r:two")] {
            let pack = world.join("datapacks").join(name);
            write(&pack.join("pack.mcmeta"), "{}");
            write(&pack.join("data/r/function/deep/one.mcfunction"), name);
            write(
                &pack.join("data/minecraft/tags/function/load.json"),
                &format!(r#"{{"values":["{value}"]}}"#),
            );
        }
        let merged = merged_data_dir(&generated_dir, &world).unwrap();
        let body = fs::read_to_string(merged.join("data/r/function/deep/one.mcfunction")).unwrap();
        assert_eq!(body, "b", "верхний пак перекрывает нижний");
        let tag =
            fs::read_to_string(merged.join("data/minecraft/tags/function/load.json")).unwrap();
        let tag: Value = serde_json::from_str(&tag).unwrap();
        assert_eq!(tag["values"], serde_json::json!(["r:one", "r:two"]));
        let _ = fs::remove_dir_all(&generated_dir);
        let _ = fs::remove_dir_all(&world);
    }

    #[test]
    fn zip_path_traversal_is_ignored() {
        let root = temp("slip");
        let generated_dir = root.join("generated");
        generated(&generated_dir);
        let world = root.join("world");
        fs::create_dir_all(world.join("datapacks")).unwrap();
        let file = File::create(world.join("datapacks/evil.zip")).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        zip.start_file("../escape/worldgen.json", opts).unwrap();
        io::Write::write_all(&mut zip, b"x").unwrap();
        zip.finish().unwrap();
        let merged = merged_data_dir(&generated_dir, &world).unwrap();
        assert!(!root.join("escape/worldgen.json").exists());
        assert!(
            !merged
                .join("data/minecraft/worldgen/escape/worldgen.json")
                .exists()
        );
        let _ = fs::remove_dir_all(root);
    }
}
