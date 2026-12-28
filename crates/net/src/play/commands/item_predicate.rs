//! `minecraft:item_predicate`: `stick`, `#logs`, `*[count=1..3,damage|!lore]`.
//!
//! Разбор повторяет `ComponentPredicateParser`: тип, затем условия через `,`,
//! внутри условия — варианты через `|` с отрицанием `!`. `имя=значение` — точное
//! сравнение компонента, `имя~значение` — предикат, голое имя — «компонент есть».
//!
//! Компоненты стопки собираются как в ваниле: свои у предмета с рождения (отчёт
//! генератора данных) и поверх них изменённые.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

use super::{args, snbt};
use crate::play::PlayPlan;
use crate::stack_nbt;
use chunkwake_protocol::components;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::Value;

/// Предикаты со своим разбором (`DataComponentPredicates`); остальные имена —
/// просто «компонент есть».
const PARTIAL: [&str; 15] = [
    "minecraft:damage",
    "minecraft:enchantments",
    "minecraft:stored_enchantments",
    "minecraft:potion_contents",
    "minecraft:custom_data",
    "minecraft:container",
    "minecraft:bundle_contents",
    "minecraft:firework_explosion",
    "minecraft:fireworks",
    "minecraft:writable_book_content",
    "minecraft:written_book_content",
    "minecraft:attribute_modifiers",
    "minecraft:trim",
    "minecraft:jukebox_playable",
    "minecraft:villager/variant",
];

const COUNT: &str = "minecraft:count";

/// Ошибка разбора: ключ, подстановки и байтовое место в тексте аргумента.
#[derive(Debug, PartialEq)]
pub(crate) struct Bad {
    pub key: &'static str,
    pub with: Vec<Value>,
    pub at: usize,
}

/// Разобранный аргумент.
#[derive(Debug)]
pub(crate) struct ItemTest {
    /// `None` — `*`.
    items: Option<Vec<i32>>,
    /// Все условия сразу, внутри условия — любой вариант.
    all: Vec<Vec<Term>>,
}

#[derive(Debug)]
struct Term {
    negated: bool,
    check: Check,
}

#[derive(Debug)]
enum Check {
    Count(Tag),
    Has(String),
    Exact(String, Tag),
    Partial(String, Tag),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    plan: &'a PlayPlan,
}

impl Reader<'_> {
    fn bad<T>(&self, key: &'static str, with: Vec<Value>) -> Result<T, Bad> {
        let at = self.at;
        Err(Bad { key, with, at })
    }

    fn skip(&mut self) {
        let rest = &self.text[self.at..];
        self.at += rest.len() - rest.trim_start().len();
    }

    fn eat(&mut self, symbol: char) -> bool {
        self.skip();
        let found = self.text[self.at..].starts_with(symbol);
        if found {
            self.at += symbol.len_utf8();
        }
        found
    }

    fn expect(&mut self, symbol: char) -> Result<(), Bad> {
        if self.eat(symbol) {
            return Ok(());
        }
        self.bad("parsing.expected", vec![Value::String(symbol.to_string())])
    }

    fn id(&mut self) -> Result<String, Bad> {
        self.skip();
        let rest = &self.text[self.at..];
        let end = rest
            .find(|c: char| !matches!(c, '0'..='9' | 'a'..='z' | '_' | ':' | '/' | '.' | '-'))
            .unwrap_or(rest.len());
        let token = &rest[..end];
        if token.is_empty() || token.matches(':').count() > 1 {
            return self.bad("argument.id.invalid", Vec::new());
        }
        self.at += end;
        Ok(args::resource_name(token))
    }

    fn value(&mut self) -> Result<Tag, Bad> {
        self.skip();
        match snbt::value_prefix(&self.text[self.at..]) {
            Some((tag, used)) => {
                self.at += used;
                Ok(tag)
            }
            None => self.bad("argument.nbt.expected.value", Vec::new()),
        }
    }

    fn items(&mut self) -> Result<Option<Vec<i32>>, Bad> {
        let survival = &self.plan.survival;
        if self.eat('*') {
            return Ok(None);
        }
        if self.eat('#') {
            let id = self.id()?;
            let token = format!("#{id}");
            return match super::item::tag_ids(&survival.item_tags, &survival.item_ids, &token) {
                Some(ids) => Ok(Some(ids)),
                None => self.bad("arguments.item.tag.unknown", vec![Value::String(id)]),
            };
        }
        let id = self.id()?;
        match survival.item_ids.get(&id) {
            Some(item) => Ok(Some(vec![*item])),
            None => self.bad("argument.item.id.invalid", vec![Value::String(id)]),
        }
    }

    fn term(&mut self) -> Result<Term, Bad> {
        let negated = self.eat('!');
        let id = self.id()?;
        let known = id == COUNT || components::component_type_id(&id).is_some();
        let check = if self.eat('~') {
            let value = self.value()?;
            if id == COUNT {
                Check::Count(value)
            } else if PARTIAL.contains(&id.as_str()) {
                Check::Partial(id, value)
            } else if known {
                Check::Has(id)
            } else {
                return self.bad("arguments.item.predicate.unknown", vec![Value::String(id)]);
            }
        } else if !known {
            return self.bad("arguments.item.component.unknown", vec![Value::String(id)]);
        } else if self.eat('=') {
            let value = self.value()?;
            if id == COUNT {
                Check::Count(value)
            } else {
                Check::Exact(id, value)
            }
        } else {
            Check::Has(id)
        };
        Ok(Term { negated, check })
    }
}

