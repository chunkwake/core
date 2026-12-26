//! Сделки жителей (`villager_trade` и `trade_set` 26.3).
//!
//! Данные лежат отдельными реестрами: `data/minecraft/villager_trade/**`
//! (описание одной сделки), `data/minecraft/trade_set/<profession>/level_N.json`
//! (сколько сделок уровня и тег-список) и `data/minecraft/tags/villager_trade/**`.
//! Теги резолвятся по именам, без числовых ID.

use crate::DataError;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Предмет сделки (`wants`/`additional_wants`/`gives`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TradeItem {
    pub id: String,
    pub count: i32,
    /// `minecraft:potion_contents.potion` (бутылка воды у странствующего).
    pub potion: Option<String>,
}

/// `given_item_modifier` с зачарованием (`enchant_randomly` /
/// `enchant_with_levels`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnchantSpec {
    /// `enchant_randomly` (книга) или `enchant_with_levels` (экипировка).
    pub random: bool,
    /// `levels {min, max}` для `enchant_with_levels`.
    pub levels: Option<(i32, i32)>,
    /// Разрешённые зачарования (тег раскрыт).
    pub options: Vec<String>,
    pub only_compatible: bool,
    pub include_cost: bool,
}

/// `given_item_modifier` `exploration_map`: карта к ближайшей структуре.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExplorationMapSpec {
    /// Тег структур (`#minecraft:on_jungle_pyramid_maps`) или id.
    pub destination: String,
    /// `map_decoration_type` (например, `minecraft:jungle_temple`).
    pub decoration: String,
    pub zoom: u8,
    pub search_radius: i32,
    pub skip_existing: bool,
}

/// `ContextIntProvider` 26.3: число из константы, диапазона, биномиального
/// распределения или суммы провайдеров (`number_of_dyes`).
#[derive(Clone, Debug, PartialEq)]
pub enum IntProvider {
    Constant(i32),
    Uniform { min: i32, max: i32 },
    Binomial { n: i32, p: f32 },
    Add(Vec<IntProvider>),
}

/// Одна сделка (`VillagerTrade`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TradeDef {
    pub wants: TradeItem,
    pub additional: Option<TradeItem>,
    pub gives: TradeItem,
    pub max_uses: i32,
    pub xp: i32,
    /// `reputation_discount` — `MerchantOffer.priceMultiplier` (f32 в JSON).
    pub price_mul: f32,
    /// `merchant_predicate`: допустимые варианты жителя.
    pub variants: Option<Vec<String>>,
    pub enchant: Option<EnchantSpec>,
    /// `given_item_modifier` `exploration_map`.
    pub exploration: Option<ExplorationMapSpec>,
    /// `given_item_modifier` `set_random_dyes`: сколько красителей нанести.
    pub dyes: Option<IntProvider>,
    /// `set_potion`: id зелья в реестре.
    pub potion: Option<String>,
    /// `set_random_potion`: раскрытый тег/список зелий.
    pub random_potion: Option<Vec<String>>,
    /// `set_stew_effect`: (эффект, длительность в секундах) — ваниль выбирает
    /// одну запись случайно.
    pub stew: Vec<(String, IntProvider)>,
    /// `double_trade_price_enchantments` (имена зачарований).
    pub double_price: Vec<String>,
    /// Модификатор не поддержан (неизвестный тип или параметры).
    pub unsupported: bool,
}

/// `TradeSet`: сколько сделок выбрать и из какого тега.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TradeSetDef {
    pub amount: i32,
    pub trades: Vec<String>,
    pub allow_duplicates: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Trades {
    /// `(профессия без "minecraft:", уровень) -> набор`.
    pub sets: HashMap<(String, i32), TradeSetDef>,
    /// `TradeSet` по полному id без неймспейса (`wandering_trader/buying`).
    pub named_sets: HashMap<String, TradeSetDef>,
    /// `id` сделки (`minecraft:farmer/1/wheat_emerald`) -> описание.
    pub defs: HashMap<String, TradeDef>,
    /// Теги зачарований (`minecraft:tradeable` и т.п.).
    pub enchant_tags: HashMap<String, Vec<String>>,
}

