//! Параметры генерации мира: сид (`level-seed`), тип (`level-type`), слои плоского
//! мира (`generator-settings` или пресет) и их запись в `level.dat`, чтобы мир
//! при перезапуске оставался тем же.

use chunkwake_world::nbt::{self, Compound, Tag};
use serde_json::Value;
use std::path::Path;

/// Плоский мир: слои снизу вверх и биом (`FlatLevelGeneratorSettings`).
#[derive(Clone, Debug, PartialEq)]
pub struct Flat {
    pub layers: Vec<(String, usize)>,
    pub biome: String,
    /// `features` пресета: у `the_void` от него зависит стартовая платформа.
    pub features: bool,
}

impl Flat {
    /// Пресет `the_void` с включёнными фичами: платформа 33×33 на `minY + 3`.
    pub fn void_platform(&self) -> bool {
        self.features && is_void_biome(&self.biome)
    }
}

/// Шум оверворлда: имя `noise_settings` и, для `single_biome_surface`, один биом.
#[derive(Clone, Debug, PartialEq)]
pub struct Noise {
    /// `minecraft:overworld`, `minecraft:large_biomes` или `minecraft:amplified`.
    pub settings: String,
    /// `Some` — `minecraft:fixed`. `None` — `multi_noise` оверворлда.
    pub biome: Option<String>,
    /// Встроенный `multi_noise` из пресета или CSV параметров из `"biomes"`
    /// (датапак). `None` — `reports/biomes.csv`.
    pub biome_source: Option<String>,
    /// `dimensions.minecraft:overworld.type` из пресета; `None` — встроенный.
    pub dimension_type: Option<String>,
    /// Переопределения Ада и Края из `world_preset` (по ключу измерения).
    pub dimensions: std::collections::HashMap<String, DimensionOverride>,
}

/// Генератор измерения (`minecraft:noise`) из `world_preset`.
#[derive(Clone, Debug, PartialEq)]
pub struct DimensionOverride {
    pub dimension_type: Option<String>,
    pub settings: String,
    pub biome: Option<String>,
    pub biome_source: Option<String>,
}

impl Noise {
    pub fn overworld() -> Self {
        Self {
            settings: "minecraft:overworld".into(),
            biome: None,
            biome_source: None,
            dimension_type: None,
            dimensions: std::collections::HashMap::new(),
        }
    }
}

/// Плоские слои или шум (`level-type`).
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Flat(Flat),
    Noise(Noise),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub seed: i64,
    pub kind: Kind,
}

/// `WorldOptions.parseSeed`: число как есть, иначе `String.hashCode`; пусто — случайный.
pub fn parse_seed(text: &str) -> i64 {
    let t = text.trim();
    if t.is_empty() {
        return rand::random();
    }
    t.parse::<i64>().unwrap_or_else(|_| java_hash(t) as i64)
}

/// `String.hashCode` по UTF-16.
fn java_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

fn namespaced(name: &str) -> String {
    let name = name.trim();
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Путь ресурса внутри `data/`: без пустых сегментов, `.`/`..` и верхнего
/// регистра, иначе id пресета из `level-type`/`generator-settings`/датапака
/// читал бы JSON за пределами `data/`.
fn valid_resource_part(part: &str, slash: bool) -> bool {
    !part.is_empty()
        && part
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.ends_with('.'))
        && part.chars().all(|c| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || matches!(c, '_' | '-' | '.')
                || (slash && c == '/')
        })
}

fn valid_resource_id(id: &str) -> bool {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    valid_resource_part(ns, false) && valid_resource_part(path, true)
}

fn preset_key(level_type: &str) -> &str {
    level_type
        .trim()
        .strip_prefix("minecraft:")
        .unwrap_or(level_type.trim())
}

fn is_void_biome(name: &str) -> bool {
    name == "minecraft:the_void" || name == "the_void"
}