/// Читает предикат из начала `text`; второе число — сколько байт прочитано.
pub(crate) fn read(plan: &PlayPlan, text: &str) -> Result<(ItemTest, usize), Bad> {
    let mut r = Reader { text, at: 0, plan };
    let items = r.items()?;
    let mut all = Vec::new();
    if r.text[r.at..].starts_with('[') {
        r.at += 1;
        if !r.eat(']') {
            loop {
                let mut any = vec![r.term()?];
                while r.eat('|') {
                    any.push(r.term()?);
                }
                all.push(any);
                if !r.eat(',') {
                    break;
                }
            }
            r.expect(']')?;
        }
    }
    Ok((ItemTest { items, all }, r.at))
}

#[chunkwake_units::own_unit]
impl ItemTest {
    pub(crate) fn matches(&self, plan: &PlayPlan, stack: &Stack) -> bool {
        if self
            .items
            .as_ref()
            .is_some_and(|ids| !ids.contains(&stack.item))
        {
            return false;
        }
        if self.all.is_empty() {
            return true;
        }
        let have = Item::of(plan, *stack);
        self.all.iter().all(|any| {
            any.iter().any(|term| {
                let ok = match &term.check {
                    Check::Count(range) => ints(range, i64::from(have.count)),
                    Check::Has(id) => have.components.contains_key(id),
                    Check::Exact(id, want) => exact(id, want, &have),
                    Check::Partial(id, want) => partial(plan, id, want, &have),
                };
                ok != term.negated
            })
        })
    }
}

/// `ItemPredicate` из файлов: `items`, `count`, `components`, `predicates`.
pub(crate) fn matches_json(plan: &PlayPlan, stack: Stack, spec: &Value) -> bool {
    item_matches(plan, &stack_nbt::json_to_tag(spec), &Item::of(plan, stack))
}

/// Стопка глазами предикатов.
struct Item {
    name: String,
    count: i32,
    components: Compound,
    /// Все эффекты зелья с основой: в компоненте записан только её id.
    effects: Option<Vec<Tag>>,
}

#[chunkwake_units::own_unit]
impl Item {
    fn of(plan: &PlayPlan, stack: Stack) -> Self {
        let name = plan.item_name_of(stack.item).to_owned();
        let mut item = match stack_nbt::to_nbt(stack, &name) {
            Some(nbt) => Self::from_nbt(plan, &nbt),
            None => Self {
                name,
                count: stack.count,
                components: Compound::new(),
                effects: None,
            },
        };
        if item.components.contains_key("minecraft:potion_contents") {
            let effects = plan.potion_effects(stack.extra);
            item.effects = Some(effects.iter().map(effect_tag).collect());
        }
        item
    }

    /// Вложенная стопка (`container`, `bundle_contents`).
    fn from_nbt(plan: &PlayPlan, nbt: &Compound) -> Self {
        let name = nbt.get("id").and_then(Tag::as_str).unwrap_or("");
        let name = args::resource_name(name);
        let count = nbt.get("count").and_then(snbt::number).unwrap_or(1.0) as i32;
        let mut components = prototype(plan, &name).as_ref().clone();
        if let Some(patch) = nbt.get("components").and_then(Tag::as_compound) {
            for (key, value) in patch {
                match key.strip_prefix('!') {
                    Some(gone) => {
                        components.remove(&args::resource_name(gone));
                    }
                    None => {
                        components.insert(args::resource_name(key), value.clone());
                    }
                }
            }
        }
        Self {
            name,
            count,
            components,
            effects: None,
        }
    }
}

