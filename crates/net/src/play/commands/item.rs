//! Разбор `item_stack`: `id[component=snbt,…]` в поля [`Extra`].

use super::snbt;
use chunkwake_protocol::components::{self, Extra};
use chunkwake_world::nbt::Tag;
use std::collections::HashMap;

/// Предмет команды: id, компоненты и износ, если компонент `damage` был задан.
pub struct ParsedItem {
    pub id: i32,
    pub extra: u32,
    /// `Some` — в аргументе был `minecraft:damage`. `None` — износ не фильтруем.
    pub damage: Option<i32>,
    /// Зелье из `potion_contents` (`"minecraft:water"` или `{potion:…}`).
    /// Если реестр уже знает id, он лежит в [`Extra::potion`]; иначе вызывающий
    /// собирает сырой патч.
    pub potion: Option<String>,
}

#[chunkwake_units::own_unit]
impl ParsedItem {
    /// Не затирать уже разобранное зелье сырым патчем: в нём нет цвета и эффектов.
    pub fn extra_for_potion(&self, resolve: impl FnOnce(&str) -> Option<u32>) -> u32 {
        if components::get(self.extra).potion.is_some() {
            return self.extra;
        }
        self.potion
            .as_deref()
            .and_then(resolve)
            .unwrap_or(self.extra)
    }
}

/// `minecraft:stone[minecraft:custom_name="Hi"]` → id и интернированные компоненты.
pub fn parse_item(token: &str, ids: &HashMap<String, i32>) -> Option<ParsedItem> {
    let (name, body) = split_item(token)?;
    let name = super::args::resource_name(name);
    let id = *ids.get(&name)?;
    let (extra, damage, potion) = if let Some(body) = body {
        components_of(body, ids)?
    } else {
        (Extra::default(), None, None)
    };
    Some(ParsedItem {
        id,
        extra: components::intern(extra),
        damage,
        potion,
    })
}

/// Имя и тело `[…]`, если оно есть. `{…}` после имени — тот же compound компонентов.
fn split_item(token: &str) -> Option<(&str, Option<&str>)> {
    let token = token.trim();
    if let Some(start) = token.find('[').filter(|_| token.ends_with(']')) {
        let body = &token[start + 1..token.len() - 1];
        return Some((&token[..start], Some(body)));
    }
    if let Some(start) = token.find('{').filter(|_| token.ends_with('}')) {
        return Some((&token[..start], Some(&token[start..])));
    }
    (!token.is_empty()).then_some((token, None))
}

type Parsed = (Extra, Option<i32>, Option<String>);

fn components_of(body: &str, ids: &HashMap<String, i32>) -> Option<Parsed> {
    let body = body.trim();
    if body.is_empty() {
        return Some((Extra::default(), None, None));
    }
    // Старый `{nbt}` целиком — compound компонентов, не список пар `key=value`.
    if body.starts_with('{') {
        let Tag::Compound(map) = snbt::parse_value(body)? else {
            return None;
        };
        return Some(apply_map(map.into_iter().collect(), ids));
    }
    let mut pairs = Vec::new();
    for part in split_top(body, ',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let eq = part.find('=')?;
        let key = part[..eq].trim().to_owned();
        let value = snbt::parse_value(part[eq + 1..].trim())?;
        pairs.push((key, value, part.to_owned()));
    }
    Some(apply_pairs(pairs, ids))
}

fn apply_map(pairs: Vec<(String, Tag)>, ids: &HashMap<String, i32>) -> Parsed {
    apply_pairs(
        pairs
            .into_iter()
            .map(|(k, v)| {
                let shown = format!("{k}={}", snbt::format_tag(&v));
                (k, v, shown)
            })
            .collect(),
        ids,
    )
}

fn apply_pairs(pairs: Vec<(String, Tag, String)>, ids: &HashMap<String, i32>) -> Parsed {
    let mut extra = Extra::default();
    let mut damage = None;
    let mut potion = None;
    let mut rest = Vec::new();
    for (key, value, shown) in pairs {
        if bare(&key) == "potion_contents" {
            let name = match &value {
                Tag::String(n) => Some(n.clone()),
                Tag::Compound(c) => c.get("potion").and_then(|p| match p {
                    Tag::String(n) => Some(n.clone()),
                    _ => None,
                }),
                _ => None,
            };
            potion = name.map(|n| super::args::resource_name(&n));
        }
        if !apply_one(&mut extra, &mut damage, &key, value, ids) {
            rest.push(shown);
        }
    }
    if !rest.is_empty() {
        extra.rest = Some(rest.join(","));
    }
    (extra, damage, potion)
}

/// Один компонент `set_components`. `item_name` пишется в своё поле,
/// а не в `custom_name`, как при разборе аргумента предмета.
pub(super) fn apply_component(
    extra: &mut Extra,
    damage: &mut Option<i32>,
    key: &str,
    value: Tag,
    ids: &HashMap<String, i32>,
) -> bool {
    if bare(key) == "item_name" {
        extra.item_name = Some(text_of(&value));
        return true;
    }
    apply_one(extra, damage, key, value, ids)
}