/// Слои из JSON `{"layers":[{"block","height"}],"biome"}` (как `generator-settings`).
fn flat_from_json(v: &Value) -> Result<Flat, String> {
    let layers = v["layers"]
        .as_array()
        .ok_or("generator-settings: no \"layers\" array")?
        .iter()
        .map(|l| {
            let block = l["block"]
                .as_str()
                .ok_or("generator-settings: layer without \"block\"")?;
            let block = if block.contains(':') {
                block.to_owned()
            } else {
                format!("minecraft:{block}")
            };
            let height = l["height"].as_u64().unwrap_or(1) as usize;
            Ok((block, height))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Flat {
        layers,
        biome: v["biome"].as_str().unwrap_or("minecraft:plains").to_owned(),
        features: v["features"].as_bool().unwrap_or(false),
    })
}

/// Пресет `worldgen/flat_level_generator_preset/<имя>.json`.
fn preset(data_dir: &Path, name: &str) -> Result<Flat, String> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if !valid_resource_part(name, true) {
        return Err(format!("flat preset {name}: invalid id"));
    }
    let path = data_dir.join(format!(
        "data/minecraft/worldgen/flat_level_generator_preset/{name}.json"
    ));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("flat preset {name}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("flat preset {name}: {e}"))?;
    flat_from_json(&v["settings"])
}

/// Слои по `generator-settings`: JSON, имя пресета или `classic_flat`.
pub fn flat_settings(data_dir: &Path, settings: &str) -> Result<Flat, String> {
    let s = settings.trim();
    if s.starts_with('{') {
        let v: Value = serde_json::from_str(s).map_err(|e| format!("generator-settings: {e}"))?;
        flat_from_json(&v)
    } else if s.is_empty() {
        preset(data_dir, "classic_flat")
    } else {
        preset(data_dir, s)
    }
}

/// `{"biome":"minecraft:desert"}` в `generator-settings` одиночного биома.
fn biome_override(settings: &str) -> Result<Option<String>, String> {
    let s = settings.trim();
    if !s.starts_with('{') {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(s).map_err(|e| format!("generator-settings: {e}"))?;
    Ok(v["biome"].as_str().map(namespaced))
}

/// Одно измерение `world_preset` с генератором `minecraft:noise`.
fn dimension_override(dimension: &Value, name: &str) -> Result<DimensionOverride, String> {
    let dimension_type = dimension["type"]
        .as_str()
        .filter(|kind| *kind != name)
        .map(namespaced);
    let generator = &dimension["generator"];
    let typ = generator["type"].as_str().unwrap_or("");
    if typ != "minecraft:noise" {
        return Err(format!(
            "world preset {name}: generator is {typ}, not minecraft:noise"
        ));
    }
    let settings = generator["settings"]
        .as_str()
        .map(namespaced)
        .ok_or_else(|| format!("world preset {name}: inline noise settings are not supported"))?;
    let source = &generator["biome_source"];
    let mut biome_source = None;
    let biome = match source["type"].as_str().unwrap_or("") {
        "minecraft:multi_noise" => {
            if let Some(list) = source["biomes"].as_array() {
                biome_source = Some(biome_points_csv(list)?);
            }
            None
        }
        "minecraft:fixed" => Some(namespaced(
            source["biome"].as_str().unwrap_or("minecraft:plains"),
        )),
        // Встроенные источники Ада и Края: генератор узнаёт их по настройкам.
        "minecraft:the_end" | "minecraft:nether" => None,
        other => {
            return Err(format!(
                "world preset {name}: biome source {other} is not supported"
            ));
        }
    };
    Ok(DimensionOverride {
        dimension_type,
        settings,
        biome,
        biome_source,
    })
}

/// NBT измерения из `level.dat` → переопределение для `build_dimension`.
fn dimension_from_nbt(dimension: &Compound, name: &str) -> Result<DimensionOverride, String> {
    let dimension_type = match dimension.get("type") {
        Some(Tag::String(t)) if t != name => Some(t.clone()),
        _ => None,
    };
    let Some(Tag::Compound(generator)) = dimension.get("generator") else {
        return Err(format!("level.dat {name}: no generator"));
    };
    if !matches!(generator.get("type"), Some(Tag::String(t)) if t == "minecraft:noise") {
        return Err(format!("level.dat {name}: generator is not noise"));
    }
    let settings = match generator.get("settings") {
        Some(Tag::String(s)) => namespaced(s),
        _ => return Err(format!("level.dat {name}: no settings")),
    };
    let mut biome = None;
    let mut biome_source = None;
    if let Some(Tag::Compound(source)) = generator.get("biome_source") {
        match source.get("type") {
            Some(Tag::String(t)) if t == "minecraft:fixed" => {
                biome = source.get("biome").and_then(Tag::as_str).map(str::to_owned);
            }
            Some(Tag::String(t)) if t == "minecraft:multi_noise" => {
                if let Some(Tag::List(list)) = source.get("biomes") {
                    biome_source = biome_csv_from_nbt(list).ok();
                }
            }
            _ => {}
        }
    }
    Ok(DimensionOverride {
        dimension_type,
        settings,
        biome,
        biome_source,
    })
}

fn is_default_dimension(name: &str, over: &DimensionOverride) -> bool {
    over.dimension_type.is_none()
        && over.biome.is_none()
        && over.biome_source.is_none()
        && over.settings
            == match name {
                "minecraft:the_nether" => "minecraft:nether",
                _ => "minecraft:end",
            }
}

/// Оверворлд пресета `worldgen/world_preset/<ns>/<имя>.json`.
fn noise_preset(data_dir: &Path, preset: &str, generator_settings: &str) -> Result<Noise, String> {
    let name = namespaced(preset);
    if !valid_resource_id(&name) {
        return Err(format!("world preset {name}: invalid id"));
    }
    let (ns, path) = name.split_once(':').unwrap_or(("minecraft", &name));
    let file = data_dir
        .join("data")
        .join(ns)
        .join("worldgen/world_preset")
        .join(format!("{path}.json"));
    let text = std::fs::read_to_string(&file).map_err(|e| format!("world preset {name}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("world preset {name}: {e}"))?;
    let dimension = &v["dimensions"]["minecraft:overworld"];
    let dimension_type = dimension["type"]
        .as_str()
        .filter(|kind| *kind != "minecraft:overworld")
        .map(namespaced);
    let generator = &dimension["generator"];
    let typ = generator["type"].as_str().unwrap_or("");
    if typ != "minecraft:noise" {
        return Err(format!(
            "world preset {name}: overworld generator is {typ}, not minecraft:noise"
        ));
    }
    let settings = match &generator["settings"] {
        Value::String(s) => namespaced(s),
        _ => {
            return Err(format!(
                "world preset {name}: inline noise settings are not supported"
            ));
        }
    };
    let source = &generator["biome_source"];
    let mut biome_source = None;
    let mut biome = match source["type"].as_str().unwrap_or("") {
        "minecraft:multi_noise" => {
            // `MultiNoiseBiomeSource.DIRECT_CODEC`: список точек прямо в пресете.
            if let Some(list) = source["biomes"].as_array() {
                biome_source = Some(biome_points_csv(list)?);
            }
            None
        }
        "minecraft:fixed" => Some(namespaced(
            source["biome"].as_str().unwrap_or("minecraft:plains"),
        )),
        // Встроенные источники Ада и Края: генератор узнаёт их по настройкам.
        "minecraft:the_end" | "minecraft:nether" => None,
        other => {
            return Err(format!(
                "world preset {name}: biome source {other} is not supported"
            ));
        }
    };
    // Ванильный выделенный сервер биом не выбирает и оставляет plains из пресета.
    // JSON с полем `biome` — то, что клиент пишет в `level.dat` при настройке.
    if biome.is_some()
        && let Some(over) = biome_override(generator_settings)?
    {
        biome = Some(over);
    }
    let mut dimensions = std::collections::HashMap::new();
    for key in ["minecraft:the_nether", "minecraft:the_end"] {
        if let Some(value) = v["dimensions"].get(key) {
            let over = dimension_override(value, key)?;
            if !is_default_dimension(key, &over) {
                dimensions.insert(key.to_owned(), over);
            }
        }
    }
    Ok(Noise {
        settings,
        biome,
        biome_source,
        dimension_type,
        dimensions,
    })
}

/// `multi_noise.biomes` → CSV в формате `reports/biomes.csv`:
/// `имя,мин,макс × 6,offset` в квантованных координатах.
fn biome_points_csv(list: &[Value]) -> Result<String, String> {
    if list.is_empty() {
        return Err("world preset: empty multi_noise biome list".into());
    }
    let mut out = String::new();
    for point in list {
        let name = namespaced(
            point["biome"]
                .as_str()
                .ok_or("world preset: biome point without biome")?,
        );
        let params = &point["parameters"];
        out.push_str(&name);
        for axis in [
            "temperature",
            "humidity",
            "continentalness",
            "erosion",
            "depth",
            "weirdness",
        ] {
            let param = &params[axis];
            let (min, max) = match param {
                Value::Number(n) => (n.as_f64(), n.as_f64()),
                Value::Array(a) if a.len() >= 2 => (a[0].as_f64(), a[1].as_f64()),
                Value::Object(o) => (
                    o.get("min_inclusive").and_then(Value::as_f64),
                    o.get("max_inclusive").and_then(Value::as_f64),
                ),
                _ => (None, None),
            };
            let (min, max) = match (min, max) {
                (Some(a), Some(b)) => (a, b),
                _ => {
                    return Err(format!("world preset: biome {name}: bad parameter {axis}"));
                }
            };
            out.push(',');
            out.push_str(&chunkwake_worldgen::biome::quantize(min as f32).to_string());
            out.push(',');
            out.push_str(&chunkwake_worldgen::biome::quantize(max as f32).to_string());
        }
        out.push_str(",0\n");
    }
    Ok(out)
}

/// CSV параметров → NBT-список `multi_noise.biomes` для `level.dat`.
fn biome_list_from_csv(csv: &str) -> Result<Tag, String> {
    let mut list = Vec::new();
    for (line_no, line) in csv.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut fields = line.split(',');
        let name = fields.next().unwrap_or_default().to_owned();
        let mut parameters = Compound::new();
        for axis in chunkwake_worldgen::biome::AXES {
            let number = |v: Option<&str>| -> Result<i64, String> {
                v.and_then(|v| v.trim().parse().ok()).ok_or_else(|| {
                    format!("world preset: {}: bad number on line {}", name, line_no + 1)
                })
            };
            let min = number(fields.next())?;
            let max = number(fields.next())?;
            parameters.insert(
                axis.to_owned(),
                Tag::List(vec![
                    Tag::Float(min as f32 / 10000.0),
                    Tag::Float(max as f32 / 10000.0),
                ]),
            );
        }
        let offset = fields
            .next()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0);
        parameters.insert("offset".into(), Tag::Float(offset as f32 / 10000.0));
        list.push(Tag::Compound(Compound::from([
            ("biome".into(), Tag::String(name)),
            ("parameters".into(), Tag::Compound(parameters)),
        ])));
    }
    if list.is_empty() {
        return Err("world preset: empty biome list".into());
    }
    Ok(Tag::List(list))
}

/// NBT-список `multi_noise.biomes` → CSV параметров.
fn biome_csv_from_nbt(list: &[Tag]) -> Result<String, String> {
    let mut out = String::new();
    for point in list {
        let Tag::Compound(point) = point else {
            continue;
        };
        let Some(Tag::String(name)) = point.get("biome") else {
            continue;
        };
        let Some(Tag::Compound(parameters)) = point.get("parameters") else {
            continue;
        };
        out.push_str(name);
        for axis in chunkwake_worldgen::biome::AXES {
            let Some(value) = parameters.get(axis) else {
                return Err(format!("world preset: {name}: no parameter {axis}"));
            };
            let (min, max) = match value {
                Tag::List(range) if range.len() >= 2 => (
                    tag_number(&range[0])
                        .ok_or_else(|| format!("world preset: {name}: bad {axis}"))?,
                    tag_number(&range[1])
                        .ok_or_else(|| format!("world preset: {name}: bad {axis}"))?,
                ),
                other => {
                    let v = tag_number(other)
                        .ok_or_else(|| format!("world preset: {name}: bad {axis}"))?;
                    (v, v)
                }
            };
            out.push(',');
            out.push_str(&chunkwake_worldgen::biome::quantize(min as f32).to_string());
            out.push(',');
            out.push_str(&chunkwake_worldgen::biome::quantize(max as f32).to_string());
        }
        let offset = parameters.get("offset").and_then(tag_number).unwrap_or(0.0);
        out.push(',');
        out.push_str(&chunkwake_worldgen::biome::quantize(offset as f32).to_string());
        out.push('\n');
    }
    if out.is_empty() {
        return Err("world preset: no biome points".into());
    }
    Ok(out)
}

fn tag_number(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Byte(v) => Some(*v as f64),
        Tag::Short(v) => Some(*v as f64),
        Tag::Int(v) => Some(*v as f64),
        Tag::Long(v) => Some(*v as f64),
        Tag::Float(v) => Some(*v as f64),
        Tag::Double(v) => Some(*v),
        _ => None,
    }
}

/// Тип из настроек: плоские слои или шум пресета.
fn resolve_kind(data_dir: &Path, level_type: &str, settings: &str) -> Result<Kind, String> {
    let kind = preset_key(level_type);
    match kind {
        "" | "flat" => Ok(Kind::Flat(flat_settings(data_dir, settings)?)),
        "normal" | "large_biomes" | "amplified" | "single_biome_surface" => {
            Ok(Kind::Noise(noise_preset(data_dir, kind, settings)?))
        }
        // Пресет из датапака: `level-type=<ns>:<world_preset>`.
        _ if level_type.trim().contains(':') => Ok(Kind::Noise(noise_preset(
            data_dir,
            level_type.trim(),
            settings,
        )?)),
        _ => Err(format!(
            "level-type={level_type}: use minecraft:flat, minecraft:normal, minecraft:large_biomes, minecraft:amplified, minecraft:single_biome_surface or a datapack world preset <namespace>:<name>"
        )),
    }
}

fn flag(tag: Option<&Tag>) -> bool {
    match tag {
        Some(Tag::Byte(b)) => *b != 0,
        Some(Tag::Int(b)) => *b != 0,
        _ => false,
    }
}

/// `level.dat` → сид и тип (`Data.WorldGenSettings`); чужой генератор — `None`.
fn read_level(root: &Compound) -> Option<(i64, Option<Kind>)> {
    let Some(Tag::Compound(data)) = root.get("Data") else {
        return None;
    };
    let Some(Tag::Compound(gen_settings)) = data.get("WorldGenSettings") else {
        return None;
    };
    let Some(Tag::Long(seed)) = gen_settings.get("seed") else {
        return None;
    };
    let generator = (|| {
        let Some(Tag::Compound(dims)) = gen_settings.get("dimensions") else {
            return None;
        };
        let Some(Tag::Compound(ow)) = dims.get("minecraft:overworld") else {
            return None;
        };
        let Some(Tag::Compound(g)) = ow.get("generator") else {
            return None;
        };
        match g.get("type") {
            Some(Tag::String(t)) if t == "minecraft:noise" => {
                // Старый файл без `biome_source` — мультишум оверворлда.
                let mut noise = Noise::overworld();
                if let Some(Tag::String(s)) = g.get("settings") {
                    noise.settings = s.clone();
                }
                if let Some(Tag::String(t)) = ow.get("type")
                    && t != "minecraft:overworld"
                {
                    noise.dimension_type = Some(t.clone());
                }
                if let Some(Tag::Compound(src)) = g.get("biome_source") {
                    if let Some(Tag::List(list)) = src.get("biomes")
                        && let Ok(csv) = biome_csv_from_nbt(list)
                    {
                        noise.biome_source = Some(csv);
                    }
                    noise.biome = match src.get("type") {
                        Some(Tag::String(t)) if t == "minecraft:fixed" => match src.get("biome") {
                            Some(Tag::String(b)) => Some(b.clone()),
                            _ => Some("minecraft:plains".into()),
                        },
                        _ => None,
                    };
                }
                for key in ["minecraft:the_nether", "minecraft:the_end"] {
                    if let Some(Tag::Compound(dim)) = dims.get(key)
                        && let Ok(over) = dimension_from_nbt(dim, key)
                        && !is_default_dimension(key, &over)
                    {
                        noise.dimensions.insert(key.to_owned(), over);
                    }
                }
                return Some(Kind::Noise(noise));
            }
            Some(Tag::String(t)) if t == "minecraft:flat" => {}
            _ => return None,
        }
        let Some(Tag::Compound(st)) = g.get("settings") else {
            return None;
        };
        let Some(Tag::List(list)) = st.get("layers") else {
            return None;
        };
        let layers = list
            .iter()
            .filter_map(|l| {
                let Tag::Compound(l) = l else { return None };
                let Some(Tag::String(b)) = l.get("block") else {
                    return None;
                };
                let h = match l.get("height") {
                    Some(Tag::Int(h)) => *h as usize,
                    _ => 1,
                };
                Some((b.clone(), h))
            })
            .collect();
        let biome = match st.get("biome") {
            Some(Tag::String(b)) => b.clone(),
            _ => "minecraft:plains".into(),
        };
        Some(Kind::Flat(Flat {
            layers,
            biome,
            features: flag(st.get("features")),
        }))
    })();
    Some((*seed, generator))
}

fn level_nbt(level: &Level, data_version: i32, name: &str) -> Result<Compound, String> {
    let s = |v: &str| Tag::String(v.to_owned());
    let generator = match &level.kind {
        Kind::Noise(noise) => {
            let biome_source = if let Some(csv) = &noise.biome_source {
                Compound::from([
                    ("type".into(), s("minecraft:multi_noise")),
                    ("biomes".into(), biome_list_from_csv(csv)?),
                ])
            } else {
                match &noise.biome {
                    None => Compound::from([
                        ("type".into(), s("minecraft:multi_noise")),
                        ("preset".into(), s("minecraft:overworld")),
                    ]),
                    Some(biome) => Compound::from([
                        ("type".into(), s("minecraft:fixed")),
                        ("biome".into(), s(biome)),
                    ]),
                }
            };
            Compound::from([
                ("type".into(), s("minecraft:noise")),
                ("settings".into(), s(&noise.settings)),
                ("biome_source".into(), Tag::Compound(biome_source)),
            ])
        }
        Kind::Flat(flat) => {
            let layers = flat
                .layers
                .iter()
                .map(|(b, h)| {
                    Tag::Compound(Compound::from([
                        ("block".into(), s(b)),
                        ("height".into(), Tag::Int(*h as i32)),
                    ]))
                })
                .collect();
            Compound::from([
                ("type".into(), s("minecraft:flat")),
                (
                    "settings".into(),
                    Tag::Compound(Compound::from([
                        ("layers".into(), Tag::List(layers)),
                        ("biome".into(), s(&flat.biome)),
                        ("features".into(), Tag::Byte(i8::from(flat.features))),
                        ("lakes".into(), Tag::Byte(0)),
                    ])),
                ),
            ])
        }
    };
    let overworld_type = match &level.kind {
        Kind::Noise(noise) => noise
            .dimension_type
            .as_deref()
            .unwrap_or("minecraft:overworld"),
        Kind::Flat(_) => "minecraft:overworld",
    };
    let overworld = Compound::from([
        ("type".into(), s(overworld_type)),
        ("generator".into(), Tag::Compound(generator)),
    ]);
    let (nether_over, end_over) = match &level.kind {
        Kind::Noise(noise) => (
            noise.dimensions.get("minecraft:the_nether"),
            noise.dimensions.get("minecraft:the_end"),
        ),
        Kind::Flat(_) => (None, None),
    };
    // Ад и Край: в каждом `world_preset` ванили, плоский мир тоже.
    let mut dimensions = Compound::from([("minecraft:overworld".into(), Tag::Compound(overworld))]);
    dimensions.insert(
        "minecraft:the_nether".into(),
        Tag::Compound(nether_dimension_with(nether_over)?),
    );
    dimensions.insert(
        "minecraft:the_end".into(),
        Tag::Compound(end_dimension_with(end_over)?),
    );
    let gen_settings = Compound::from([
        ("seed".into(), Tag::Long(level.seed)),
        ("generate_features".into(), Tag::Byte(1)),
        ("bonus_chest".into(), Tag::Byte(0)),
        ("dimensions".into(), Tag::Compound(dimensions)),
    ]);
    let data = Compound::from([
        ("DataVersion".into(), Tag::Int(data_version)),
        ("LevelName".into(), s(name)),
        ("version".into(), Tag::Int(19133)),
        ("WorldGenSettings".into(), Tag::Compound(gen_settings)),
    ]);
    Ok(Compound::from([("Data".into(), Tag::Compound(data))]))
}

/// Дописывает в `level.dat` измерения, которых там ещё нет: Ад и Край есть
/// в каждом пресете ванили, плоский мир не исключение.
///
/// Остальные поля файла не меняются: мир мог быть создан другой сборкой,
/// и перезапись `WorldGenSettings` затёрла бы его настройки.
fn add_missing_dimensions(
    path: &Path,
    root: &Compound,
    _kind: &Kind,
    data_version: i32,
) -> Result<(), String> {
    let Some(Tag::Compound(data)) = root.get("Data").cloned() else {
        return Ok(());
    };
    let Some(Tag::Compound(mut world_gen)) = data.get("WorldGenSettings").cloned() else {
        return Ok(());
    };
    let Some(Tag::Compound(mut dimensions)) = world_gen.get("dimensions").cloned() else {
        return Ok(());
    };
    let mut added = Vec::new();
    for (key, dim) in [
        ("minecraft:the_nether", nether_dimension as fn() -> Compound),
        ("minecraft:the_end", end_dimension),
    ] {
        if !dimensions.contains_key(key) {
            dimensions.insert(key.into(), Tag::Compound(dim()));
            added.push(key);
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    world_gen.insert("dimensions".into(), Tag::Compound(dimensions));
    let mut data = data;
    data.insert("WorldGenSettings".into(), Tag::Compound(world_gen));
    let mut root = root.clone();
    root.insert("Data".into(), Tag::Compound(data));
    // `DataVersion` оставляем как есть: файл принадлежит другой версии.
    let _ = data_version;
    nbt::write_gzip_file(path, &root)?;
    tracing::info!("level.dat: дописаны измерения {}", added.join(", "));
    Ok(())
}

/// Одно измерение `level.dat`; `over` — настройки из `world_preset`.
fn dimension_compound(
    dimension: &str,
    default_settings: &str,
    default_source: Compound,
    over: Option<&DimensionOverride>,
) -> Result<Compound, String> {
    let s = |v: &str| Tag::String(v.to_owned());
    let settings = over.map_or(default_settings, |o| o.settings.as_str());
    let source = match over {
        Some(o) if o.biome_source.is_some() => Compound::from([
            ("type".into(), s("minecraft:multi_noise")),
            (
                "biomes".into(),
                biome_list_from_csv(o.biome_source.as_deref().unwrap_or_default())?,
            ),
        ]),
        Some(o) if o.biome.is_some() => Compound::from([
            ("type".into(), s("minecraft:fixed")),
            (
                "biome".into(),
                s(o.biome.as_deref().unwrap_or("minecraft:plains")),
            ),
        ]),
        _ => default_source,
    };
    let dimension_type = over
        .and_then(|o| o.dimension_type.as_deref())
        .unwrap_or(dimension);
    Ok(Compound::from([
        ("type".into(), s(dimension_type)),
        (
            "generator".into(),
            Tag::Compound(Compound::from([
                ("type".into(), s("minecraft:noise")),
                ("settings".into(), s(settings)),
                ("biome_source".into(), Tag::Compound(source)),
            ])),
        ),
    ]))
}

fn nether_dimension_with(over: Option<&DimensionOverride>) -> Result<Compound, String> {
    dimension_compound(
        "minecraft:the_nether",
        "minecraft:nether",
        Compound::from([
            ("type".into(), Tag::String("minecraft:multi_noise".into())),
            ("preset".into(), Tag::String("minecraft:nether".into())),
        ]),
        over,
    )
}

fn end_dimension_with(over: Option<&DimensionOverride>) -> Result<Compound, String> {
    dimension_compound(
        "minecraft:the_end",
        "minecraft:end",
        Compound::from([("type".into(), Tag::String("minecraft:the_end".into()))]),
        over,
    )
}

/// Генератор Края для `level.dat`: `biome_source` `minecraft:the_end`.
fn end_dimension() -> Compound {
    let s = |v: &str| Tag::String(v.to_owned());
    Compound::from([
        ("type".into(), s("minecraft:the_end")),
        (
            "generator".into(),
            Tag::Compound(Compound::from([
                ("type".into(), s("minecraft:noise")),
                ("settings".into(), s("minecraft:end")),
                (
                    "biome_source".into(),
                    Tag::Compound(Compound::from([("type".into(), s("minecraft:the_end"))])),
                ),
            ])),
        ),
    ])
}

/// Генератор Нижнего мира для `level.dat`.
fn nether_dimension() -> Compound {
    let s = |v: &str| Tag::String(v.to_owned());
    Compound::from([
        ("type".into(), s("minecraft:the_nether")),
        (
            "generator".into(),
            Tag::Compound(Compound::from([
                ("type".into(), s("minecraft:noise")),
                ("settings".into(), s("minecraft:nether")),
                (
                    "biome_source".into(),
                    Tag::Compound(Compound::from([
                        ("type".into(), s("minecraft:multi_noise")),
                        ("preset".into(), s("minecraft:nether")),
                    ])),
                ),
            ])),
        ),
    ])
}

/// Сид и слои: из `level.dat`, если мир уже есть; иначе из настроек — и записать.
pub fn load_or_create(
    world_dir: &Path,
    data_dir: &Path,
    seed: &str,
    level_type: &str,
    settings: &str,
    data_version: i32,
) -> Result<Level, String> {
    let path = world_dir.join("level.dat");
    let fresh = || resolve_kind(data_dir, level_type, settings);
    if let Some(root) = nbt::read_gzip_file(&path)? {
        if let Some((seed, kind)) = read_level(&root) {
            let kind = match kind {
                Some(k) => k,
                None => fresh()?,
            };
            // Мир, созданный до появления Нижнего мира, своего измерения не
            // имеет: дописываем его, не трогая остальной `level.dat`.
            let _ = add_missing_dimensions(&path, &root, &kind, data_version);
            return Ok(Level { seed, kind });
        }
        tracing::warn!(
            "{}: no WorldGenSettings, keeping the file and using server.properties",
            path.display()
        );
        return Ok(Level {
            seed: parse_seed(seed),
            kind: fresh()?,
        });
    }
    let level = Level {
        seed: parse_seed(seed),
        kind: fresh()?,
    };
    std::fs::create_dir_all(world_dir)
        .map_err(|e| format!("create {}: {e}", world_dir.display()))?;
    let name = world_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("world");
    nbt::write_gzip_file(&path, &level_nbt(&level, data_version, name)?)?;
    Ok(level)
}

/// Генератор измерения из `data/<ns>/dimension/<name>.json`.
#[derive(Clone, Debug, PartialEq)]
pub enum CustomGenerator {
    /// `minecraft:noise`: имя `noise_settings`, необязательные inline-биомы
    /// (`multi_noise`) или один фиксированный биом.
    Noise {
        settings: String,
        biome_source: Option<String>,
        biome: Option<String>,
    },
    /// `minecraft:flat`: слои и биом из `generator.settings`.
    Flat(Flat),
}

/// Измерение, объявленное датапаком.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomDimension {
    pub key: String,
    pub dimension_type: String,
    pub generator: CustomGenerator,
}

fn parse_custom_dimension(key: &str, v: &Value) -> Result<CustomDimension, String> {
    let dimension_type = v["type"]
        .as_str()
        .map(namespaced)
        .unwrap_or_else(|| "minecraft:overworld".to_owned());
    let generator = &v["generator"];
    let kind = generator["type"].as_str().unwrap_or("");
    let generator = match kind {
        "minecraft:noise" => {
            let Value::String(settings) = &generator["settings"] else {
                return Err(format!(
                    "dimension {key}: inline noise settings are not supported"
                ));
            };
            let settings = namespaced(settings);
            let source = &generator["biome_source"];
            let mut biome_source = None;
            let mut biome = None;
            match source["type"].as_str().unwrap_or("") {
                "minecraft:fixed" => {
                    biome = Some(namespaced(
                        source["biome"].as_str().unwrap_or("minecraft:plains"),
                    ));
                }
                "minecraft:multi_noise" => {
                    if let Some(list) = source["biomes"].as_array() {
                        biome_source = Some(biome_points_csv(list)?);
                    }
                }
                "minecraft:the_end" | "minecraft:nether" | "" => {}
                other => {
                    return Err(format!(
                        "dimension {key}: biome source {other} is not supported"
                    ));
                }
            }
            CustomGenerator::Noise {
                settings,
                biome_source,
                biome,
            }
        }
        "minecraft:flat" => {
            let flat = flat_from_json(&generator["settings"])
                .map_err(|e| format!("dimension {key}: {e}"))?;
            CustomGenerator::Flat(flat)
        }
        other => {
            return Err(format!(
                "dimension {key}: generator is {other}, not minecraft:noise or minecraft:flat"
            ));
        }
    };
    Ok(CustomDimension {
        key: key.to_owned(),
        dimension_type,
        generator,
    })
}

/// Оверворлд пресета типа мира (`WorldCreator.type`), если датапак его
/// поменял: своё измерение, свой генератор или другие настройки. Второе поле —
/// `generator.settings` плоского мира как есть.
pub fn changed_type_preset(
    data_dir: &Path,
    preset: &str,
) -> Result<Option<(CustomDimension, String)>, String> {
    let file = data_dir
        .join("data/minecraft/worldgen/world_preset")
        .join(format!("{preset}.json"));
    let Ok(text) = std::fs::read_to_string(&file) else {
        return Ok(None);
    };
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("world preset {preset}: {e}"))?;
    let key = "minecraft:overworld";
    let overworld = &v["dimensions"][key];
    let dimension = parse_custom_dimension(key, overworld)
        .map_err(|e| format!("world preset {preset}: {e}"))?;
    let expected = if preset == "normal" {
        "minecraft:overworld".to_owned()
    } else {
        format!("minecraft:{preset}")
    };
    let vanilla = match &dimension.generator {
        CustomGenerator::Noise {
            settings,
            biome_source,
            biome,
        } => *settings == expected && biome_source.is_none() && biome.is_none(),
        CustomGenerator::Flat(_) => preset == "flat",
    };
    if vanilla && dimension.dimension_type == key {
        return Ok(None);
    }
    Ok(Some((
        dimension,
        overworld["generator"]["settings"].to_string(),
    )))
}

fn collect_dimension_files(dir: &Path, prefix: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            collect_dimension_files(&path, &format!("{prefix}{name}/"), out);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            let stem = name.strip_suffix(".json").unwrap_or(&name);
            out.push((format!("{prefix}{stem}"), path));
        }
    }
}