fn effect_tag(effect: &crate::survival::Effect) -> Tag {
    let id = components::effect_name(effect.id).unwrap_or("");
    Tag::Compound(Compound::from([
        ("id".into(), Tag::String(id.to_owned())),
        ("amplifier".into(), Tag::Int(i32::from(effect.amplifier))),
        ("duration".into(), Tag::Int(effect.duration)),
        ("ambient".into(), Tag::Byte(i8::from(effect.ambient))),
        (
            "show_particles".into(),
            Tag::Byte(i8::from(effect.particles)),
        ),
    ]))
}

type Prototypes = HashMap<(PathBuf, String), Arc<Compound>>;

/// Компоненты предмета с рождения. Читаются по одному файлу при первом
/// обращении: держать все полторы тысячи в памяти незачем.
fn prototype(plan: &PlayPlan, name: &str) -> Arc<Compound> {
    static KNOWN: LazyLock<Mutex<Prototypes>> = LazyLock::new(Mutex::default);
    let root = &plan.survival.data_dir;
    let key = (root.clone(), name.to_owned());
    if let Some(found) = KNOWN.lock().unwrap().get(&key) {
        return found.clone();
    }
    let path = name.strip_prefix("minecraft:").unwrap_or(name);
    let file = root.join(format!("reports/minecraft/components/item/{path}.json"));
    let read = || {
        let text = std::fs::read_to_string(file).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        match stack_nbt::json_to_tag(json.get("components")?) {
            Tag::Compound(map) => Some(map),
            _ => None,
        }
    };
    let found = Arc::new(read().unwrap_or_default());
    KNOWN.lock().unwrap().insert(key, found.clone());
    found
}

/// `MinMaxBounds.Ints`: число или `{min,max}`.
fn ints(range: &Tag, value: i64) -> bool {
    doubles(range, value as f64)
}

fn doubles(range: &Tag, value: f64) -> bool {
    match range {
        Tag::Compound(map) => {
            let bound = |key| map.get(key).and_then(snbt::number);
            bound("min").is_none_or(|min| value >= min)
                && bound("max").is_none_or(|max| value <= max)
        }
        other => snbt::number(other) == Some(value),
    }
}

/// `min`/`max` не заданы вовсе (`Ints.ANY`).
fn unbounded(range: Option<&Tag>) -> bool {
    match range {
        None => true,
        Some(Tag::Compound(map)) => !map.contains_key("min") && !map.contains_key("max"),
        Some(_) => false,
    }
}

fn exact(id: &str, want: &Tag, have: &Item) -> bool {
    let Some(value) = have.components.get(id) else {
        return false;
    };
    if id == "minecraft:custom_data" {
        // Здесь тип числа важен: компонент — сам NBT. Строка — его запись.
        return match want {
            Tag::String(text) => snbt::parse_value(text).as_ref() == Some(value),
            _ => want == value,
        };
    }
    same(want, value)
}

/// Равенство значений после декодирования: `5` и `5b` — одно число, `stone` и
/// `minecraft:stone` — один id, `"x"` и `{text:"x"}` — один компонент.
fn same(a: &Tag, b: &Tag) -> bool {
    if let (Some(a), Some(b)) = (snbt::number(a), snbt::number(b)) {
        return a == b || a as f32 == b as f32;
    }
    match (plain_text(a), plain_text(b)) {
        (Some(a), Some(b)) => return a == b || full_id(a) == full_id(b),
        (None, None) => {}
        _ => return false,
    }
    match (a, b) {
        (Tag::Compound(a), Tag::Compound(b)) => {
            let find = |key: &str| {
                b.get(key)
                    .or_else(|| b.get(&full_id(key)))
                    .or_else(|| b.get(key.strip_prefix("minecraft:")?))
            };
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| find(key).is_some_and(|other| same(value, other)))
        }
        (Tag::List(a), Tag::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        _ => a == b,
    }
}

fn plain_text(tag: &Tag) -> Option<&str> {
    match tag {
        Tag::String(text) => Some(text),
        Tag::Compound(map) if map.len() == 1 => map.get("text").and_then(Tag::as_str),
        _ => None,
    }
}