fn apply_one(
    extra: &mut Extra,
    damage: &mut Option<i32>,
    key: &str,
    value: Tag,
    ids: &HashMap<String, i32>,
) -> bool {
    match bare(key) {
        "damage" => {
            *damage = snbt::number(&value).map(|n| n.max(0.0) as i32);
            damage.is_some()
        }
        "custom_name" | "item_name" => {
            extra.custom_name = Some(text_of(&value));
            true
        }
        "lore" => {
            let Some(lines) = value.as_list() else {
                return false;
            };
            extra.lore = lines.iter().map(text_of).collect();
            true
        }
        "enchantments" => {
            extra.enchantments = levels_of(&value);
            true
        }
        "stored_enchantments" => {
            extra.stored = levels_of(&value);
            true
        }
        "banner_patterns" => {
            // Узор без пространства имён — `minecraft:`.
            let Some(layers) = value.as_list() else {
                return false;
            };
            let full: Vec<Tag> = layers
                .iter()
                .map(|l| {
                    let mut l = l.as_compound().cloned().unwrap_or_default();
                    if let Some(Tag::String(p)) = l.get("pattern")
                        && !p.contains(':')
                    {
                        let p = format!("minecraft:{p}");
                        l.insert("pattern".into(), Tag::String(p));
                    }
                    Tag::Compound(l)
                })
                .collect();
            extra.banner_patterns = crate::stack_nbt::banner_layers_from_tag(&Tag::List(full));
            extra.banner_patterns.len() == layers.len()
        }
        "base_color" => {
            let Some(name) = value.as_str() else {
                return false;
            };
            let Some(color) = chunkwake_protocol::components::DYE_COLORS
                .iter()
                .position(|&n| n == name)
            else {
                return false;
            };
            extra.base_color = Some(color as i32);
            true
        }
        "note_block_sound" => {
            let Some(sound) = value.as_str() else {
                return false;
            };
            // `ResourceLocation.parse`: без пространства имён — `minecraft:`.
            extra.note_block_sound = Some(if sound.contains(':') {
                sound.to_owned()
            } else {
                format!("minecraft:{sound}")
            });
            true
        }
        "rarity" => {
            let Some(name) = value.as_str() else {
                return false;
            };
            let Some(id) = chunkwake_protocol::components::RARITY_NAMES
                .iter()
                .position(|&n| n == name)
            else {
                return false;
            };
            extra.rarity = Some(id as u8);
            true
        }
        "lock" => {
            // `LockCode.CODEC` — предикат предмета, только compound.
            if value.as_compound().is_none() {
                return false;
            }
            extra.lock = Some(snbt::format_tag(&value));
            true
        }
        "container_loot" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let Some(Tag::String(table)) = map.get("loot_table") else {
                return false;
            };
            if let Some(seed) = map.get("seed")
                && !matches!(
                    seed,
                    Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) | Tag::Long(_)
                )
            {
                return false;
            }
            let mut map = map.clone();
            // `ResourceKey`: без пространства имён — `minecraft:`.
            let table = if table.contains(':') {
                table.clone()
            } else {
                format!("minecraft:{table}")
            };
            map.insert("loot_table".into(), Tag::String(table));
            extra.container_loot = Some(snbt::format_tag(&Tag::Compound(map)));
            true
        }
        "block_entity_data" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let Some(Tag::String(id)) = map.get("id") else {
                return false;
            };
            let id = if id.contains(':') {
                id.clone()
            } else {
                format!("minecraft:{id}")
            };
            let Some(kind) = components::block_entity_type_id(&id) else {
                return false;
            };
            let mut data = map.clone();
            data.remove("id");
            extra.block_entity_data = Some(components::BlockEntityData {
                kind,
                tag: crate::stack_nbt::compound_to_net(&data),
            });
            true
        }
        "entity_data" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let Some(Tag::String(id)) = map.get("id") else {
                return false;
            };
            let id = if id.contains(':') {
                id.clone()
            } else {
                format!("minecraft:{id}")
            };
            let Some(kind) = components::entity_type_id(&id) else {
                return false;
            };
            let mut data = map.clone();
            data.remove("id");
            extra.entity_data = Some(components::BlockEntityData {
                kind,
                tag: crate::stack_nbt::compound_to_net(&data),
            });
            true
        }
        "custom_data" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            if !map.is_empty() {
                extra.custom_data = Some(crate::stack_nbt::compound_to_net(map));
            }
            true
        }
        "unbreakable" => {
            extra.unbreakable = match &value {
                Tag::Compound(_) => true,
                other => snbt::number(other).is_some_and(|n| n != 0.0),
            };
            matches!(value, Tag::Compound(_)) || snbt::number(&value).is_some()
        }
        "dyed_color" | "map_id" => {
            let Some(n) = snbt::number(&value) else {
                return false;
            };
            let n = n as i32;
            if bare(key) == "map_id" {
                extra.map_id = Some(n);
            } else {
                extra.dyed_color = Some(n);
            }
            true
        }
        "repair_cost" => {
            let Some(n) = snbt::number(&value) else {
                return false;
            };
            extra.repair_cost = n.max(0.0) as i32;
            true
        }
        "ominous_bottle_amplifier" => {
            let Some(n) = snbt::number(&value) else {
                return false;
            };
            let n = n as i32;
            if !(0..=4).contains(&n) {
                return false;
            }
            extra.ominous_amplifier = Some(n);
            true
        }
        "block_state" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let mut pairs = Vec::new();
            for (key, entry) in map.iter() {
                let Some(text) = entry.as_str() else {
                    return false;
                };
                pairs.push((key.clone(), text.to_owned()));
            }
            extra.block_state = components::block_state_pairs(pairs);
            true
        }
        "bees" => {
            if value.as_list().is_none() {
                return false;
            }
            extra.bees = crate::stack_nbt::hive_bees_from_tag(&value);
            true
        }
        "item_model" | "tooltip_style" | "instrument" => {
            let Some(name) = value.as_str() else {
                return false;
            };
            let name = resource(name);
            match bare(key) {
                "item_model" => extra.item_model = Some(name),
                "tooltip_style" => extra.tooltip_style = Some(name),
                _ => {
                    let Some(id) = components::instrument_id(&name) else {
                        return false;
                    };
                    extra.instrument = Some(id);
                }
            }
            true
        }
        "enchantment_glint_override" => {
            let Some(n) = snbt::number(&value) else {
                return false;
            };
            extra.glint_override = Some(n != 0.0);
            true
        }
        "tooltip_display" | "hide_tooltip" => {
            if bare(key) == "hide_tooltip" {
                let Some(n) = snbt::number(&value) else {
                    return false;
                };
                extra.hide_tooltip = n != 0.0;
                return true;
            }
            let Some(map) = value.as_compound() else {
                return false;
            };
            let hidden = match map.get("hidden_components") {
                None => Vec::new(),
                Some(tag) => {
                    let Some(list) = tag.as_list() else {
                        return false;
                    };
                    if list.len() > 256 {
                        return false;
                    }
                    let mut ids = Vec::with_capacity(list.len());
                    for entry in list {
                        let Some(name) = entry.as_str() else {
                            return false;
                        };
                        let name = super::args::resource_name(name);
                        let Some(id) = components::component_type_id(&name) else {
                            return false;
                        };
                        ids.push(id);
                    }
                    components::hidden_component_ids(ids)
                }
            };
            extra.hide_tooltip = map
                .get("hide_tooltip")
                .and_then(snbt::number)
                .is_some_and(|n| n != 0.0);
            extra.keep_long_lines = map
                .get("split_lines")
                .and_then(snbt::number)
                .is_some_and(|n| n == 0.0);
            extra.hidden_components = hidden;
            true
        }
        "custom_model_data" => match crate::stack_nbt::parse_custom_model_data(&value) {
            Ok(data) => {
                extra.custom_model_data = data;
                true
            }
            Err(()) => false,
        },
        "attribute_modifiers" => {
            let Some(mods) = modifiers_of(&value) else {
                return false;
            };
            extra.attribute_modifiers = mods;
            true
        }
        "potion_contents" => apply_potion(extra, &value),
        "suspicious_stew_effects" => {
            let Some(list) = value.as_list() else {
                return false;
            };
            extra.suspicious = effect_list(list, true);
            true
        }
        "fireworks" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            extra.fireworks = Some(fireworks_of(map));
            true
        }
        "sign_text_front" | "sign_text_back" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let Some(text) = crate::stack_nbt::sign_text_from_compound(map) else {
                return false;
            };
            if bare(key) == "sign_text_back" {
                extra.sign_back = Some(text);
            } else {
                extra.sign_front = Some(text);
            }
            true
        }
        "firework_explosion" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            extra.explosion = Some(components::Explosion {
                shape: map
                    .get("shape")
                    .and_then(Tag::as_str)
                    .and_then(firework_shape)
                    .unwrap_or(0),
                colors: int_list(map.get("colors")),
                fade: int_list(map.get("fade_colors")),
                trail: map
                    .get("has_trail")
                    .and_then(snbt::number)
                    .is_some_and(|n| n != 0.0),
                twinkle: map
                    .get("has_twinkle")
                    .and_then(snbt::number)
                    .is_some_and(|n| n != 0.0),
            });
            true
        }
        "trim" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let Some(ids) = components::trim_ids(
                map.get("material").and_then(Tag::as_str).unwrap_or(""),
                map.get("pattern").and_then(Tag::as_str).unwrap_or(""),
            ) else {
                return false;
            };
            extra.trim = Some(ids);
            true
        }
        "charged_projectiles" => {
            let Some(list) = value.as_list() else {
                return false;
            };
            let mut charged = Vec::new();
            for entry in list {
                let Some(map) = entry.as_compound() else {
                    return false;
                };
                let Some(stack) = crate::stack_nbt::from_nbt(map, |name| item_id_of(ids, name))
                else {
                    return false;
                };
                charged.push(stack);
            }
            extra.charged = charged;
            true
        }
        "container" => {
            let Some(slots) = container_of(&value, ids) else {
                return false;
            };
            extra.container = slots;
            true
        }
        "bundle_contents" => {
            let Some(list) = value.as_list() else {
                return false;
            };
            if list.len() > 256 {
                return false;
            }
            let mut items = Vec::new();
            for entry in list {
                let Some(map) = entry.as_compound() else {
                    return false;
                };
                let Some(stack) = crate::stack_nbt::from_nbt(map, |name| item_id_of(ids, name))
                else {
                    return false;
                };
                items.push(stack);
            }
            extra.bundle = items;
            extra.bundle_selected = -1;
            true
        }
        "recipes" => {
            let Some(list) = value.as_list() else {
                return false;
            };
            if list.len() > 256 {
                return false;
            }
            let mut recipes = Vec::new();
            for entry in list {
                let Some(id) = entry.as_str().filter(|id| !id.is_empty()) else {
                    return false;
                };
                recipes.push(components::recipe_id(id));
            }
            extra.recipes = recipes;
            true
        }
        "profile" => {
            let Some(profile) = crate::stack_nbt::profile_from_tag(&value) else {
                return false;
            };
            extra.profile = Some(profile);
            true
        }
        "use_remainder" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let Some(stack) = crate::stack_nbt::from_nbt(map, |name| item_id_of(ids, name)) else {
                return false;
            };
            if stack.count <= 0 {
                return false;
            }
            extra.use_remainder = Some(stack);
            true
        }
        "food" => {
            let Some(food) = crate::stack_nbt::food_from_tag(&value) else {
                return false;
            };
            extra.food = Some(food);
            true
        }
        "consumable" => {
            let Some(item) = crate::stack_nbt::consumable_from_tag(&value) else {
                return false;
            };
            extra.consumable = Some(item);
            true
        }
        "use_cooldown" => {
            let Some(cool) = crate::stack_nbt::use_cooldown_from_tag(&value) else {
                return false;
            };
            extra.use_cooldown = Some(cool);
            true
        }
        "death_protection" => {
            let Some(effects) = crate::stack_nbt::death_protection_from_tag(&value) else {
                return false;
            };
            extra.death_protection = Some(effects);
            true
        }
        "tool" => {
            let Some(tool) = crate::stack_nbt::tool_from_tag(&value) else {
                return false;
            };
            extra.tool = Some(tool);
            true
        }
        "equippable" => {
            let Some(eq) = crate::stack_nbt::equippable_from_tag(&value) else {
                return false;
            };
            extra.equippable = Some(eq);
            true
        }
        "can_place_on" | "can_break" => {
            let Some(pred) = crate::stack_nbt::adventure_from_tag(&value) else {
                return false;
            };
            if bare(key) == "can_break" {
                extra.can_break = Some(pred);
            } else {
                extra.can_place_on = Some(pred);
            }
            true
        }
        "pot_decorations" => {
            let Some(sides) = crate::stack_nbt::sherds_from_tag(&value, |name| {
                ids.get(&super::args::resource_name(name)).copied()
            }) else {
                return false;
            };
            extra.pot_decorations = Some(sides);
            true
        }
        "written_book_content" | "writable_book_content" => {
            let Some(map) = value.as_compound() else {
                return false;
            };
            let book = fit_book(crate::stack_nbt::book_from_component(
                bare(key) == "written_book_content",
                map,
            ));
            extra.book_pages = Some(book.page_count());
            extra.book = Some(book);
            true
        }
        _ => false,
    }
}