impl Trades {
    pub fn set(&self, profession: &str, level: i32) -> Option<&TradeSetDef> {
        self.sets.get(&(profession.to_owned(), level))
    }

    /// `TradeSets.<NAME>`: набор по полному id (`wandering_trader/common`).
    pub fn named_set(&self, id: &str) -> Option<&TradeSetDef> {
        self.named_sets.get(id)
    }
}

pub fn load(root: &Path) -> Result<Trades, DataError> {
    let enchant_tags = load_tags(root, "enchantment");
    let potion_tags = load_tags(root, "potion");
    let mut trades = Trades {
        sets: HashMap::new(),
        named_sets: HashMap::new(),
        defs: HashMap::new(),
        enchant_tags,
    };
    // Сделки.
    for (path, json) in walk_json(&root.join("data/minecraft/villager_trade"))? {
        let id = format!("minecraft:{path}");
        if let Some(def) = parse_trade(&json, &trades.enchant_tags, &potion_tags) {
            trades.defs.insert(id, def);
        }
    }
    // Наборы уровней.
    let tags = load_tags(root, "villager_trade");
    for (path, json) in walk_json(&root.join("data/minecraft/trade_set"))? {
        let amount = json.get("amount").and_then(Value::as_i64).unwrap_or(1) as i32;
        let allow_duplicates = json
            .get("allow_duplicates")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let list = match json.get("trades") {
            Some(Value::String(tag)) => tags
                .get(tag.trim_start_matches('#'))
                .cloned()
                .unwrap_or_default(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        let set = TradeSetDef {
            amount: amount.max(0),
            trades: list,
            allow_duplicates,
        };
        // `TradeSets.<NAME>` доступен по полному id (`wandering_trader/...`).
        trades.named_sets.insert(path.clone(), set.clone());
        let Some((profession, file)) = path.split_once('/') else {
            continue;
        };
        let Some(level) = file
            .strip_prefix("level_")
            .and_then(|n| n.parse::<i32>().ok())
        else {
            continue;
        };
        trades.sets.insert((profession.to_owned(), level), set);
    }
    Ok(trades)
}

fn parse_trade(
    json: &Value,
    enchant_tags: &HashMap<String, Vec<String>>,
    potion_tags: &HashMap<String, Vec<String>>,
) -> Option<TradeDef> {
    let wants = trade_item(json.get("wants")?)?;
    let gives = trade_item(json.get("gives")?)?;
    let mut def = TradeDef {
        wants,
        additional: json.get("additional_wants").and_then(trade_item),
        gives,
        max_uses: json.get("max_uses").and_then(Value::as_i64).unwrap_or(4) as i32,
        xp: json.get("xp").and_then(Value::as_i64).unwrap_or(1) as i32,
        price_mul: json
            .get("reputation_discount")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        variants: merchant_variants(json.get("merchant_predicate")),
        enchant: None,
        exploration: None,
        dyes: None,
        potion: None,
        random_potion: None,
        stew: Vec::new(),
        double_price: json
            .get("double_trade_price_enchantments")
            .and_then(Value::as_str)
            .and_then(|tag| enchant_tags.get(tag.trim_start_matches('#')))
            .cloned()
            .unwrap_or_default(),
        unsupported: false,
    };
    def.max_uses = def.max_uses.max(1);
    def.xp = def.xp.max(0);
    // `given_item_modifier` — одна функция объектом или массив функций.
    let functions: Vec<&Value> = match json.get("given_item_modifier") {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(value @ Value::Object(_)) => vec![value],
        _ => Vec::new(),
    };
    for function in functions {
        match function.get("type").and_then(Value::as_str) {
            Some("minecraft:enchant_randomly") => {
                def.enchant = Some(EnchantSpec {
                    random: true,
                    levels: None,
                    options: option_list(function.get("options"), enchant_tags),
                    only_compatible: function
                        .get("only_compatible")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    include_cost: function
                        .get("include_additional_cost_component")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
            Some("minecraft:enchant_with_levels") => {
                let levels = function.get("levels").and_then(|l| {
                    let min = l.get("min").and_then(Value::as_i64)? as i32;
                    let max = l.get("max").and_then(Value::as_i64)? as i32;
                    Some((min, max))
                });
                def.enchant = Some(EnchantSpec {
                    random: false,
                    levels,
                    options: option_list(function.get("options"), enchant_tags),
                    only_compatible: false,
                    include_cost: function
                        .get("include_additional_cost_component")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
            // `filtered` лишь отбраковывает пустой результат.
            Some("minecraft:filtered") => {}
            Some("minecraft:exploration_map") => {
                def.exploration = Some(ExplorationMapSpec {
                    destination: function
                        .get("destination")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    decoration: function
                        .get("decoration")
                        .and_then(Value::as_str)
                        .unwrap_or("minecraft:woodland_mansion")
                        .to_owned(),
                    zoom: function
                        .get("zoom")
                        .and_then(Value::as_i64)
                        .unwrap_or(2)
                        .clamp(0, 4) as u8,
                    search_radius: function
                        .get("search_radius")
                        .and_then(Value::as_i64)
                        .unwrap_or(50) as i32,
                    skip_existing: function
                        .get("skip_existing_chunks")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                });
            }
            // `SetRandomDyesFunction`: число красителей из `number_of_dyes`.
            Some("minecraft:set_random_dyes") => {
                def.dyes = function.get("number_of_dyes").and_then(int_provider);
                if def.dyes.is_none() {
                    def.unsupported = true;
                }
            }
            // `SetPotionFunction`: конкретное зелье.
            Some("minecraft:set_potion") => {
                def.potion = function
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if def.potion.is_none() {
                    def.unsupported = true;
                }
            }
            // `SetRandomPotionFunction`: любое зелье из тега/списка.
            Some("minecraft:set_random_potion") => {
                def.potion = None;
                def.random_potion = Some(option_list(function.get("options"), potion_tags));
            }
            // `SetStewEffectFunction`: ваниль берёт одну запись случайно.
            Some("minecraft:set_stew_effect") => {
                def.stew = function
                    .get("effects")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(|entry| {
                                let effect = entry.get("type")?.as_str()?.to_owned();
                                let duration = entry.get("duration").and_then(int_provider)?;
                                Some((effect, duration))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            // Прочие модификаторы не поддержаны.
            Some(_) => def.unsupported = true,
            None => {}
        }
    }
    Some(def)
}

/// `ContextIntProvider` 26.3: константа, диапазон, биномиальное число успехов
/// или сумма вложенных провайдеров. Неизвестный вид — `None` (модификатор
/// считается неподдержанным).
fn int_provider(value: &Value) -> Option<IntProvider> {
    if let Some(n) = value.as_i64() {
        return Some(IntProvider::Constant(n as i32));
    }
    match value.get("type")?.as_str()? {
        "minecraft:constant" => Some(IntProvider::Constant(value.get("value")?.as_i64()? as i32)),
        "minecraft:uniform" => Some(IntProvider::Uniform {
            min: value.get("min_inclusive")?.as_i64()? as i32,
            max: value.get("max_inclusive")?.as_i64()? as i32,
        }),
        "minecraft:binomial" => Some(IntProvider::Binomial {
            n: value.get("n")?.as_i64()? as i32,
            p: value.get("p")?.as_f64()? as f32,
        }),
        "minecraft:add" => Some(IntProvider::Add(
            value
                .get("inputs")?
                .as_array()?
                .iter()
                .filter_map(int_provider)
                .collect(),
        )),
        _ => None,
    }
}

fn option_list(value: Option<&Value>, tags: &HashMap<String, Vec<String>>) -> Vec<String> {
    match value {
        Some(Value::String(tag)) => tags
            .get(tag.trim_start_matches('#'))
            .cloned()
            .unwrap_or_default(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn merchant_variants(predicate: Option<&Value>) -> Option<Vec<String>> {
    let predicate = predicate?;
    let predicates = predicate.get("predicate")?.get("minecraft:predicates")?;
    // Одиночный вид ванильный генератор пишет строкой, а не списком.
    let list = match predicates.get("minecraft:villager/variant")? {
        Value::Array(list) => list.as_slice(),
        one => std::slice::from_ref(one),
    };
    Some(
        list.iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
    )
}

fn trade_item(value: &Value) -> Option<TradeItem> {
    Some(TradeItem {
        id: value.get("id")?.as_str()?.to_owned(),
        count: value
            .get("count")
            .and_then(Value::as_i64)
            .unwrap_or(1)
            .max(0) as i32,
        potion: value
            .get("components")
            .and_then(|c| c.get("minecraft:potion_contents"))
            .and_then(|p| p.get("potion"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

fn load_tags(root: &Path, registry: &str) -> HashMap<String, Vec<String>> {
    let Ok(files) = walk_json(&root.join("data/minecraft/tags").join(registry)) else {
        return HashMap::new();
    };
    let raw: HashMap<String, Value> = files
        .into_iter()
        .map(|(path, json)| (format!("minecraft:{path}"), json))
        .collect();
    let mut out = HashMap::new();
    for id in raw.keys() {
        let mut seen = HashSet::new();
        out.insert(id.clone(), resolve_tag(id, &raw, &mut seen));
    }
    out
}

fn resolve_tag(key: &str, raw: &HashMap<String, Value>, seen: &mut HashSet<String>) -> Vec<String> {
    let key = key.trim_start_matches('#');
    if !seen.insert(key.to_owned()) {
        return Vec::new();
    }
    let Some(value) = raw.get(key) else {
        return Vec::new();
    };
    let Some(values) = value.get("values").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in values {
        let (name, required) = match entry {
            Value::String(s) => (s.as_str(), true),
            Value::Object(o) => match o.get("id").and_then(Value::as_str) {
                Some(id) => (
                    id,
                    o.get("required").and_then(Value::as_bool).unwrap_or(true),
                ),
                None => continue,
            },
            _ => continue,
        };
        if name.starts_with('#') {
            out.extend(resolve_tag(name, raw, seen));
        } else if required || raw.contains_key(name) {
            out.push(name.to_owned());
        }
    }
    out
}

fn walk_json(dir: &Path) -> Result<Vec<(String, Value)>, DataError> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Value)>) -> Result<(), DataError> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(DataError::Io(format!("read {}: {e}", dir.display()))),
        };
        for entry in entries {
            let path = entry
                .map_err(|e| DataError::Io(format!("read {}: {e}", dir.display())))?
                .path();
            if path.is_dir() {
                walk(base, &path, out)?;
            } else if path.extension().is_some_and(|e| e == "json") {
                let rel = path.strip_prefix(base).unwrap().with_extension("");
                let id: Vec<_> = rel.iter().map(|c| c.to_string_lossy()).collect();
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
                let json: Value = serde_json::from_str(&text).map_err(|e| DataError::Format {
                    file: path.display().to_string(),
                    msg: e.to_string(),
                })?;
                out.push((id.join("/"), json));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trade_tags_resolve_nested() {
        let mut raw = HashMap::new();
        raw.insert(
            "minecraft:a".to_owned(),
            serde_json::json!({"values": ["#minecraft:b", "minecraft:c"]}),
        );
        raw.insert(
            "minecraft:b".to_owned(),
            serde_json::json!({"values": ["minecraft:d"]}),
        );
        let mut seen = HashSet::new();
        let list = resolve_tag("#minecraft:a", &raw, &mut seen);
        assert_eq!(
            list,
            vec!["minecraft:d".to_owned(), "minecraft:c".to_owned()]
        );
    }

    #[test]
    fn trade_item_defaults_and_potion() {
        let item = trade_item(&serde_json::json!({
            "id": "minecraft:potion",
            "components": {"minecraft:potion_contents": {"potion": "minecraft:water"}}
        }))
        .unwrap();
        assert_eq!(item.count, 1);
        assert_eq!(item.potion.as_deref(), Some("minecraft:water"));
        let emerald =
            trade_item(&serde_json::json!({"id": "minecraft:emerald", "count": 3})).unwrap();
        assert_eq!(emerald.count, 3);
        assert!(emerald.potion.is_none());
    }

    #[test]
    fn exploration_map_parses() {
        let json = serde_json::json!({
            "wants": {"id": "minecraft:emerald", "count": 8},
            "additional_wants": {"id": "minecraft:compass"},
            "gives": {"id": "minecraft:jungle_pyramid_map"},
            "max_uses": 12,
            "xp": 5,
            "reputation_discount": 0.2,
            "given_item_modifier": [
                {
                    "type": "minecraft:exploration_map",
                    "decoration": "minecraft:jungle_temple",
                    "destination": "#minecraft:on_jungle_pyramid_maps",
                    "search_radius": 100
                },
                {"type": "minecraft:filtered"}
            ]
        });
        let def = parse_trade(&json, &HashMap::new(), &HashMap::new()).unwrap();
        let map = def.exploration.unwrap();
        assert_eq!(map.destination, "#minecraft:on_jungle_pyramid_maps");
        assert_eq!(map.decoration, "minecraft:jungle_temple");
        assert_eq!(map.zoom, 2);
        assert_eq!(map.search_radius, 100);
        assert!(!def.unsupported);
        assert_eq!(def.additional.unwrap().id, "minecraft:compass");
    }

    #[test]
    fn item_modifiers_parse_object_and_array_forms() {
        let mut potion_tags = HashMap::new();
        potion_tags.insert(
            "minecraft:tradeable".to_owned(),
            vec![
                "minecraft:invisibility".to_owned(),
                "minecraft:long_invisibility".to_owned(),
            ],
        );
        // Объект: `set_potion`.
        let json = serde_json::json!({
            "wants": {"id": "minecraft:emerald", "count": 5},
            "gives": {"id": "minecraft:potion"},
            "given_item_modifier": {
                "type": "minecraft:set_potion",
                "id": "minecraft:long_invisibility"
            }
        });
        let def = parse_trade(&json, &HashMap::new(), &potion_tags).unwrap();
        assert_eq!(def.potion.as_deref(), Some("minecraft:long_invisibility"));
        assert!(def.random_potion.is_none());
        assert!(!def.unsupported);

        // Массив: случайное зелье из тега и `filtered`.
        let json = serde_json::json!({
            "wants": {"id": "minecraft:emerald", "count": 2},
            "additional_wants": {"id": "minecraft:arrow", "count": 5},
            "gives": {"id": "minecraft:tipped_arrow", "count": 5},
            "given_item_modifier": [
                {"type": "minecraft:set_random_potion", "options": "#minecraft:tradeable"},
                {"type": "minecraft:filtered", "on_fail": {"type": "minecraft:discard"}}
            ]
        });
        let def = parse_trade(&json, &HashMap::new(), &potion_tags).unwrap();
        assert_eq!(
            def.random_potion.unwrap(),
            vec![
                "minecraft:invisibility".to_owned(),
                "minecraft:long_invisibility".to_owned()
            ]
        );
        assert!(!def.unsupported);

        // `set_random_dyes`: провайдер `add(binomial)`.
        let json = serde_json::json!({
            "wants": {"id": "minecraft:emerald", "count": 3},
            "gives": {"id": "minecraft:leather_chestplate"},
            "given_item_modifier": [
                {
                    "type": "minecraft:set_random_dyes",
                    "number_of_dyes": {
                        "type": "minecraft:add",
                        "inputs": [1, {"type": "minecraft:binomial", "n": 2, "p": 0.75}]
                    }
                },
                {"type": "minecraft:filtered"}
            ]
        });
        let def = parse_trade(&json, &HashMap::new(), &potion_tags).unwrap();
        assert_eq!(
            def.dyes,
            Some(IntProvider::Add(vec![
                IntProvider::Constant(1),
                IntProvider::Binomial { n: 2, p: 0.75 }
            ]))
        );
        assert!(!def.unsupported);

        // `set_stew_effect`: записи и длительности.
        let json = serde_json::json!({
            "wants": {"id": "minecraft:emerald", "count": 1},
            "gives": {"id": "minecraft:suspicious_stew"},
            "given_item_modifier": {
                "type": "minecraft:set_stew_effect",
                "effects": [
                    {"type": "minecraft:night_vision", "duration": 5},
                    {"type": "minecraft:poison", "duration": 14}
                ]
            }
        });
        let def = parse_trade(&json, &HashMap::new(), &potion_tags).unwrap();
        assert_eq!(
            def.stew,
            vec![
                (
                    "minecraft:night_vision".to_owned(),
                    IntProvider::Constant(5)
                ),
                ("minecraft:poison".to_owned(), IntProvider::Constant(14))
            ]
        );
        assert!(!def.unsupported);
    }

    #[test]
    fn unknown_item_modifier_stays_unsupported() {
        let json = serde_json::json!({
            "wants": {"id": "minecraft:emerald", "count": 1},
            "gives": {"id": "minecraft:stone"},
            "given_item_modifier": {"type": "minecraft:unknown_modifier"}
        });
        let def = parse_trade(&json, &HashMap::new(), &HashMap::new()).unwrap();
        assert!(def.unsupported);
    }

    #[test]
    fn named_trade_sets_load_by_full_id() {
        let root = std::env::temp_dir().join(format!("chunkwake-trades-{}", std::process::id()));
        let write = |rel: &str, json: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, json).unwrap();
        };
        write(
            "data/minecraft/trade_set/wandering_trader/buying.json",
            r##"{"amount": 2, "trades": "#minecraft:wandering_trader/buying"}"##,
        );
        write(
            "data/minecraft/trade_set/farmer/level_1.json",
            r#"{"amount": 2, "trades": ["minecraft:farmer/x"]}"#,
        );
        write(
            "data/minecraft/tags/villager_trade/wandering_trader/buying.json",
            r#"{"values": ["minecraft:wandering_trader/water_bottle_emerald"]}"#,
        );
        write(
            "data/minecraft/villager_trade/wandering_trader/water_bottle_emerald.json",
            r#"{"wants": {"id": "minecraft:water_bottle"}, "gives": {"id": "minecraft:emerald"}, "max_uses": 2, "reputation_discount": 0.05}"#,
        );
        let trades = load(&root).unwrap();
        let set = trades.named_set("wandering_trader/buying").unwrap();
        assert_eq!(set.amount, 2);
        assert_eq!(
            set.trades,
            vec!["minecraft:wandering_trader/water_bottle_emerald".to_owned()]
        );
        assert_eq!(trades.set("farmer", 1).unwrap().amount, 2);
        let def = trades
            .defs
            .get("minecraft:wandering_trader/water_bottle_emerald")
            .unwrap();
        assert_eq!(def.max_uses, 2);
        assert_eq!(def.price_mul, 0.05);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn merchant_variants_parse() {
        let predicate = serde_json::json!({
            "type": "minecraft:entity_properties",
            "entity": "this",
            "predicate": {"minecraft:predicates": {"minecraft:villager/variant": ["minecraft:desert"]}}
        });
        assert_eq!(
            merchant_variants(Some(&predicate)).unwrap(),
            vec!["minecraft:desert".to_owned()]
        );
        let single = serde_json::json!({
            "predicate": {"minecraft:predicates": {"minecraft:villager/variant": "minecraft:plains"}}
        });
        assert_eq!(
            merchant_variants(Some(&single)).unwrap(),
            vec!["minecraft:plains".to_owned()]
        );
        assert!(merchant_variants(None).is_none());
    }
}