fn full_id(text: &str) -> String {
    if text.contains(':') {
        text.to_owned()
    } else {
        format!("minecraft:{text}")
    }
}

fn item_matches(plan: &PlayPlan, spec: &Tag, item: &Item) -> bool {
    let Some(spec) = spec.as_compound() else {
        return false;
    };
    if let Some(items) = spec.get("items")
        && !listed(items, &item.name, &|tag| {
            let tags = &plan.survival.item_tags;
            tags.get(tag).is_some_and(|set| set.contains(&*item.name))
        })
    {
        return false;
    }
    if let Some(count) = spec.get("count")
        && !ints(count, i64::from(item.count))
    {
        return false;
    }
    let part = |key: &str| spec.get(key).and_then(Tag::as_compound);
    part("components")
        .is_none_or(|all| all.iter().all(|(id, want)| exact(&full_id(id), want, item)))
        && part("predicates").is_none_or(|all| {
            all.iter().all(|(id, want)| {
                let id = full_id(id);
                match PARTIAL.contains(&id.as_str()) {
                    true => partial(plan, &id, want, item),
                    false => item.components.contains_key(&id),
                }
            })
        })
}

/// `HolderSet`: id, `#тег` или список id.
fn listed(set: &Tag, name: &str, tagged: &dyn Fn(&str) -> bool) -> bool {
    match set {
        Tag::String(text) => match text.strip_prefix('#') {
            Some(tag) => tagged(&full_id(tag)),
            None => full_id(text) == name,
        },
        Tag::List(list) => list.iter().any(|entry| listed(entry, name, tagged)),
        _ => false,
    }
}

/// `CollectionPredicate`: `contains`, `count` и `size`.
fn collection(spec: Option<&Tag>, all: &[Tag], test: &dyn Fn(&Tag, &Tag) -> bool) -> bool {
    let Some(spec) = spec.and_then(Tag::as_compound) else {
        return true;
    };
    let list = |key: &str| spec.get(key).and_then(Tag::as_list);
    let contains = list("contains").is_none_or(|wanted| {
        wanted
            .iter()
            .all(|want| all.iter().any(|value| test(want, value)))
    });
    let counts = list("count").is_none_or(|entries| {
        entries.iter().all(|entry| {
            let entry = entry.as_compound();
            let part = |key| entry.and_then(|entry| entry.get(key));
            let (Some(want), Some(range)) = (part("test"), part("count")) else {
                return false;
            };
            let found = all.iter().filter(|value| test(want, value)).count();
            ints(range, found as i64)
        })
    });
    contains
        && counts
        && spec
            .get("size")
            .is_none_or(|size| ints(size, all.len() as i64))
}