fn bare(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}

fn text_of(tag: &Tag) -> String {
    crate::stack_nbt::tag_to_json(tag).to_string()
}

/// Название подписанной книги — 32 символа, страница черновика — 1024.
pub(super) fn fit_book(mut book: components::Book) -> components::Book {
    book.pages.truncate(100);
    if book.written {
        clip(&mut book.title.0, 32);
        if let Some(filtered) = book.title.1.as_mut() {
            clip(filtered, 32);
        }
    } else {
        for page in &mut book.pages {
            clip(&mut page.0, 1024);
            if let Some(filtered) = page.1.as_mut() {
                clip(filtered, 1024);
            }
        }
    }
    book
}

fn clip(text: &mut String, max: usize) {
    if text.chars().count() <= max {
        return;
    }
    let end = text
        .char_indices()
        .nth(max)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    text.truncate(end);
}

fn item_id_of(ids: &HashMap<String, i32>, name: &str) -> Option<i32> {
    ids.get(&super::args::resource_name(name)).copied()
}

/// `minecraft:container`: список `{slot, item}` как в NBT стопки.
fn container_of(
    tag: &Tag,
    ids: &HashMap<String, i32>,
) -> Option<Vec<Option<chunkwake_protocol::inventory::Stack>>> {
    let list = tag.as_list()?;
    if list.len() > 256 {
        return None;
    }
    let mut slots = Vec::new();
    for entry in list {
        let map = entry.as_compound()?;
        let index = map.get("slot").and_then(Tag::as_i64)?;
        if !(0..=255).contains(&index) {
            return None;
        }
        let item = map.get("item").and_then(Tag::as_compound)?;
        let stack = crate::stack_nbt::from_nbt(item, |name| item_id_of(ids, name))?;
        let index = index as usize;
        if slots.len() <= index {
            slots.resize(index + 1, None);
        }
        slots[index] = Some(stack);
    }
    Some(slots)
}