/// Все измерения из `data/<ns>/dimension/**/*.json` (кроме трёх встроенных),
/// в порядке ключей. Битые или неподдерживаемые описания пропускаются с
/// предупреждением, как в ванили при неверном кодеке.
pub fn custom_dimensions(data_dir: &Path) -> Vec<CustomDimension> {
    let root = data_dir.join("data");
    let Ok(namespaces) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for ns in namespaces.flatten() {
        if !ns.path().is_dir() {
            continue;
        }
        let ns_name = ns.file_name().to_string_lossy().into_owned();
        let dir = ns.path().join("dimension");
        let mut local = Vec::new();
        collect_dimension_files(&dir, "", &mut local);
        for (path, file) in local {
            let key = format!("{ns_name}:{path}");
            if matches!(
                key.as_str(),
                "minecraft:overworld" | "minecraft:the_nether" | "minecraft:the_end"
            ) {
                continue;
            }
            files.push((key, file));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (key, file) in files {
        let parsed = std::fs::read_to_string(&file)
            .map_err(|e| format!("dimension {key}: {e}"))
            .and_then(|text| {
                serde_json::from_str::<Value>(&text).map_err(|e| format!("dimension {key}: {e}"))
            })
            .and_then(|value| parse_custom_dimension(&key, &value));
        match parsed {
            Ok(dim) => out.push(dim),
            Err(error) => tracing::warn!("{error}; измерение пропущено"),
        }
    }
    out
}

/// Блок, жидкость и запасной биом измерения из `noise_settings`: блок — тот,
/// которым безусловно кончаются правила материалов, жидкость —
/// `default_fluid`, запасной биом — `nether_wastes`/`the_end` для Ада и Края,
/// иначе `plains`.
pub fn noise_defaults(data_dir: &Path, settings: &str) -> (String, String, String) {
    let name = namespaced(settings);
    if !valid_resource_id(&name) {
        return (
            "minecraft:stone".into(),
            "minecraft:water".into(),
            "minecraft:plains".into(),
        );
    }
    let (ns, path) = name.split_once(':').unwrap_or(("minecraft", &name));
    let file = data_dir
        .join("data")
        .join(ns)
        .join("worldgen/noise_settings")
        .join(format!("{path}.json"));
    let value = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    let block = |key: &str, fallback: &str| {
        value[key]
            .as_str()
            .map(namespaced)
            .or_else(|| {
                value[key]
                    .get("Name")
                    .and_then(Value::as_str)
                    .map(namespaced)
            })
            .unwrap_or_else(|| fallback.to_owned())
    };
    let rule = |name: &str| {
        let name = namespaced(name);
        let (ns, path) = name.split_once(':')?;
        if !valid_resource_id(&name) {
            return None;
        }
        let dir = data_dir
            .join("data")
            .join(ns)
            .join("worldgen/material_rule");
        let text = std::fs::read_to_string(dir.join(format!("{path}.json"))).ok()?;
        serde_json::from_str::<Value>(&text).ok()
    };
    let default_block = chunkwake_worldgen::default_block(&value["material_rule"], &rule)
        .map_or_else(|| "minecraft:stone".into(), |name| namespaced(&name));
    let default_fluid = block("default_fluid", "minecraft:water");
    let fallback_biome = match path.strip_prefix("minecraft:").unwrap_or(path) {
        "nether" | "the_nether" | "nether_like" => "minecraft:nether_wastes",
        "end" | "the_end" => "minecraft:the_end",
        _ => "minecraft:plains",
    };
    (default_block, default_fluid, fallback_biome.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_match_java() {
        assert_eq!(parse_seed("12345"), 12345);
        assert_eq!(parse_seed("-7"), -7);
        // "hello".hashCode() == 99162322
        assert_eq!(parse_seed("hello"), 99162322);
        assert_eq!(
            java_hash("Chunkwake"),
            "Chunkwake"
                .chars()
                .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
        );
    }

    /// Пресет типа мира из датапака: ванильный не выделяется, правленый отдаёт
    /// своё измерение и настройки плоского генератора.
    #[test]
    fn a_pack_may_change_a_world_type() {
        let root = std::env::temp_dir().join(format!("chunkwake-preset-{}", std::process::id()));
        let dir = root.join("data/minecraft/worldgen/world_preset");
        std::fs::create_dir_all(&dir).unwrap();
        let write = |dimension: &str, generator: &str| {
            let text = format!(
                r#"{{"dimensions":{{"minecraft:overworld":{{"type":"{dimension}","generator":{generator}}}}}}}"#
            );
            std::fs::write(dir.join("large_biomes.json"), text).unwrap();
            changed_type_preset(&root, "large_biomes").unwrap()
        };
        let noise = r#"{"type":"minecraft:noise","settings":"minecraft:large_biomes","biome_source":{"type":"minecraft:multi_noise","preset":"minecraft:overworld"}}"#;
        assert!(write("minecraft:overworld", noise).is_none());
        let (deep, _) = write("test:deep", noise).unwrap();
        assert_eq!(deep.dimension_type, "test:deep");
        let flat = r#"{"type":"minecraft:flat","settings":{"biome":"minecraft:plains","layers":[{"block":"minecraft:air","height":1}]}}"#;
        let (deep, settings) = write("test:deep", flat).unwrap();
        assert!(matches!(deep.generator, CustomGenerator::Flat(_)));
        assert!(settings.contains("minecraft:air"), "{settings}");
        assert!(changed_type_preset(&root, "amplified").unwrap().is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn preset_ids_reject_traversal() {
        let root = Path::new("data-root");
        for bad in [
            "../escape",
            "minecraft:../../escape",
            "custom:../escape",
            "custom:a//b",
            "custom:Upper",
            "custom:pack.",
            "custom:a\\b",
            "/abs",
        ] {
            assert!(flat_settings(root, bad).is_err(), "{bad:?}");
            assert!(noise_preset(root, bad, "").is_err(), "{bad:?}");
            let defaults = noise_defaults(root, bad);
            assert_eq!(defaults.0, "minecraft:stone", "{bad:?}");
        }
    }

    #[test]
    fn json_layers() {
        let v: Value = serde_json::from_str(r#"{"layers":[{"block":"bedrock","height":1},{"block":"minecraft:stone","height":3}],"biome":"minecraft:desert","features":true}"#).unwrap();
        let f = flat_from_json(&v).unwrap();
        assert_eq!(
            f.layers,
            vec![
                ("minecraft:bedrock".into(), 1),
                ("minecraft:stone".into(), 3)
            ]
        );
        assert_eq!(f.biome, "minecraft:desert");
        assert!(f.features);
    }

    #[test]
    fn level_dat_roundtrip() {
        let level = Level {
            seed: -42,
            kind: Kind::Flat(Flat {
                layers: vec![
                    ("minecraft:bedrock".into(), 1),
                    ("minecraft:sand".into(), 5),
                ],
                biome: "minecraft:desert".into(),
                features: false,
            }),
        };
        let (seed, kind) = read_level(&level_nbt(&level, 4000, "w").unwrap()).unwrap();
        assert_eq!(seed, -42);
        assert_eq!(kind, Some(level.kind));
    }

    #[test]
    fn void_flat_keeps_features() {
        let level = Level {
            seed: 1,
            kind: Kind::Flat(Flat {
                layers: vec![("minecraft:air".into(), 1)],
                biome: "minecraft:the_void".into(),
                features: true,
            }),
        };
        let (_, kind) = read_level(&level_nbt(&level, 4000, "w").unwrap()).unwrap();
        let Some(Kind::Flat(flat)) = kind else {
            panic!("expected flat");
        };
        assert!(flat.void_platform());
        assert!(flat.features);
    }

    #[test]
    fn noise_level_dat_roundtrip() {
        let level = Level {
            seed: 7,
            kind: Kind::Noise(Noise::overworld()),
        };
        let (seed, kind) = read_level(&level_nbt(&level, 4000, "w").unwrap()).unwrap();
        assert_eq!(seed, 7);
        assert_eq!(kind, Some(level.kind));
    }

    #[test]
    fn noise_presets_roundtrip() {
        for (settings, biome) in [
            ("minecraft:large_biomes", None),
            ("minecraft:amplified", None),
            ("minecraft:overworld", Some("minecraft:desert".into())),
        ] {
            let level = Level {
                seed: 9,
                kind: Kind::Noise(Noise {
                    settings: settings.into(),
                    biome: biome.clone(),
                    biome_source: None,
                    dimension_type: None,
                    dimensions: Default::default(),
                }),
            };
            let (_, kind) = read_level(&level_nbt(&level, 4000, "w").unwrap()).unwrap();
            assert_eq!(kind, Some(level.kind), "{settings}");
        }
    }

    #[test]
    fn datapack_world_preset_reads_inline_multi_noise() {
        let root =
            std::env::temp_dir().join(format!("chunkwake-world-preset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = root.join("data/custom/worldgen/world_preset/test.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"dimensions":{"minecraft:overworld":{"type":"custom:dim","generator":{
                "type":"minecraft:noise","settings":"minecraft:overworld",
                "biome_source":{"type":"minecraft:multi_noise","biomes":[
                    {"biome":"custom:foo","parameters":{
                        "temperature":[0,0.2],"humidity":0.5,
                        "continentalness":[-0.1,0.3],"erosion":[0.2,0.4],
                        "depth":0.1,"weirdness":[-0.5,0.5],"offset":0}}
                ]}}}}}"#,
        )
        .unwrap();
        let Kind::Noise(noise) = resolve_kind(&root, "custom:test", "").unwrap() else {
            panic!("custom preset is noise");
        };
        assert_eq!(noise.dimension_type.as_deref(), Some("custom:dim"));
        let csv = noise.biome_source.clone().expect("inline biome list");
        assert!(
            csv.starts_with("custom:foo,0,2000,5000,5000,-1000,3000"),
            "{csv}"
        );
        let source = chunkwake_worldgen::biome::BiomeSource::parse(&csv).unwrap();
        assert_eq!(source.name_of(0), Some("custom:foo"));
        // Inline-список сохраняется в level.dat и читается обратно.
        let level = Level {
            seed: 5,
            kind: Kind::Noise(noise),
        };
        let (seed, kind) = read_level(&level_nbt(&level, 4000, "w").unwrap()).unwrap();
        assert_eq!(seed, 5);
        assert_eq!(kind, Some(level.kind));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn datapack_world_preset_reads_custom_nether_and_end() {
        let root = std::env::temp_dir().join(format!(
            "chunkwake-world-preset-dims-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let file = root.join("data/custom/worldgen/world_preset/test.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"dimensions":{
                "minecraft:overworld":{"generator":{"type":"minecraft:noise",
                    "settings":"minecraft:overworld",
                    "biome_source":{"type":"minecraft:multi_noise","preset":"minecraft:overworld"}}},
                "minecraft:the_nether":{"type":"custom:nether_type",
                    "generator":{"type":"minecraft:noise","settings":"custom:nether",
                    "biome_source":{"type":"minecraft:nether"}}},
                "minecraft:the_end":{"type":"custom:end_type",
                    "generator":{"type":"minecraft:noise","settings":"custom:end",
                    "biome_source":{"type":"minecraft:the_end"}}}
            }}"#,
        )
        .unwrap();
        let Kind::Noise(noise) = resolve_kind(&root, "custom:test", "").unwrap() else {
            panic!("custom preset is noise");
        };
        let nether = &noise.dimensions["minecraft:the_nether"];
        assert_eq!(nether.dimension_type.as_deref(), Some("custom:nether_type"));
        assert_eq!(nether.settings, "custom:nether");
        assert!(nether.biome.is_none() && nether.biome_source.is_none());
        let end = &noise.dimensions["minecraft:the_end"];
        assert_eq!(end.dimension_type.as_deref(), Some("custom:end_type"));
        assert_eq!(end.settings, "custom:end");
        let level = Level {
            seed: 5,
            kind: Kind::Noise(noise),
        };
        let (_, kind) = read_level(&level_nbt(&level, 4000, "w").unwrap()).unwrap();
        assert_eq!(kind, Some(level.kind));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn datapack_custom_dimensions_are_read() {
        let root =
            std::env::temp_dir().join(format!("chunkwake-custom-dims-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |rel: &str, text: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "data/custom/dimension/noise.json",
            r#"{"type":"custom:dim","generator":{"type":"minecraft:noise",
                "settings":"minecraft:overworld",
                "biome_source":{"type":"minecraft:fixed","biome":"minecraft:plains"}}}"#,
        );
        write(
            "data/custom/dimension/arena.json",
            r#"{"type":"minecraft:overworld","generator":{"type":"minecraft:flat",
                "settings":{"layers":[{"block":"bedrock","height":1},
                    {"block":"minecraft:stone","height":3}],
                    "biome":"minecraft:desert","features":true}}}"#,
        );
        write(
            "data/custom/dimension/sub/nested.json",
            r#"{"type":"minecraft:overworld","generator":{"type":"minecraft:noise",
                "settings":"custom:noise","biome_source":{"type":"minecraft:multi_noise",
                "biomes":[{"biome":"custom:foo","parameters":{
                    "temperature":[0,0.2],"humidity":0.5,
                    "continentalness":[-0.1,0.3],"erosion":[0.2,0.4],
                    "depth":0.1,"weirdness":[-0.5,0.5],"offset":0}}]}}}"#,
        );
        write(
            "data/minecraft/dimension/overworld.json",
            r#"{"type":"minecraft:overworld","generator":{"type":"minecraft:noise",
                "settings":"minecraft:overworld"}}"#,
        );
        write("data/custom/dimension/broken.json", "{not json");
        write(
            "data/minecraft/worldgen/noise_settings/nether.json",
            r#"{"material_rule":"minecraft:nether","default_fluid":"minecraft:lava"}"#,
        );
        write(
            "data/minecraft/worldgen/material_rule/nether.json",
            r#"{"type":"minecraft:sequence","sequence":[
                {"type":"minecraft:block","result_state":"minecraft:netherrack"}]}"#,
        );

        let dims = custom_dimensions(&root);
        let keys: Vec<&str> = dims.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(keys, ["custom:arena", "custom:noise", "custom:sub/nested"]);
        assert_eq!(dims[0].dimension_type, "minecraft:overworld");
        let CustomGenerator::Flat(flat) = &dims[0].generator else {
            panic!("arena is flat");
        };
        assert_eq!(
            flat.layers,
            [
                ("minecraft:bedrock".into(), 1),
                ("minecraft:stone".into(), 3)
            ]
        );
        assert_eq!(flat.biome, "minecraft:desert");
        assert!(flat.features);
        assert_eq!(
            dims[1].generator,
            CustomGenerator::Noise {
                settings: "minecraft:overworld".into(),
                biome_source: None,
                biome: Some("minecraft:plains".into()),
            }
        );
        let CustomGenerator::Noise {
            settings,
            biome_source,
            ..
        } = &dims[2].generator
        else {
            panic!("nested is noise");
        };
        assert_eq!(settings, "custom:noise");
        assert!(
            biome_source
                .as_deref()
                .is_some_and(|csv| csv.starts_with("custom:foo,0,2000,5000,5000,-1000,3000"))
        );
        let (block, fluid, biome) = noise_defaults(&root, "minecraft:nether");
        assert_eq!(block, "minecraft:netherrack");
        assert_eq!(fluid, "minecraft:lava");
        assert_eq!(biome, "minecraft:nether_wastes");
        let (block, fluid, biome) = noise_defaults(&root, "minecraft:overworld");
        assert_eq!(block, "minecraft:stone");
        assert_eq!(fluid, "minecraft:water");
        assert_eq!(biome, "minecraft:plains");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn old_noise_without_biome_source_is_overworld() {
        let s = |v: &str| Tag::String(v.to_owned());
        let generator = Compound::from([
            ("type".into(), s("minecraft:noise")),
            ("settings".into(), s("minecraft:overworld")),
        ]);
        let overworld = Compound::from([
            ("type".into(), s("minecraft:overworld")),
            ("generator".into(), Tag::Compound(generator)),
        ]);
        let root = Compound::from([(
            "Data".into(),
            Tag::Compound(Compound::from([(
                "WorldGenSettings".into(),
                Tag::Compound(Compound::from([
                    ("seed".into(), Tag::Long(3)),
                    (
                        "dimensions".into(),
                        Tag::Compound(Compound::from([(
                            "minecraft:overworld".into(),
                            Tag::Compound(overworld),
                        )])),
                    ),
                ])),
            )])),
        )]);
        let (seed, kind) = read_level(&root).unwrap();
        assert_eq!(seed, 3);
        assert_eq!(kind, Some(Kind::Noise(Noise::overworld())));
    }

    /// Пресеты из выгрузки 26.3. Без `CHUNKWAKE_DATA` тест пропускается.
    #[test]
    fn presets_match_vanilla_files() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA") else {
            return;
        };
        let data = Path::new(&data);
        let large = resolve_kind(data, "minecraft:large_biomes", "").unwrap();
        assert_eq!(
            large,
            Kind::Noise(Noise {
                settings: "minecraft:large_biomes".into(),
                biome: None,
                biome_source: None,
                dimension_type: None,
                dimensions: Default::default(),
            })
        );
        let amplified = resolve_kind(data, "amplified", "").unwrap();
        assert_eq!(
            amplified,
            Kind::Noise(Noise {
                settings: "minecraft:amplified".into(),
                biome: None,
                biome_source: None,
                dimension_type: None,
                dimensions: Default::default(),
            })
        );
        let single = resolve_kind(data, "minecraft:single_biome_surface", "").unwrap();
        assert_eq!(
            single,
            Kind::Noise(Noise {
                settings: "minecraft:overworld".into(),
                biome: Some("minecraft:plains".into()),
                biome_source: None,
                dimension_type: None,
                dimensions: Default::default(),
            })
        );
        let desert = resolve_kind(
            data,
            "single_biome_surface",
            r#"{"biome":"minecraft:desert"}"#,
        )
        .unwrap();
        assert_eq!(
            desert,
            Kind::Noise(Noise {
                settings: "minecraft:overworld".into(),
                biome: Some("minecraft:desert".into()),
                biome_source: None,
                dimension_type: None,
                dimensions: Default::default(),
            })
        );
        let normal = resolve_kind(data, "minecraft:normal", "").unwrap();
        assert_eq!(normal, Kind::Noise(Noise::overworld()));
        let void = resolve_kind(data, "minecraft:flat", "the_void").unwrap();
        let Kind::Flat(flat) = void else {
            panic!("the_void is flat");
        };
        assert_eq!(flat.biome, "minecraft:the_void");
        assert!(flat.void_platform());
    }
}