fn partial(plan: &PlayPlan, id: &str, want: &Tag, item: &Item) -> bool {
    let Some(value) = item.components.get(id) else {
        return false;
    };
    let empty = Compound::new();
    let spec = want.as_compound().unwrap_or(&empty);
    let have = value.as_compound().unwrap_or(&empty);
    fn list(tag: Option<&Tag>) -> &[Tag] {
        tag.and_then(Tag::as_list).map_or(&[], |list| list)
    }
    let no_tag = |_: &str| false;
    match id {
        "minecraft:damage" => {
            let damage = snbt::number(value).unwrap_or(0.0) as i64;
            let most = item.components.get("minecraft:max_damage");
            let most = most.and_then(snbt::number).unwrap_or(0.0) as i64;
            spec.get("durability")
                .is_none_or(|r| ints(r, most - damage))
                && spec.get("damage").is_none_or(|r| ints(r, damage))
        }
        "minecraft:enchantments" | "minecraft:stored_enchantments" => want
            .as_list()
            .is_some_and(|all| all.iter().all(|one| enchanted(plan, one, have))),
        "minecraft:potion_contents" => {
            let potion = have.get("potion").and_then(Tag::as_str).map(full_id);
            let base = spec.get("potions").is_none_or(|set| {
                potion
                    .as_ref()
                    .is_some_and(|potion| listed(set, potion, &no_tag))
            });
            let own = list(have.get("custom_effects"));
            let effects = item.effects.as_deref().unwrap_or(own);
            base && collection(spec.get("effects"), effects, &effect_matches)
        }
        "minecraft:custom_data" => match want {
            Tag::String(text) => {
                snbt::parse_value(text).is_some_and(|want| snbt::compare(&want, value))
            }
            _ => snbt::compare(want, value),
        },
        "minecraft:container" | "minecraft:bundle_contents" => {
            // `container` хранит `{slot, item}`, мешок — сами стопки.
            let stacks: Vec<Tag> = list(Some(value))
                .iter()
                .filter_map(|entry| {
                    let inner = entry.as_compound()?.get("item");
                    Some(inner.unwrap_or(entry).clone())
                })
                .collect();
            collection(spec.get("items"), &stacks, &|want, stack| {
                stack
                    .as_compound()
                    .is_some_and(|nbt| item_matches(plan, want, &Item::from_nbt(plan, nbt)))
            })
        }
        "minecraft:firework_explosion" => explosion(want, value),
        "minecraft:fireworks" => {
            let flight = have.get("flight_duration").and_then(snbt::number);
            let flight = flight.unwrap_or(1.0) as i64;
            collection(
                spec.get("explosions"),
                list(have.get("explosions")),
                &explosion,
            ) && spec
                .get("flight_duration")
                .is_none_or(|range| ints(range, flight))
        }
        "minecraft:writable_book_content" => {
            collection(spec.get("pages"), list(have.get("pages")), &page)
        }
        "minecraft:written_book_content" => {
            let generation = have.get("generation").and_then(snbt::number);
            let generation = generation.unwrap_or(0.0) as i64;
            let resolved = have.get("resolved").and_then(snbt::number).unwrap_or(0.0);
            let title = have.get("title").map(raw);
            spec.get("author")
                .is_none_or(|want| Some(want) == have.get("author"))
                && spec.get("title").is_none_or(|want| Some(want) == title)
                && spec
                    .get("generation")
                    .is_none_or(|range| ints(range, generation))
                && spec
                    .get("resolved")
                    .is_none_or(|want| snbt::number(want) == Some(resolved))
                && collection(spec.get("pages"), list(have.get("pages")), &page)
        }
        "minecraft:attribute_modifiers" => {
            collection(spec.get("modifiers"), list(Some(value)), &modifier)
        }
        "minecraft:trim" => ["material", "pattern"].iter().all(|key| {
            let own = have.get(*key).and_then(Tag::as_str).map(full_id);
            spec.get(*key)
                .is_none_or(|set| own.as_ref().is_some_and(|own| listed(set, own, &no_tag)))
        }),
        "minecraft:jukebox_playable" => {
            let own = value.as_str().map(full_id);
            spec.get("song")
                .is_none_or(|set| own.as_ref().is_some_and(|own| listed(set, own, &no_tag)))
        }
        "minecraft:villager/variant" => value
            .as_str()
            .is_some_and(|own| listed(want, &full_id(own), &no_tag)),
        _ => true,
    }
}

/// `EnchantmentPredicate.containedIn`.
fn enchanted(plan: &PlayPlan, spec: &Tag, have: &Compound) -> bool {
    let Some(spec) = spec.as_compound() else {
        return false;
    };
    let levels = spec.get("levels");
    let level_ok = |level: &Tag| {
        let level = snbt::number(level).unwrap_or(0.0) as i64;
        level != 0 && levels.is_none_or(|range| ints(range, level))
    };
    let Some(set) = spec.get("enchantments") else {
        return match unbounded(levels) {
            true => !have.is_empty(),
            false => have.values().any(level_ok),
        };
    };
    have.iter().any(|(name, level)| {
        let name = full_id(name);
        listed(set, &name, &|tag| {
            let tags = &plan.survival.trades.enchant_tags;
            let found = tags
                .get(tag)
                .or_else(|| tags.get(tag.strip_prefix("minecraft:")?));
            found.is_some_and(|list| list.iter().any(|entry| full_id(entry) == name))
        }) && level_ok(level)
    })
}

/// `MobEffectsPredicate.test`: описание есть именно для этого эффекта.
fn effect_matches(want: &Tag, effect: &Tag) -> bool {
    let (Some(want), Some(effect)) = (want.as_compound(), effect.as_compound()) else {
        return false;
    };
    let Some(id) = effect.get("id").and_then(Tag::as_str).map(full_id) else {
        return false;
    };
    let Some(spec) = want
        .iter()
        .find(|(key, _)| full_id(key) == id)
        .and_then(|(_, spec)| spec.as_compound())
    else {
        return false;
    };
    let own = |key: &str, default: f64| effect.get(key).and_then(snbt::number).unwrap_or(default);
    let within = |key: &str| {
        spec.get(key)
            .is_none_or(|range| ints(range, own(key, 0.0) as i64))
    };
    let flag = |key: &str, stored: &str, default: f64| {
        spec.get(key)
            .is_none_or(|want| snbt::number(want) == Some(own(stored, default)))
    };
    within("amplifier")
        && within("duration")
        && flag("ambient", "ambient", 0.0)
        && flag("visible", "show_particles", 1.0)
}