fn resource(name: &str) -> String {
    if name.is_empty() || name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn modifiers_of(tag: &Tag) -> Option<Vec<components::AttributeModifier>> {
    let list = tag.as_list().or_else(|| {
        tag.as_compound()
            .and_then(|map| map.get("modifiers"))
            .and_then(Tag::as_list)
    })?;
    Some(
        list.iter()
            .filter_map(Tag::as_compound)
            .filter_map(|map| {
                let attribute = map.get("type").or_else(|| map.get("attribute"))?.as_str()?;
                let amount = map.get("amount").and_then(snbt::number)?;
                Some(components::AttributeModifier {
                    attribute: resource(attribute),
                    id: map
                        .get("id")
                        .and_then(Tag::as_str)
                        .map(resource)
                        .unwrap_or_default(),
                    amount_bits: amount.to_bits(),
                    operation: map
                        .get("operation")
                        .and_then(Tag::as_str)
                        .unwrap_or("add_value")
                        .to_owned(),
                    slot: map.get("slot").and_then(Tag::as_str).map(str::to_owned),
                })
            })
            .collect(),
    )
}

fn apply_potion(extra: &mut Extra, value: &Tag) -> bool {
    match value {
        Tag::String(name) => {
            let name = resource(name);
            if let Some(id) = components::potion_id(&name) {
                extra.potion = Some(id);
            }
            true
        }
        Tag::Compound(map) => {
            if let Some(name) = map.get("potion").and_then(Tag::as_str) {
                let name = resource(name);
                if let Some(id) = components::potion_id(&name) {
                    extra.potion = Some(id);
                }
            }
            if let Some(color) = map.get("custom_color").and_then(snbt::number) {
                extra.potion_color = Some(color as i32);
            }
            if let Some(list) = map.get("custom_effects").and_then(Tag::as_list) {
                extra.potion_effects = effect_list(list, false);
            }
            true
        }
        _ => false,
    }
}

/// `stew` — `suspicious_stew_effects`: длительность по умолчанию 160, без усилителя.
fn effect_list(list: &[Tag], stew: bool) -> Vec<components::PotionEffect> {
    list.iter()
        .filter_map(Tag::as_compound)
        .filter_map(|map| {
            let name = resource(map.get("id").and_then(Tag::as_str)?);
            Some(components::PotionEffect {
                effect: components::effect_id(&name)?,
                amplifier: if stew {
                    0
                } else {
                    map.get("amplifier").and_then(snbt::number).unwrap_or(0.0) as i32
                },
                duration: map
                    .get("duration")
                    .and_then(snbt::number)
                    .unwrap_or(if stew { 160.0 } else { 0.0 }) as i32,
                ambient: !stew
                    && map
                        .get("ambient")
                        .and_then(snbt::number)
                        .is_some_and(|n| n != 0.0),
                show_particles: if stew {
                    true
                } else {
                    map.get("show_particles")
                        .and_then(snbt::number)
                        .is_some_and(|n| n != 0.0)
                },
                show_icon: if stew {
                    true
                } else {
                    map.get("show_icon")
                        .and_then(snbt::number)
                        .is_some_and(|n| n != 0.0)
                },
            })
        })
        .collect()
}

fn fireworks_of(map: &chunkwake_world::nbt::Compound) -> components::Fireworks {
    components::Fireworks {
        flight: map
            .get("flight_duration")
            .and_then(snbt::number)
            .unwrap_or(0.0) as i32,
        explosions: map
            .get("explosions")
            .and_then(Tag::as_list)
            .map(|list| {
                list.iter()
                    .filter_map(Tag::as_compound)
                    .map(|ex| components::Explosion {
                        shape: ex
                            .get("shape")
                            .and_then(Tag::as_str)
                            .and_then(firework_shape)
                            .unwrap_or(0),
                        colors: int_list(ex.get("colors")),
                        fade: int_list(ex.get("fade_colors")),
                        trail: ex
                            .get("has_trail")
                            .and_then(snbt::number)
                            .is_some_and(|n| n != 0.0),
                        twinkle: ex
                            .get("has_twinkle")
                            .and_then(snbt::number)
                            .is_some_and(|n| n != 0.0),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn firework_shape(name: &str) -> Option<u8> {
    Some(match name {
        "small_ball" => 0,
        "large_ball" => 1,
        "star" => 2,
        "creeper" => 3,
        "burst" => 4,
        _ => return None,
    })
}

fn int_list(tag: Option<&Tag>) -> Vec<i32> {
    tag.and_then(Tag::as_list)
        .map(|list| {
            list.iter()
                .filter_map(snbt::number)
                .map(|n| n as i32)
                .collect()
        })
        .unwrap_or_default()
}

fn levels_of(tag: &Tag) -> Vec<(i32, i32)> {
    let Some(map) = tag.as_compound() else {
        return Vec::new();
    };
    let levels = map.get("levels").and_then(Tag::as_compound).unwrap_or(map);
    let mut out = Vec::new();
    for (name, level) in levels {
        if name == "levels" || name == "show_in_tooltip" {
            continue;
        }
        let Some(id) = components::enchantment_id(name) else {
            continue;
        };
        let Some(level) = snbt::number(level) else {
            continue;
        };
        out.push((id, level.clamp(1.0, 255.0) as i32));
    }
    out
}

/// Делит строку по разделителю вне кавычек и скобок.
fn split_top(text: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut curly = 0i32;
    let mut square = 0i32;
    let mut quote = None::<char>;
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if c == '\\' {
                continue;
            }
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '{' => curly += 1,
            '}' => curly -= 1,
            '[' => square += 1,
            ']' => square -= 1,
            c if c == sep && curly == 0 && square == 0 => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

/// Id предметов тега `#minecraft:dirt`. `None` — такого тега нет.
pub fn tag_ids(
    tags: &chunkwake_data::world::TagMap,
    ids: &HashMap<String, i32>,
    token: &str,
) -> Option<Vec<i32>> {
    let name = token.strip_prefix('#')?;
    let name = super::args::resource_name(name);
    let set = tags.get(&name)?;
    let mut out: Vec<i32> = set
        .iter()
        .filter_map(|item| ids.get(item.as_ref()).copied())
        .collect();
    out.sort_unstable();
    out.dedup();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_name_damage_and_keeps_the_rest() {
        let ids = HashMap::from([("minecraft:stone".into(), 1)]);
        let parsed = parse_item(
            r#"minecraft:stone[minecraft:custom_name="Ada",minecraft:damage=3,minecraft:food={}]"#,
            &ids,
        )
        .unwrap();
        assert_eq!(parsed.id, 1);
        assert_eq!(parsed.damage, Some(3));
        let extra = components::get(parsed.extra);
        assert!(extra.custom_name.as_deref().unwrap().contains("Ada"));
        let food = extra.food.unwrap();
        assert_eq!(food.nutrition, 0);
        assert_eq!(food.saturation(), 0.0);
        assert!(!food.can_always_eat);
        assert!(extra.rest.is_none());
        assert_eq!(parsed.potion, None);
    }

    #[test]
    fn reads_potion_in_both_forms() {
        let ids = HashMap::from([("minecraft:potion".into(), 7)]);
        for token in [
            r#"minecraft:potion[potion_contents={potion:"minecraft:water"}]"#,
            r#"potion[minecraft:potion_contents="water"]"#,
        ] {
            let parsed = parse_item(token, &ids).unwrap();
            assert_eq!(parsed.potion.as_deref(), Some("minecraft:water"), "{token}");
        }
    }

    #[test]
    fn reads_components_the_stack_already_stores() {
        let ids = HashMap::from([("minecraft:stone".into(), 1)]);
        let parsed = parse_item(
            r#"minecraft:stone[unbreakable={},dyed_color=255,item_model="diamond",tooltip_style="x:style",enchantment_glint_override=1b,repair_cost=4,tooltip_display={hide_tooltip:1b,hidden_components:[]},custom_model_data={floats:[7f]},map_id=3,attribute_modifiers={modifiers:[{type:"attack_damage",id:"bonus",amount:1.5d,operation:"add_value",slot:"mainhand"}]},potion_contents={custom_color:99},fireworks={flight_duration:2b,explosions:[{shape:"star",colors:[1],fade_colors:[],has_trail:1b,has_twinkle:0b}]}]"#,
            &ids,
        )
        .unwrap();
        let extra = components::get(parsed.extra);
        assert!(extra.unbreakable);
        assert_eq!(extra.dyed_color, Some(255));
        assert_eq!(extra.item_model.as_deref(), Some("minecraft:diamond"));
        assert_eq!(extra.tooltip_style.as_deref(), Some("x:style"));
        assert_eq!(extra.glint_override, Some(true));
        assert_eq!(extra.repair_cost, 4);
        assert!(extra.hide_tooltip);
        assert!(extra.hidden_components.is_empty());
        assert_eq!(
            extra
                .custom_model_data
                .as_ref()
                .and_then(|data| data.legacy_int()),
            Some(7)
        );
        assert_eq!(extra.map_id, Some(3));
        assert_eq!(extra.attribute_modifiers.len(), 1);
        assert_eq!(
            extra.attribute_modifiers[0].attribute,
            "minecraft:attack_damage"
        );
        assert_eq!(
            f64::from_bits(extra.attribute_modifiers[0].amount_bits),
            1.5
        );
        assert_eq!(extra.potion_color, Some(99));
        assert!(extra.rest.is_none());
        let fw = extra.fireworks.as_ref().unwrap();
        assert_eq!(fw.flight, 2);
        assert_eq!(fw.explosions.len(), 1);
        assert_eq!(fw.explosions[0].shape, 2);
        assert!(fw.explosions[0].trail);
        assert_eq!(parsed.potion, None);
    }

    #[test]
    fn reads_nested_charged_projectiles_and_container() {
        let ids = HashMap::from([
            ("minecraft:crossbow".into(), 1),
            ("minecraft:arrow".into(), 2),
            ("minecraft:shulker_box".into(), 3),
            ("minecraft:diamond".into(), 4),
            ("minecraft:bundle".into(), 5),
        ]);
        let cross = parse_item(
            r#"minecraft:crossbow[charged_projectiles=[{id:"minecraft:arrow",count:2}]]"#,
            &ids,
        )
        .unwrap();
        let extra = components::get(cross.extra);
        assert_eq!(extra.charged.len(), 1);
        assert_eq!(extra.charged[0].item, 2);
        assert_eq!(extra.charged[0].count, 2);
        assert!(extra.rest.is_none());

        let empty = parse_item(r#"minecraft:crossbow[charged_projectiles=[]]"#, &ids).unwrap();
        let extra = components::get(empty.extra);
        assert!(extra.charged.is_empty());
        assert!(extra.rest.is_none());

        let bad = parse_item(
            r#"minecraft:crossbow[charged_projectiles=[{id:"nope"}]]"#,
            &ids,
        )
        .unwrap();
        let extra = components::get(bad.extra);
        assert!(extra.charged.is_empty());
        assert!(
            extra
                .rest
                .as_deref()
                .unwrap()
                .contains("charged_projectiles")
        );

        let box_item = parse_item(
            r#"minecraft:shulker_box[container=[{slot:0,item:{id:"diamond",count:4}},{slot:2,item:{id:"minecraft:arrow"}}]]"#,
            &ids,
        )
        .unwrap();
        let extra = components::get(box_item.extra);
        assert_eq!(extra.container.len(), 3);
        assert_eq!(extra.container[0].unwrap().item, 4);
        assert_eq!(extra.container[0].unwrap().count, 4);
        assert!(extra.container[1].is_none());
        assert_eq!(extra.container[2].unwrap().item, 2);
        assert!(extra.rest.is_none());

        let sack = parse_item(
            r#"minecraft:bundle[bundle_contents=[{id:"minecraft:diamond",count:4},{id:"minecraft:arrow"}]]"#,
            &ids,
        )
        .unwrap();
        let extra = components::get(sack.extra);
        assert_eq!(extra.bundle.len(), 2);
        assert_eq!(extra.bundle[0].item, 4);
        assert_eq!(extra.bundle[0].count, 4);
        assert_eq!(extra.bundle[1].item, 2);
        assert_eq!(extra.bundle[1].count, 1);
        assert_eq!(extra.bundle_selected, -1);
        assert!(extra.rest.is_none());
        let empty = parse_item(r#"minecraft:bundle[bundle_contents=[]]"#, &ids).unwrap();
        assert!(components::get(empty.extra).bundle.is_empty());
        let bad = parse_item(r#"minecraft:bundle[bundle_contents=[{id:"nope"}]]"#, &ids).unwrap();
        assert!(components::get(bad.extra).bundle.is_empty());
        assert!(
            components::get(bad.extra)
                .rest
                .as_deref()
                .unwrap()
                .contains("bundle_contents")
        );
    }

    #[test]
    fn knowledge_book_recipes_parse() {
        let ids = HashMap::from([("minecraft:knowledge_book".into(), 1)]);
        let book = parse_item(
            r#"minecraft:knowledge_book[recipes=["oak_planks","minecraft:stick"]]"#,
            &ids,
        )
        .unwrap();
        assert_eq!(
            components::get(book.extra).recipes,
            vec![
                "minecraft:oak_planks".to_owned(),
                "minecraft:stick".to_owned()
            ]
        );
        let empty = parse_item(r#"minecraft:knowledge_book[recipes=[]]"#, &ids).unwrap();
        assert!(components::get(empty.extra).recipes.is_empty());
        let bad = parse_item(r#"minecraft:knowledge_book[recipes=[1]]"#, &ids).unwrap();
        assert!(components::get(bad.extra).recipes.is_empty());
        assert!(
            components::get(bad.extra)
                .rest
                .as_deref()
                .unwrap()
                .contains("recipes")
        );
    }

    #[test]
    fn head_profile_parse() {
        let ids = HashMap::from([("minecraft:player_head".into(), 1)]);
        let named = parse_item(r#"minecraft:player_head[profile="Ada"]"#, &ids).unwrap();
        let profile = components::get(named.extra).profile.clone().unwrap();
        assert_eq!(profile.name.as_deref(), Some("Ada"));
        assert!(profile.id.is_none());
        let full = parse_item(
            r#"minecraft:player_head[profile={name:"Ada",id:[I;0,0,0,0],properties:[{name:"textures",value:"abc"}],model:"slim"}]"#,
            &ids,
        )
        .unwrap();
        let profile = components::get(full.extra).profile.clone().unwrap();
        assert_eq!(profile.id, Some(uuid::Uuid::nil()));
        assert_eq!(profile.properties[0].value, "abc");
        assert_eq!(profile.slim, Some(true));
        assert!(components::get(full.extra).rest.is_none());
        let bad = parse_item(r#"minecraft:player_head[profile=1]"#, &ids).unwrap();
        assert!(components::get(bad.extra).profile.is_none());
        assert!(
            components::get(bad.extra)
                .rest
                .as_deref()
                .unwrap()
                .contains("profile")
        );
    }

    #[test]
    fn pot_decorations_parse() {
        let ids = HashMap::from([
            ("minecraft:decorated_pot".into(), 1),
            ("minecraft:angler_pottery_sherd".into(), 4),
            ("minecraft:brick".into(), 5),
        ]);
        let pot = parse_item(
            r#"minecraft:decorated_pot[pot_decorations={back:"angler_pottery_sherd",left:{id:"minecraft:brick"}}]"#,
            &ids,
        )
        .unwrap();
        assert_eq!(
            components::get(pot.extra).pot_decorations,
            Some([Some(4), Some(5), None, None])
        );
        assert!(components::get(pot.extra).rest.is_none());
        let bad = parse_item(r#"minecraft:decorated_pot[pot_decorations=1]"#, &ids).unwrap();
        assert!(components::get(bad.extra).pot_decorations.is_none());
        assert!(
            components::get(bad.extra)
                .rest
                .as_deref()
                .unwrap()
                .contains("pot_decorations")
        );
    }

    #[test]
    fn reads_book_contents() {
        let ids = HashMap::from([
            ("minecraft:written_book".into(), 1),
            ("minecraft:writable_book".into(), 2),
        ]);
        let written = parse_item(
            r#"minecraft:written_book[written_book_content={pages:['{"text":"Hi"}'],title:"Diary",author:"Ada",generation:1,resolved:1b}]"#,
            &ids,
        )
        .unwrap();
        let book = components::get(written.extra).book.clone().unwrap();
        assert!(book.written);
        assert_eq!(book.title.0, "Diary");
        assert_eq!(book.author, "Ada");
        assert_eq!(book.generation, 1);
        assert!(book.resolved);
        assert!(book.pages[0].0.contains("Hi"));
        assert!(components::get(written.extra).rest.is_none());

        let draft = parse_item(
            r#"minecraft:writable_book[writable_book_content={pages:["Hello",{raw:"Hi",filtered:"H"}]}]"#,
            &ids,
        )
        .unwrap();
        let book = components::get(draft.extra).book.clone().unwrap();
        assert!(!book.written);
        assert_eq!(book.pages.len(), 2);
        assert_eq!(book.pages[0].0, "Hello");
        assert_eq!(book.pages[1].0, "Hi");
        assert_eq!(book.pages[1].1.as_deref(), Some("H"));
        assert!(components::get(draft.extra).rest.is_none());
    }

    #[test]
    fn custom_model_data_keeps_every_list() {
        let ids = HashMap::from([("minecraft:paper".into(), 1)]);
        let parsed = parse_item(
            r#"minecraft:paper[custom_model_data={floats:[1.5f,2f],flags:[1b,0b],strings:["trim"],colors:[16711680]}]"#,
            &ids,
        )
        .unwrap();
        let data = components::get(parsed.extra)
            .custom_model_data
            .clone()
            .expect("модель");
        assert_eq!(data.floats, vec![1.5f32.to_bits(), 2.0f32.to_bits()]);
        assert_eq!(data.flags, vec![true, false]);
        assert_eq!(data.strings, ["trim"]);
        assert_eq!(data.colors, vec![16_711_680]);
        assert!(components::get(parsed.extra).rest.is_none());

        let broken =
            parse_item(r#"minecraft:paper[custom_model_data={floats:"no"}]"#, &ids).unwrap();
        assert!(components::get(broken.extra).custom_model_data.is_none());
        assert!(components::get(broken.extra).rest.is_some());
    }

    #[test]
    fn tooltip_display_keeps_hidden_component_ids() {
        components::install_component_types(&HashMap::from([
            ("minecraft:enchantments".into(), 12),
            ("minecraft:lore".into(), 3),
        ]));
        let ids = HashMap::from([("minecraft:stone".into(), 1)]);
        let parsed = parse_item(
            r#"minecraft:stone[tooltip_display={hide_tooltip:0b,hidden_components:["lore","minecraft:enchantments"]}]"#,
            &ids,
        )
        .unwrap();
        let extra = components::get(parsed.extra);
        assert!(!extra.hide_tooltip);
        assert_eq!(extra.hidden_components, vec![3, 12]);
        assert!(extra.rest.is_none());

        let unknown = parse_item(
            r#"minecraft:stone[tooltip_display={hidden_components:["minecraft:nope"]}]"#,
            &ids,
        )
        .unwrap();
        assert!(components::get(unknown.extra).hidden_components.is_empty());
        assert!(components::get(unknown.extra).rest.is_some());
    }
}