fn explosion(want: &Tag, value: &Tag) -> bool {
    let (Some(want), Some(have)) = (want.as_compound(), value.as_compound()) else {
        return false;
    };
    let flag = |key: &str| {
        let own = have.get(key).and_then(snbt::number).unwrap_or(0.0);
        want.get(key)
            .is_none_or(|flag| snbt::number(flag) == Some(own))
    };
    want.get("shape")
        .is_none_or(|w| Some(w) == have.get("shape"))
        && flag("has_twinkle")
        && flag("has_trail")
}

/// `Filterable`: `{raw: …}` или само значение.
fn raw(value: &Tag) -> &Tag {
    value
        .as_compound()
        .and_then(|map| map.get("raw"))
        .unwrap_or(value)
}

fn page(want: &Tag, value: &Tag) -> bool {
    same(want, raw(value))
}

/// `AttributeModifiersPredicate.EntryPredicate`.
fn modifier(want: &Tag, value: &Tag) -> bool {
    let (Some(want), Some(have)) = (want.as_compound(), value.as_compound()) else {
        return false;
    };
    let own = |key: &str| have.get(key).and_then(Tag::as_str);
    let id = |key: &str, stored: &str| {
        want.get(key).is_none_or(|set| {
            own(stored).is_some_and(|own| listed(set, &full_id(own), &|_: &str| false))
        })
    };
    let amount = have.get("amount").and_then(snbt::number).unwrap_or(0.0);
    let word = |key: &str, default: &str| {
        want.get(key)
            .is_none_or(|want| want.as_str() == Some(own(key).unwrap_or(default)))
    };
    id("attribute", "type")
        && id("id", "id")
        && want.get("amount").is_none_or(|r| doubles(r, amount))
        && word("operation", "add_value")
        && word("slot", "any")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(text: &str) -> Tag {
        snbt::parse_value(text).unwrap()
    }

    #[test]
    fn values_are_equal_after_decoding() {
        assert!(same(&tag("5"), &tag("5b")));
        assert!(same(&tag("stone"), &tag("\"minecraft:stone\"")));
        assert!(same(
            &tag("{sharpness:5}"),
            &tag("{\"minecraft:sharpness\":5}")
        ));
        assert!(same(&tag("\"x\""), &tag("{text:\"x\"}")));
        assert!(!same(&tag("{sharpness:5}"), &tag("{}")));
        assert!(!same(&tag("\"x\""), &tag("{text:\"x\",bold:1b}")));
    }

    #[test]
    fn ranges_take_a_number_or_bounds() {
        assert!(ints(&tag("3"), 3));
        assert!(!ints(&tag("3"), 4));
        assert!(ints(&tag("{min:2}"), 64));
        assert!(!ints(&tag("{min:2,max:5}"), 6));
        assert!(ints(&tag("{}"), -1));
    }

    #[test]
    fn collections_check_contents_counts_and_size() {
        let all = [tag("{shape:star,has_trail:1b}"), tag("{shape:burst}")];
        let ok = |spec: &str| collection(Some(&tag(spec)), &all, &explosion);
        assert!(ok("{size:2}"));
        assert!(ok("{contains:[{shape:star},{has_trail:0b}]}"));
        assert!(!ok("{contains:[{shape:creeper}]}"));
        assert!(ok("{count:[{test:{},count:{min:2}}]}"));
        assert!(!ok("{count:[{test:{shape:star},count:2}]}"));
    }

    #[test]
    fn effects_need_their_own_entry() {
        let speed = tag("{id:speed,amplifier:1b,duration:600}");
        assert!(effect_matches(&tag("{speed:{amplifier:1}}"), &speed));
        assert!(effect_matches(&tag("{speed:{visible:true}}"), &speed));
        assert!(!effect_matches(&tag("{speed:{duration:{max:1}}}"), &speed));
        assert!(!effect_matches(&tag("{haste:{}}"), &speed));
    }
}
