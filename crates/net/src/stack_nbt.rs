//! Стопка на диске как у ванилы (`ItemStack.CODEC`): `id`, `count` и
//! `components` — износ, чары (`{"minecraft:efficiency": 5}`), имя и описание
//! (текстовые компоненты в NBT).

use chunkwake_protocol::components::{self, Extra};
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::Value;

/// `{id, count, components}`; `None` — у предмета нет имени.
/// hex-кодирование байтов NBT для передачи через мост `world`.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

/// Обратное к [`hex`]; `None` — нечётная длина или не hex.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        out.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Some(out)
}

pub fn to_nbt(s: Stack, name: &str) -> Option<Compound> {
    // Имена вложенных стопок — из общей таблицы: без них мешок и шалкер пустели бы.
    named_nbt(s, name, &|id| {
        components::item_type_name(id).map(str::to_owned)
    })
}

/// Как [`to_nbt`], и вложенные снаряды арбалета по именам предметов.
pub fn named_nbt(
    s: Stack,
    name: &str,
    item_name: &dyn Fn(i32) -> Option<String>,
) -> Option<Compound> {
    if name.is_empty() {
        return None;
    }
    let mut c = Compound::from([
        ("DataVersion".into(), Tag::Int(5023)),
        ("id".into(), Tag::String(name.to_owned())),
        ("count".into(), Tag::Int(s.count)),
    ]);
    let mut comps = Compound::new();
    if s.damage > 0 {
        comps.insert("minecraft:damage".into(), Tag::Int(s.damage));
    }
    let e = components::get(s.extra);
    if let Some(book) = &e.book {
        let (key, tag) = book_to_tag(book);
        comps.insert(key.into(), tag);
    } else if let Some(pages) = e.book_pages {
        c.insert("chunkwake:book_pages".into(), Tag::Int(pages));
    }
    if e.repair_cost > 0 {
        comps.insert("minecraft:repair_cost".into(), Tag::Int(e.repair_cost));
    }
    if let Some(amp) = e.ominous_amplifier {
        comps.insert("minecraft:ominous_bottle_amplifier".into(), Tag::Int(amp));
    }
    if let Some(pairs) = &e.block_state {
        let mut state = Compound::new();
        for (key, value) in pairs {
            state.insert(key.clone(), Tag::String(value.clone()));
        }
        comps.insert("minecraft:block_state".into(), Tag::Compound(state));
    }
    if !e.bees.is_empty() {
        comps.insert("minecraft:bees".into(), Tag::List(bees_to_tags(&e.bees)));
    }
    if let Some(id) = e.map_id {
        comps.insert("minecraft:map_id".into(), Tag::Int(id));
    }
    if let Some((material, pattern)) = e.trim.and_then(|(m, p)| components::trim_names(m, p)) {
        comps.insert(
            "minecraft:trim".into(),
            Tag::Compound(Compound::from([
                ("material".into(), Tag::String(material.to_owned())),
                ("pattern".into(), Tag::String(pattern.to_owned())),
            ])),
        );
    }
    if !e.banner_patterns.is_empty() {
        comps.insert(
            "minecraft:banner_patterns".into(),
            banner_layers_to_tag(&e.banner_patterns),
        );
    }
    if let Some(color) = e.base_color
        && let Some(name) = components::DYE_COLORS.get(color as usize)
    {
        comps.insert(
            "minecraft:base_color".into(),
            Tag::String((*name).to_owned()),
        );
    }
    if let Some(sound) = &e.note_block_sound {
        comps.insert(
            "minecraft:note_block_sound".into(),
            Tag::String(sound.clone()),
        );
    }
    if let Some(rarity) = e.rarity
        && let Some(name) = components::RARITY_NAMES.get(rarity as usize)
    {
        comps.insert("minecraft:rarity".into(), Tag::String((*name).to_owned()));
    }
    if let Some(lock) = &e.lock
        && let Some(tag) = crate::play::commands::snbt::parse_value(lock)
    {
        comps.insert("minecraft:lock".into(), tag);
    }
    if let Some(loot) = &e.container_loot
        && let Some(tag) = crate::play::commands::snbt::parse_value(loot)
    {
        comps.insert("minecraft:container_loot".into(), tag);
    }
    if let Some(data) = &e.block_entity_data
        && let Some(block) = components::block_entity_type_name(data.kind)
        && let Some(mut c) = net_to_compound(&data.tag)
    {
        c.insert("id".into(), Tag::String(block.to_owned()));
        comps.insert("minecraft:block_entity_data".into(), Tag::Compound(c));
    }
    if let Some(data) = &e.entity_data
        && let Some(entity) = components::entity_type_name(data.kind)
        && let Some(mut c) = net_to_compound(&data.tag)
    {
        c.insert("id".into(), Tag::String(entity.to_owned()));
        comps.insert("minecraft:entity_data".into(), Tag::Compound(c));
    }
    if !e.enchantments.is_empty() {
        let levels: Compound = e
            .enchantments
            .iter()
            .filter_map(|&(id, lvl)| {
                Some((components::enchantment_name(id)?.to_owned(), Tag::Int(lvl)))
            })
            .collect();
        comps.insert("minecraft:enchantments".into(), Tag::Compound(levels));
    }
    if !e.stored.is_empty() {
        comps.insert(
            "minecraft:stored_enchantments".into(),
            Tag::Compound(levels_nbt(&e.stored)),
        );
    }
    if let Some(n) = &e.custom_name {
        comps.insert("minecraft:custom_name".into(), json_to_tag(&parse(n)));
    }
    if let Some(n) = &e.item_name {
        comps.insert("minecraft:item_name".into(), json_to_tag(&parse(n)));
    }
    if let Some(m) = &e.item_model {
        comps.insert("minecraft:item_model".into(), Tag::String(m.clone()));
    }
    if let Some(t) = &e.tooltip_style {
        comps.insert("minecraft:tooltip_style".into(), Tag::String(t.clone()));
    }
    if e.hide_tooltip || !e.hidden_components.is_empty() {
        let mut display = Compound::new();
        display.insert("hide_tooltip".into(), Tag::Byte(i8::from(e.hide_tooltip)));
        let hidden = e
            .hidden_components
            .iter()
            .filter_map(|id| components::component_type_name(*id).map(str::to_owned))
            .map(Tag::String)
            .collect();
        display.insert("hidden_components".into(), Tag::List(hidden));
        comps.insert("minecraft:tooltip_display".into(), Tag::Compound(display));
    }
    if let Some(v) = e.glint_override {
        comps.insert(
            "minecraft:enchantment_glint_override".into(),
            Tag::Byte(i8::from(v)),
        );
    }
    if !e.attribute_modifiers.is_empty() {
        let modifiers = e
            .attribute_modifiers
            .iter()
            .map(|m| {
                let mut c = Compound::new();
                c.insert("type".into(), Tag::String(m.attribute.clone()));
                c.insert("id".into(), Tag::String(m.id.clone()));
                c.insert("amount".into(), Tag::Double(f64::from_bits(m.amount_bits)));
                c.insert("operation".into(), Tag::String(m.operation.clone()));
                if let Some(slot) = &m.slot {
                    c.insert("slot".into(), Tag::String(slot.clone()));
                }
                Tag::Compound(c)
            })
            .collect();
        let mut component = Compound::new();
        component.insert("modifiers".into(), Tag::List(modifiers));
        comps.insert(
            "minecraft:attribute_modifiers".into(),
            Tag::Compound(component),
        );
    }
    if e.potion.is_some()
        || !e.potion_effects.is_empty()
        || e.potion_color.is_some()
        || e.potion_name.is_some()
    {
        let mut contents = Compound::new();
        if let Some(name) = e.potion.and_then(components::potion_name) {
            contents.insert("potion".into(), Tag::String(name.to_owned()));
        }
        if let Some(color) = e.potion_color {
            contents.insert("custom_color".into(), Tag::Int(color));
        }
        if let Some(name) = &e.potion_name {
            contents.insert("custom_name".into(), Tag::String(name.clone()));
        }
        if !e.potion_effects.is_empty() {
            let effects = e
                .potion_effects
                .iter()
                .filter_map(|effect| {
                    let id = components::effect_name(effect.effect)?;
                    let mut c = Compound::new();
                    c.insert("id".into(), Tag::String(id.to_owned()));
                    c.insert("amplifier".into(), Tag::Byte(effect.amplifier as i8));
                    c.insert("duration".into(), Tag::Int(effect.duration));
                    c.insert("ambient".into(), Tag::Byte(i8::from(effect.ambient)));
                    c.insert(
                        "show_particles".into(),
                        Tag::Byte(i8::from(effect.show_particles)),
                    );
                    c.insert("show_icon".into(), Tag::Byte(i8::from(effect.show_icon)));
                    Some(Tag::Compound(c))
                })
                .collect();
            contents.insert("custom_effects".into(), Tag::List(effects));
        }
        comps.insert("minecraft:potion_contents".into(), Tag::Compound(contents));
    }
    if !e.suspicious.is_empty() {
        // `SuspiciousStewEffects.Entry`: `id` эффекта и `duration` (по умолчанию 160).
        let effects = e
            .suspicious
            .iter()
            .filter_map(|effect| {
                let id = components::effect_name(effect.effect)?;
                let mut c = Compound::new();
                c.insert("id".into(), Tag::String(id.to_owned()));
                c.insert("duration".into(), Tag::Int(effect.duration));
                Some(Tag::Compound(c))
            })
            .collect();
        comps.insert(
            "minecraft:suspicious_stew_effects".into(),
            Tag::List(effects),
        );
    }
    if let Some(fw) = &e.fireworks {
        let mut fireworks = Compound::new();
        fireworks.insert("flight_duration".into(), Tag::Byte(fw.flight as i8));
        let explosions = fw
            .explosions
            .iter()
            .map(|ex| {
                let mut c = Compound::new();
                c.insert("shape".into(), Tag::String(firework_shape_name(ex.shape)));
                c.insert(
                    "colors".into(),
                    Tag::List(ex.colors.iter().copied().map(Tag::Int).collect()),
                );
                c.insert(
                    "fade_colors".into(),
                    Tag::List(ex.fade.iter().copied().map(Tag::Int).collect()),
                );
                c.insert("has_trail".into(), Tag::Byte(i8::from(ex.trail)));
                c.insert("has_twinkle".into(), Tag::Byte(i8::from(ex.twinkle)));
                Tag::Compound(c)
            })
            .collect();
        fireworks.insert("explosions".into(), Tag::List(explosions));
        comps.insert("minecraft:fireworks".into(), Tag::Compound(fireworks));
    }
    if let Some(ex) = &e.explosion {
        comps.insert(
            "minecraft:firework_explosion".into(),
            Tag::Compound(explosion_tag(ex)),
        );
    }
    if let Some(text) = &e.sign_front {
        comps.insert(
            "minecraft:sign_text_front".into(),
            Tag::Compound(sign_text_tag(text)),
        );
    }
    if let Some(text) = &e.sign_back {
        comps.insert(
            "minecraft:sign_text_back".into(),
            Tag::Compound(sign_text_tag(text)),
        );
    }
    if let Some(name) = e.instrument.and_then(components::instrument_name) {
        comps.insert("minecraft:instrument".into(), Tag::String(name.to_owned()));
    }
    if let Some(value) = &e.custom_model_data {
        comps.insert(
            "minecraft:custom_model_data".into(),
            Tag::Compound(custom_model_data_tag(value)),
        );
    }
    if e.unbreakable {
        // `minecraft:unbreakable` — unit-компонент: пустой compound.
        comps.insert(
            "minecraft:unbreakable".into(),
            Tag::Compound(Compound::new()),
        );
    }
    if !e.lore.is_empty() {
        let lines = e.lore.iter().map(|l| json_to_tag(&parse(l))).collect();
        comps.insert("minecraft:lore".into(), Tag::List(lines));
    }
    if !e.charged.is_empty() {
        let list = e
            .charged
            .iter()
            .filter_map(|st| {
                let name = item_name(st.item)?;
                named_nbt(*st, &name, item_name).map(Tag::Compound)
            })
            .collect();
        comps.insert("minecraft:charged_projectiles".into(), Tag::List(list));
    }
    if !e.bundle.is_empty() {
        let list = e
            .bundle
            .iter()
            .filter_map(|st| {
                let name = item_name(st.item)?;
                named_nbt(*st, &name, item_name).map(Tag::Compound)
            })
            .collect();
        comps.insert("minecraft:bundle_contents".into(), Tag::List(list));
    }
    if !e.recipes.is_empty() {
        let list = e.recipes.iter().map(|id| Tag::String(id.clone())).collect();
        comps.insert("minecraft:recipes".into(), Tag::List(list));
    }
    if let Some(profile) = &e.profile {
        comps.insert("minecraft:profile".into(), profile_tag(profile));
    }
    if let Some(sides) = e.pot_decorations
        && let Some(tag) = sherds_tag(&sides, item_name)
    {
        comps.insert("minecraft:pot_decorations".into(), tag);
    }
    if let Some(pred) = &e.can_place_on {
        comps.insert("minecraft:can_place_on".into(), adventure_tag(pred));
    }
    if let Some(pred) = &e.can_break {
        comps.insert("minecraft:can_break".into(), adventure_tag(pred));
    }
    if let Some(rest) = e.use_remainder
        && let Some(name) = item_name(rest.item)
        && let Some(item) = named_nbt(rest, &name, item_name)
    {
        comps.insert("minecraft:use_remainder".into(), Tag::Compound(item));
    }
    if let Some(body) = e.sulfur_content
        && let Some(name) = item_name(body.item)
        && let Some(item) = named_nbt(body, &name, item_name)
    {
        comps.insert("minecraft:sulfur_cube_content".into(), Tag::Compound(item));
    }
    if let Some(bytes) = &e.bucket_entity
        && let Some(tag) = net_to_compound(bytes)
    {
        comps.insert("minecraft:bucket_entity_data".into(), Tag::Compound(tag));
    }
    if let Some(food) = e.food {
        comps.insert(
            "minecraft:food".into(),
            Tag::Compound(Compound::from([
                ("nutrition".into(), Tag::Int(food.nutrition)),
                ("saturation".into(), Tag::Float(food.saturation())),
                (
                    "can_always_eat".into(),
                    Tag::Byte(i8::from(food.can_always_eat)),
                ),
            ])),
        );
    }
    if let Some(item) = &e.consumable {
        comps.insert("minecraft:consumable".into(), consumable_tag(item));
    }
    if let Some(cool) = &e.use_cooldown {
        let mut map = Compound::new();
        map.insert("seconds".into(), Tag::Float(cool.seconds()));
        if let Some(group) = &cool.group {
            map.insert("cooldown_group".into(), Tag::String(group.clone()));
        }
        comps.insert("minecraft:use_cooldown".into(), Tag::Compound(map));
    }
    if let Some(effects) = &e.death_protection {
        comps.insert(
            "minecraft:death_protection".into(),
            death_protection_tag(effects),
        );
    }
    if let Some(tool) = &e.tool {
        comps.insert("minecraft:tool".into(), tool_tag(tool));
    }
    if let Some(eq) = &e.equippable {
        comps.insert("minecraft:equippable".into(), equippable_tag(eq));
    }
    if !e.container.is_empty() {
        let list = e
            .container
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let st = (*slot)?;
                let name = item_name(st.item)?;
                let item = named_nbt(st, &name, item_name)?;
                Some(Tag::Compound(Compound::from([
                    ("slot".into(), Tag::Int(index as i32)),
                    ("item".into(), Tag::Compound(item)),
                ])))
            })
            .collect();
        comps.insert("minecraft:container".into(), Tag::List(list));
    }
    if let Some(color) = e.dyed_color {
        comps.insert("minecraft:dyed_color".into(), Tag::Int(color));
    }
    if let Some(custom) = e.custom_data.as_deref().and_then(net_to_compound) {
        comps.insert("minecraft:custom_data".into(), Tag::Compound(custom));
    }
    if let Some(v) = e.max_stack_size {
        comps.insert("minecraft:max_stack_size".into(), Tag::Int(v));
    }
    if let Some(v) = e.max_damage {
        comps.insert("minecraft:max_damage".into(), Tag::Int(v));
    }
    if let Some(v) = e.enchantable {
        let value = Compound::from([("value".into(), Tag::Int(v))]);
        comps.insert("minecraft:enchantable".into(), Tag::Compound(value));
    }
    if e.glider {
        comps.insert("minecraft:glider".into(), Tag::Compound(Compound::new()));
    }
    if let Some(types) = &e.damage_resistant {
        let types = match types.as_slice() {
            [one] => Tag::String(one.clone()),
            many => Tag::List(many.iter().cloned().map(Tag::String).collect()),
        };
        let value = Compound::from([("types".into(), types)]);
        comps.insert("minecraft:damage_resistant".into(), Tag::Compound(value));
    }
    if let Some(song) = &e.jukebox_playable {
        comps.insert(
            "minecraft:jukebox_playable".into(),
            Tag::String(song.clone()),
        );
    }
    if let Some(lodestone) = &e.lodestone {
        comps.insert(LODESTONE.into(), lodestone_tag(lodestone));
    }
    for name in &e.removed {
        comps.insert(format!("!{name}"), Tag::Compound(Compound::new()));
    }
    for (name, value) in &e.other {
        if !comps.contains_key(name)
            && let Some(tag) = crate::play::commands::snbt::parse_value(value)
        {
            comps.insert(name.clone(), tag);
        }
    }
    if !comps.is_empty() {
        c.insert("components".into(), Tag::Compound(comps));
    }
    if let Some(rest) = &e.rest {
        c.insert("chunkwake:rest".into(), Tag::String(rest.clone()));
    }
    if let Some(v) = e.map_post_processing {
        c.insert("chunkwake:map_post_processing".into(), Tag::Int(v.into()));
    }
    if let Some(tail) = &e.raw_tail {
        c.insert(
            "chunkwake:raw_tail".into(),
            Tag::Compound(Compound::from([
                ("added".into(), Tag::Int(tail.added)),
                (
                    "bytes".into(),
                    Tag::ByteArray(tail.bytes.iter().map(|&b| b as i8).collect()),
                ),
            ])),
        );
    }
    if let Some(raw) = &e.raw {
        c.insert(
            "chunkwake:component_patch".into(),
            Tag::ByteArray(raw.iter().map(|&b| b as i8).collect()),
        );
    }
    Some(c)
}

/// Обратно; неизвестные компоненты пропускаются.
pub fn from_nbt(c: &Compound, item_id: impl Fn(&str) -> Option<i32>) -> Option<Stack> {
    from_nbt_ref(c, &item_id, 0)
}

fn from_nbt_ref(c: &Compound, item_id: &dyn Fn(&str) -> Option<i32>, depth: u32) -> Option<Stack> {
    if depth > 4 {
        return None;
    }
    let item = item_id(c.get("id")?.as_str()?)?;
    let count = c.get("count").and_then(Tag::as_i64).unwrap_or(1) as i32;
    if count <= 0 {
        return None;
    }
    let mut s = Stack::new(item, count);
    let mut e = Extra {
        book_pages: c
            .get("chunkwake:book_pages")
            .and_then(Tag::as_i64)
            .map(|n| n.clamp(0, 100) as i32),
        ..Extra::default()
    };
    if let Some(Tag::Compound(m)) = c.get("components") {
        e.book = book_from_components(m);
        if let Some(book) = &e.book {
            e.book_pages = Some(book.page_count());
        }
        if e.book_pages.is_none() {
            e.book_pages = [
                "minecraft:written_book_content",
                "minecraft:writable_book_content",
            ]
            .iter()
            .find_map(|name| {
                m.get(*name)
                    .and_then(Tag::as_compound)
                    .and_then(|book| book.get("pages"))
                    .and_then(Tag::as_list)
                    .map(|pages| pages.len().clamp(1, 100) as i32)
            });
        }
        e.repair_cost = m
            .get("minecraft:repair_cost")
            .and_then(Tag::as_i64)
            .unwrap_or(0)
            .clamp(0, i32::MAX as i64) as i32;
        e.ominous_amplifier = m
            .get("minecraft:ominous_bottle_amplifier")
            .and_then(Tag::as_i64)
            .map(|v| v.clamp(0, 4) as i32);
        e.block_state = m
            .get("minecraft:block_state")
            .and_then(Tag::as_compound)
            .map(|state| {
                state
                    .iter()
                    .filter_map(|(key, value)| {
                        value.as_str().map(|text| (key.clone(), text.to_owned()))
                    })
                    .collect()
            });
        e.block_state = components::block_state_pairs(e.block_state.unwrap_or_default());
        if let Some(tag) = m.get("minecraft:bees") {
            e.bees = hive_bees_from_tag(tag);
        }
        e.map_id = m
            .get("minecraft:map_id")
            .and_then(Tag::as_i64)
            .map(|v| v as i32);
        e.dyed_color = m.get("minecraft:dyed_color").and_then(|t| match t {
            Tag::Int(v) => Some(*v),
            other => other.as_i64().map(|v| v as i32),
        });
        e.trim = m
            .get("minecraft:trim")
            .and_then(Tag::as_compound)
            .and_then(|trim| {
                components::trim_ids(
                    trim.get("material")?.as_str()?,
                    trim.get("pattern")?.as_str()?,
                )
            });
        if let Some(layers) = m.get("minecraft:banner_patterns") {
            e.banner_patterns = banner_layers_from_tag(layers);
        }
        e.base_color = m
            .get("minecraft:base_color")
            .and_then(Tag::as_str)
            .and_then(|name| {
                components::DYE_COLORS
                    .iter()
                    .position(|&c| c == name)
                    .map(|i| i as i32)
            });
        e.note_block_sound = m
            .get("minecraft:note_block_sound")
            .and_then(Tag::as_str)
            .map(str::to_owned);
        e.rarity = m
            .get("minecraft:rarity")
            .and_then(Tag::as_str)
            .and_then(|name| components::RARITY_NAMES.iter().position(|&n| n == name))
            .map(|i| i as u8);
        e.lock = m
            .get("minecraft:lock")
            .map(crate::play::commands::snbt::format_tag);
        e.container_loot = m
            .get("minecraft:container_loot")
            .map(crate::play::commands::snbt::format_tag);
        e.block_entity_data = m
            .get("minecraft:block_entity_data")
            .and_then(Tag::as_compound)
            .and_then(|c| {
                let kind = components::block_entity_type_id(c.get("id")?.as_str()?)?;
                let mut data = c.clone();
                data.remove("id");
                Some(components::BlockEntityData {
                    kind,
                    tag: compound_to_net(&data),
                })
            });
        e.entity_data = m
            .get("minecraft:entity_data")
            .and_then(Tag::as_compound)
            .and_then(|c| {
                let kind = components::entity_type_id(c.get("id")?.as_str()?)?;
                let mut data = c.clone();
                data.remove("id");
                Some(components::BlockEntityData {
                    kind,
                    tag: compound_to_net(&data),
                })
            });
        s.damage = m
            .get("minecraft:damage")
            .and_then(Tag::as_i64)
            .unwrap_or(0)
            .max(0) as i32;
        if let Some(Tag::Compound(levels)) = m.get("minecraft:enchantments") {
            for (name, lvl) in levels {
                if let (Some(id), Some(lvl)) = (components::enchantment_id(name), lvl.as_i64()) {
                    e.enchantments.push((id, lvl as i32));
                }
            }
        }
        if let Some(Tag::Compound(levels)) = m.get("minecraft:stored_enchantments") {
            e.stored = levels
                .iter()
                .filter_map(|(name, lvl)| {
                    Some((components::enchantment_id(name)?, lvl.as_i64()? as i32))
                })
                .collect();
        }
        e.custom_name = m
            .get("minecraft:custom_name")
            .map(|t| tag_to_json(t).to_string());
        e.item_name = m
            .get("minecraft:item_name")
            .map(|t| tag_to_json(t).to_string());
        e.item_model = m
            .get("minecraft:item_model")
            .and_then(Tag::as_str)
            .map(str::to_owned);
        e.tooltip_style = m
            .get("minecraft:tooltip_style")
            .and_then(Tag::as_str)
            .map(str::to_owned);
        if let Some(display) = m
            .get("minecraft:tooltip_display")
            .and_then(Tag::as_compound)
        {
            e.hide_tooltip = display
                .get("hide_tooltip")
                .and_then(Tag::as_i64)
                .is_some_and(|v| v != 0);
            e.hidden_components = display
                .get("hidden_components")
                .and_then(Tag::as_list)
                .map(|list| {
                    components::hidden_component_ids(list.iter().filter_map(|tag| {
                        let name = tag.as_str()?;
                        components::component_type_id(name)
                    }))
                })
                .unwrap_or_default();
        }
        e.glint_override = m
            .get("minecraft:enchantment_glint_override")
            .and_then(Tag::as_i64)
            .map(|v| v != 0);
        let attribute_modifiers = m.get("minecraft:attribute_modifiers").and_then(|tag| {
            tag.as_list().or_else(|| {
                tag.as_compound()
                    .and_then(|c| c.get("modifiers"))
                    .and_then(Tag::as_list)
            })
        });
        e.attribute_modifiers = attribute_modifiers
            .map(|list| {
                list.iter()
                    .filter_map(Tag::as_compound)
                    .filter_map(|c| {
                        Some(components::AttributeModifier {
                            attribute: c
                                .get("type")
                                .or_else(|| c.get("attribute"))?
                                .as_str()?
                                .to_owned(),
                            id: c.get("id").and_then(Tag::as_str).unwrap_or("").to_owned(),
                            amount_bits: tag_f64(c.get("amount")?).unwrap_or(0.0).to_bits(),
                            operation: c
                                .get("operation")
                                .and_then(Tag::as_str)
                                .unwrap_or("add_value")
                                .to_owned(),
                            slot: c.get("slot").and_then(Tag::as_str).map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let potion_contents = m
            .get("minecraft:potion_contents")
            .and_then(Tag::as_compound);
        e.potion = potion_contents
            .and_then(|c| c.get("potion"))
            .and_then(Tag::as_str)
            .and_then(components::potion_id);
        e.potion_color = potion_contents
            .and_then(|c| c.get("custom_color"))
            .and_then(Tag::as_i64)
            .map(|v| v as i32);
        e.potion_effects = potion_contents
            .and_then(|c| c.get("custom_effects"))
            .and_then(Tag::as_list)
            .map(|list| {
                list.iter()
                    .filter_map(Tag::as_compound)
                    .filter_map(|c| {
                        Some(components::PotionEffect {
                            effect: c
                                .get("id")
                                .and_then(Tag::as_str)
                                .and_then(components::effect_id)?,
                            amplifier: c.get("amplifier").and_then(Tag::as_i64).unwrap_or(0) as i32,
                            duration: c.get("duration").and_then(Tag::as_i64).unwrap_or(0) as i32,
                            ambient: c
                                .get("ambient")
                                .and_then(Tag::as_i64)
                                .is_some_and(|v| v != 0),
                            show_particles: c
                                .get("show_particles")
                                .and_then(Tag::as_i64)
                                .is_some_and(|v| v != 0),
                            show_icon: c
                                .get("show_icon")
                                .and_then(Tag::as_i64)
                                .is_some_and(|v| v != 0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        e.suspicious = m
            .get("minecraft:suspicious_stew_effects")
            .and_then(Tag::as_list)
            .map(|list| {
                list.iter()
                    .filter_map(Tag::as_compound)
                    .filter_map(|c| {
                        Some(components::PotionEffect {
                            effect: c
                                .get("id")
                                .and_then(Tag::as_str)
                                .and_then(components::effect_id)?,
                            amplifier: 0,
                            duration: c.get("duration").and_then(Tag::as_i64).unwrap_or(160) as i32,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        e.fireworks = m
            .get("minecraft:fireworks")
            .and_then(Tag::as_compound)
            .map(|c| components::Fireworks {
                flight: c.get("flight_duration").and_then(Tag::as_i64).unwrap_or(0) as i32,
                explosions: c
                    .get("explosions")
                    .and_then(Tag::as_list)
                    .map(|list| {
                        list.iter()
                            .filter_map(Tag::as_compound)
                            .filter_map(explosion_from_compound)
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        e.explosion = m
            .get("minecraft:firework_explosion")
            .and_then(Tag::as_compound)
            .and_then(explosion_from_compound);
        e.sign_front = m
            .get("minecraft:sign_text_front")
            .and_then(Tag::as_compound)
            .and_then(sign_text_from_compound);
        e.sign_back = m
            .get("minecraft:sign_text_back")
            .and_then(Tag::as_compound)
            .and_then(sign_text_from_compound);
        e.instrument = m
            .get("minecraft:instrument")
            .and_then(Tag::as_str)
            .and_then(components::instrument_id);
        e.custom_model_data = m
            .get("minecraft:custom_model_data")
            .and_then(|tag| parse_custom_model_data(tag).ok())
            .flatten();
        e.unbreakable = m.contains_key("minecraft:unbreakable");
        if let Some(lines) = m.get("minecraft:lore").and_then(Tag::as_list) {
            e.lore = lines.iter().map(|t| tag_to_json(t).to_string()).collect();
        }
        let int = |key: &str| m.get(key).and_then(Tag::as_i64).map(|v| v as i32);
        e.max_stack_size = int("minecraft:max_stack_size").map(|v| v.clamp(1, 99));
        e.max_damage = int("minecraft:max_damage").map(|v| v.max(1));
        e.enchantable = m
            .get("minecraft:enchantable")
            .and_then(Tag::as_compound)
            .and_then(|c| c.get("value"))
            .and_then(Tag::as_i64)
            .map(|v| v as i32);
        e.glider = m.contains_key("minecraft:glider");
        e.damage_resistant = m
            .get("minecraft:damage_resistant")
            .and_then(Tag::as_compound)
            .and_then(|c| c.get("types"))
            .and_then(|types| match types {
                Tag::String(one) => Some(vec![one.clone()]),
                Tag::List(list) => list.iter().map(|t| t.as_str().map(str::to_owned)).collect(),
                _ => None,
            });
        e.jukebox_playable = m
            .get("minecraft:jukebox_playable")
            .and_then(Tag::as_str)
            .map(str::to_owned);
        e.lodestone = m.get(LODESTONE).and_then(lodestone_from_tag);
        e.potion_name = m
            .get("minecraft:potion_contents")
            .and_then(Tag::as_compound)
            .and_then(|c| c.get("custom_name"))
            .and_then(Tag::as_str)
            .map(str::to_owned);
        e.custom_data = m
            .get("minecraft:custom_data")
            .and_then(Tag::as_compound)
            .filter(|c| !c.is_empty())
            .map(compound_to_net);
        if let Some(list) = m
            .get("minecraft:charged_projectiles")
            .and_then(Tag::as_list)
        {
            e.charged = list
                .iter()
                .filter_map(|t| from_nbt_ref(t.as_compound()?, item_id, depth + 1))
                .collect();
        }
        if let Some(list) = m.get("minecraft:bundle_contents").and_then(Tag::as_list) {
            let mut items = Vec::new();
            let mut ok = true;
            for entry in list.iter().take(256) {
                match entry
                    .as_compound()
                    .and_then(|item| from_nbt_ref(item, item_id, depth + 1))
                {
                    Some(stack) => items.push(stack),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                e.bundle = items;
                e.bundle_selected = -1;
            }
        }
        if let Some(list) = m.get("minecraft:recipes").and_then(Tag::as_list)
            && list.len() <= 256
            && list
                .iter()
                .all(|entry| entry.as_str().is_some_and(|id| !id.is_empty()))
        {
            e.recipes = list
                .iter()
                .filter_map(Tag::as_str)
                .map(components::recipe_id)
                .collect();
        }
        if let Some(tag) = m.get("minecraft:profile")
            && let Some(profile) = profile_from_tag(tag)
        {
            e.profile = Some(profile);
        }
        if let Some(tag) = m.get("minecraft:pot_decorations")
            && let Some(sides) = sherds_from_tag(tag, item_id)
        {
            e.pot_decorations = Some(sides);
        }
        if let Some(tag) = m.get("minecraft:can_place_on")
            && let Some(pred) = adventure_from_tag(tag)
        {
            e.can_place_on = Some(pred);
        }
        if let Some(tag) = m.get("minecraft:can_break")
            && let Some(pred) = adventure_from_tag(tag)
        {
            e.can_break = Some(pred);
        }
        if let Some(tag) = m.get("minecraft:use_remainder").and_then(Tag::as_compound)
            && let Some(rest) = from_nbt_ref(tag, item_id, depth + 1)
            && rest.count > 0
        {
            e.use_remainder = Some(rest);
        }
        if let Some(tag) = m
            .get("minecraft:sulfur_cube_content")
            .and_then(Tag::as_compound)
            && let Some(body) = from_nbt_ref(tag, item_id, depth + 1)
            && body.count > 0
        {
            e.sulfur_content = Some(body);
        }
        if let Some(tag) = m
            .get("minecraft:bucket_entity_data")
            .and_then(Tag::as_compound)
        {
            e.bucket_entity = Some(compound_to_net(tag));
        }
        if let Some(tag) = m.get("minecraft:food")
            && let Some(food) = food_from_tag(tag)
        {
            e.food = Some(food);
        }
        if let Some(tag) = m.get("minecraft:consumable")
            && let Some(item) = consumable_from_tag(tag)
        {
            e.consumable = Some(item);
        }
        if let Some(tag) = m.get("minecraft:use_cooldown")
            && let Some(cool) = use_cooldown_from_tag(tag)
        {
            e.use_cooldown = Some(cool);
        }
        if let Some(tag) = m.get("minecraft:death_protection")
            && let Some(effects) = death_protection_from_tag(tag)
        {
            e.death_protection = Some(effects);
        }
        if let Some(tag) = m.get("minecraft:tool")
            && let Some(tool) = tool_from_tag(tag)
        {
            e.tool = Some(tool);
        }
        if let Some(tag) = m.get("minecraft:equippable")
            && let Some(eq) = equippable_from_tag(tag)
        {
            e.equippable = Some(eq);
        }
        if let Some(list) = m.get("minecraft:container").and_then(Tag::as_list) {
            for entry in list.iter().take(256) {
                let Some(slot) = entry.as_compound() else {
                    continue;
                };
                let Some(index) = slot.get("slot").and_then(Tag::as_i64) else {
                    continue;
                };
                if !(0..=255).contains(&index) {
                    continue;
                }
                let Some(stack) = slot
                    .get("item")
                    .and_then(Tag::as_compound)
                    .and_then(|item| from_nbt_ref(item, item_id, depth + 1))
                else {
                    continue;
                };
                let index = index as usize;
                if e.container.len() <= index {
                    e.container.resize(index + 1, None);
                }
                e.container[index] = Some(stack);
            }
        }
        for (key, tag) in m {
            if let Some(name) = key.strip_prefix('!') {
                e.removed.push(name.to_owned());
                continue;
            }
            // Непонятый или не разобранный компонент храним как есть.
            let lost = match key.as_str() {
                "minecraft:can_place_on" => e.can_place_on.is_none(),
                "minecraft:can_break" => e.can_break.is_none(),
                "minecraft:consumable" => e.consumable.is_none(),
                "minecraft:death_protection" => e.death_protection.is_none(),
                "minecraft:tool" => e.tool.is_none(),
                "minecraft:equippable" => e.equippable.is_none(),
                "minecraft:profile" => e.profile.is_none(),
                "minecraft:jukebox_playable" => e.jukebox_playable.is_none(),
                "minecraft:damage_resistant" => e.damage_resistant.is_none(),
                "minecraft:use_cooldown" => e.use_cooldown.is_none(),
                LODESTONE => e.lodestone.is_none(),
                name => !KNOWN_COMPONENTS.contains(&name),
            };
            if lost {
                e.other
                    .push((key.clone(), crate::play::commands::snbt::format_tag(tag)));
            }
        }
    }
    e.rest = c
        .get("chunkwake:rest")
        .and_then(Tag::as_str)
        .map(str::to_owned);
    e.map_post_processing = c
        .get("chunkwake:map_post_processing")
        .and_then(Tag::as_i64)
        .map(|v| v.clamp(0, 1) as u8);
    e.raw_tail = c
        .get("chunkwake:raw_tail")
        .and_then(Tag::as_compound)
        .and_then(|tail| {
            Some(components::RawTail {
                added: tail.get("added")?.as_i64()? as i32,
                bytes: tail
                    .get("bytes")?
                    .as_byte_array()?
                    .iter()
                    .map(|&x| x as u8)
                    .collect(),
            })
        });
    e.raw = c
        .get("chunkwake:component_patch")
        .and_then(Tag::as_byte_array)
        .map(|b| b.iter().map(|&x| x as u8).collect());
    s.extra = components::intern(e);
    Some(s)
}

/// `Filterable.codec`: всегда полной записью `{raw, filtered?}`.
fn filterable_tag(v: &components::Filterable, value: &dyn Fn(&str) -> Tag) -> Tag {
    let mut c = Compound::from([("raw".into(), value(&v.0))]);
    if let Some(f) = &v.1 {
        c.insert("filtered".into(), value(f));
    }
    Tag::Compound(c)
}

/// Обратно; принимает и голое значение (`Filterable.passThrough`).
fn filterable_from(
    t: &Tag,
    value: &dyn Fn(&Tag) -> Option<String>,
) -> Option<components::Filterable> {
    match t {
        Tag::Compound(c) if c.contains_key("raw") => {
            Some((value(c.get("raw")?)?, c.get("filtered").and_then(value)))
        }
        other => Some((value(other)?, None)),
    }
}

/// Компонент книги на диске: страницы подписанной — JSON строкой
/// (`ComponentSerialization.flatRestrictedCodec`).
fn book_to_tag(b: &components::Book) -> (&'static str, Tag) {
    let string = |s: &str| Tag::String(s.to_owned());
    let pages = Tag::List(b.pages.iter().map(|p| filterable_tag(p, &string)).collect());
    let mut c = Compound::new();
    if !b.pages.is_empty() {
        c.insert("pages".into(), pages);
    }
    if !b.written {
        return ("minecraft:writable_book_content", Tag::Compound(c));
    }
    c.insert("title".into(), filterable_tag(&b.title, &string));
    c.insert("author".into(), Tag::String(b.author.clone()));
    if b.generation != 0 {
        c.insert("generation".into(), Tag::Int(b.generation));
    }
    if b.resolved {
        c.insert("resolved".into(), Tag::Byte(1));
    }
    ("minecraft:written_book_content", Tag::Compound(c))
}

/// Книга из `components`: подписанная важнее черновой.
fn book_from_components(m: &Compound) -> Option<components::Book> {
    if let Some(c) = m
        .get("minecraft:written_book_content")
        .and_then(Tag::as_compound)
    {
        return Some(book_from_component(true, c));
    }
    let c = m.get("minecraft:writable_book_content")?.as_compound()?;
    Some(book_from_component(false, c))
}

/// Один компонент `written_book_content` или `writable_book_content`.
pub fn book_from_component(written: bool, c: &Compound) -> components::Book {
    let string = |t: &Tag| t.as_str().map(str::to_owned);
    // Страница подписанной: JSON строкой или текстовым компонентом NBT.
    let text = |t: &Tag| match t {
        Tag::String(s) => Some(
            serde_json::from_str::<Value>(s)
                .unwrap_or_else(|_| Value::String(s.clone()))
                .to_string(),
        ),
        other => Some(tag_to_json(other).to_string()),
    };
    let pages = |value: &dyn Fn(&Tag) -> Option<String>| {
        c.get("pages")
            .and_then(Tag::as_list)
            .map(|l| {
                l.iter()
                    .take(100)
                    .filter_map(|p| filterable_from(p, value))
                    .collect()
            })
            .unwrap_or_default()
    };
    if written {
        components::Book {
            written: true,
            pages: pages(&text),
            title: c
                .get("title")
                .and_then(|t| filterable_from(t, &string))
                .unwrap_or_default(),
            author: c
                .get("author")
                .and_then(Tag::as_str)
                .unwrap_or_default()
                .to_owned(),
            generation: c
                .get("generation")
                .and_then(Tag::as_i64)
                .unwrap_or(0)
                .clamp(0, 3) as i32,
            resolved: c.get("resolved").and_then(Tag::as_i64).unwrap_or(0) != 0,
        }
    } else {
        components::Book::writable(pages(&string))
    }
}

/// Книга для моста: страницы черновой — строки, подписанной — JSON компонентов.
fn book_to_json(b: &components::Book) -> Value {
    let pages: Vec<Value> = b
        .pages
        .iter()
        .map(|(raw, _)| {
            if b.written {
                parse(raw)
            } else {
                Value::String(raw.clone())
            }
        })
        .collect();
    let mut j = serde_json::json!({"written": b.written, "pages": pages});
    if b.written {
        j["title"] = b.title.0.clone().into();
        j["author"] = b.author.clone().into();
        j["generation"] = b.generation.into();
        j["resolved"] = b.resolved.into();
    }
    j
}

fn book_from_json(j: &Value) -> Option<components::Book> {
    let written = j.get("written")?.as_bool()?;
    let pages = j
        .get("pages")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .take(100)
                .map(|p| {
                    let text = match p {
                        Value::String(s) if !written => s.clone(),
                        other => other.to_string(),
                    };
                    (text, None)
                })
                .collect()
        })
        .unwrap_or_default();
    Some(components::Book {
        written,
        pages,
        title: (
            j.get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            None,
        ),
        author: j
            .get("author")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        generation: j
            .get("generation")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, 3) as i32,
        resolved: j.get("resolved").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// NBT-предикат в JSON для моста плагинов (и обратно).
fn snbt_to_json(text: &str) -> Option<Value> {
    crate::play::commands::snbt::parse_value(text).map(|tag| tag_to_json(&tag))
}

fn json_to_snbt(value: &Value) -> String {
    crate::play::commands::snbt::format_tag(&json_to_tag(value))
}

fn animation_id(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "none" => 0,
        "eat" => 1,
        "drink" => 2,
        "block" => 3,
        "bow" => 4,
        "trident" => 5,
        "crossbow" => 6,
        "spyglass" => 7,
        "toot_horn" => 8,
        "brush" => 9,
        "bundle" => 10,
        "spear" => 11,
        _ => return None,
    })
}

fn animation_name(id: u8) -> &'static str {
    match id {
        0 => "none",
        1 => "eat",
        2 => "drink",
        3 => "block",
        4 => "bow",
        5 => "trident",
        6 => "crossbow",
        7 => "spyglass",
        8 => "toot_horn",
        9 => "brush",
        10 => "bundle",
        11 => "spear",
        _ => "eat",
    }
}

fn sound_name_of(tag: &Tag) -> Option<String> {
    let raw = match tag {
        Tag::String(text) => text.as_str(),
        Tag::Compound(map) => map.get("sound_id").and_then(Tag::as_str)?,
        _ => return None,
    };
    Some(crate::play::commands::args::resource_name(raw))
}

fn status_from_tag(tag: &Tag) -> Option<components::PotionEffect> {
    let map = tag.as_compound()?;
    let name = map.get("id").and_then(Tag::as_str)?;
    Some(components::PotionEffect {
        effect: components::effect_id(&crate::play::commands::args::resource_name(name))?,
        amplifier: map.get("amplifier").and_then(Tag::as_i64).unwrap_or(0) as i32,
        duration: map.get("duration").and_then(Tag::as_i64).unwrap_or(0) as i32,
        ambient: map
            .get("ambient")
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0),
        show_particles: map
            .get("show_particles")
            .and_then(Tag::as_i64)
            .is_none_or(|v| v != 0),
        show_icon: map
            .get("show_icon")
            .and_then(Tag::as_i64)
            .is_none_or(|v| v != 0),
    })
}

fn effect_token(text: &str) -> String {
    if let Some(tag) = text.strip_prefix('#') {
        format!("#{}", crate::play::commands::args::resource_name(tag))
    } else {
        crate::play::commands::args::resource_name(text)
    }
}

fn remove_names(tag: &Tag) -> Option<Vec<String>> {
    match tag {
        Tag::String(text) => Some(vec![effect_token(text)]),
        Tag::List(list) => {
            let mut names = Vec::new();
            for entry in list {
                let text = entry.as_str()?;
                names.push(effect_token(text));
            }
            let tags = names.iter().filter(|name| name.starts_with('#')).count();
            if tags > 0 && (tags != 1 || names.len() != 1) {
                return None;
            }
            Some(names)
        }
        _ => None,
    }
}

fn consume_effect_from_tag(tag: &Tag) -> Option<components::ConsumeFx> {
    let map = tag.as_compound()?;
    let kind_name = map.get("type").and_then(Tag::as_str).unwrap_or("");
    let bare = kind_name.strip_prefix("minecraft:").unwrap_or(kind_name);
    let mut effect = components::ConsumeFx {
        kind: 0,
        probability_bits: 1.0f32.to_bits(),
        apply: Vec::new(),
        remove: Vec::new(),
        sound: None,
        diameter_bits: 16.0f32.to_bits(),
        directional: true,
    };
    match bare {
        "apply_effects" => {
            effect.kind = components::ConsumeFx::APPLY;
            let list = map.get("effects").and_then(Tag::as_list)?;
            for entry in list {
                effect.apply.push(status_from_tag(entry)?);
            }
            if let Some(value) = map.get("probability") {
                let n = crate::play::commands::snbt::number(value)? as f32;
                if !n.is_finite() {
                    return None;
                }
                effect.probability_bits = n.to_bits();
            }
        }
        "remove_effects" => {
            effect.kind = components::ConsumeFx::REMOVE;
            effect.remove = remove_names(map.get("effects")?)?;
        }
        "clear_all_effects" => effect.kind = components::ConsumeFx::CLEAR,
        "teleport_randomly" => {
            effect.kind = components::ConsumeFx::TELEPORT;
            if let Some(value) = map.get("diameter") {
                let n = crate::play::commands::snbt::number(value)? as f32;
                if !n.is_finite() || n <= 0.0 {
                    return None;
                }
                effect.diameter_bits = n.to_bits();
            }
            if let Some(value) = map.get("directional_particles") {
                effect.directional = crate::play::commands::snbt::number(value)? != 0.0;
            }
        }
        "play_sound" => {
            effect.kind = components::ConsumeFx::SOUND;
            let name = sound_name_of(map.get("sound")?)?;
            effect.sound = (name != components::Consumable::DEFAULT_SOUND).then_some(name);
        }
        _ => return None,
    }
    Some(effect)
}

fn consumable_tag(item: &components::Consumable) -> Tag {
    let mut map = Compound::new();
    map.insert("consume_seconds".into(), Tag::Float(item.seconds()));
    map.insert(
        "animation".into(),
        Tag::String(animation_name(item.animation).into()),
    );
    map.insert("sound".into(), Tag::String(item.sound_name().into()));
    map.insert(
        "has_consume_particles".into(),
        Tag::Byte(i8::from(item.particles)),
    );
    let effects = item.effects.iter().map(consume_effect_tag).collect();
    map.insert("on_consume_effects".into(), Tag::List(effects));
    Tag::Compound(map)
}

fn consume_effect_tag(effect: &components::ConsumeFx) -> Tag {
    let mut map = Compound::new();
    let kind = match effect.kind {
        components::ConsumeFx::REMOVE => "remove_effects",
        components::ConsumeFx::CLEAR => "clear_all_effects",
        components::ConsumeFx::TELEPORT => "teleport_randomly",
        components::ConsumeFx::SOUND => "play_sound",
        _ => "apply_effects",
    };
    map.insert("type".into(), Tag::String(format!("minecraft:{kind}")));
    match effect.kind {
        components::ConsumeFx::APPLY => {
            let list = effect
                .apply
                .iter()
                .filter_map(|status| {
                    let name = components::effect_name(status.effect)?;
                    Some(Tag::Compound(Compound::from([
                        ("id".into(), Tag::String(name.into())),
                        ("amplifier".into(), Tag::Int(status.amplifier)),
                        ("duration".into(), Tag::Int(status.duration)),
                        ("ambient".into(), Tag::Byte(i8::from(status.ambient))),
                        (
                            "show_particles".into(),
                            Tag::Byte(i8::from(status.show_particles)),
                        ),
                        ("show_icon".into(), Tag::Byte(i8::from(status.show_icon))),
                    ])))
                })
                .collect();
            map.insert("effects".into(), Tag::List(list));
            map.insert("probability".into(), Tag::Float(effect.probability()));
        }
        components::ConsumeFx::REMOVE => {
            let list = effect.remove.iter().cloned().map(Tag::String).collect();
            map.insert("effects".into(), Tag::List(list));
        }
        components::ConsumeFx::TELEPORT => {
            map.insert("diameter".into(), Tag::Float(effect.diameter()));
            map.insert(
                "directional_particles".into(),
                Tag::Byte(i8::from(effect.directional)),
            );
        }
        components::ConsumeFx::SOUND => {
            map.insert(
                "sound".into(),
                Tag::String(
                    effect
                        .sound
                        .clone()
                        .unwrap_or_else(|| components::Consumable::DEFAULT_SOUND.into()),
                ),
            );
        }
        _ => {}
    }
    Tag::Compound(map)
}

fn flag(map: &Compound, key: &str, default: bool) -> Option<bool> {
    match map.get(key) {
        None => Some(default),
        Some(value) => Some(crate::play::commands::snbt::number(value)? != 0.0),
    }
}

fn optional_sound(map: &Compound, key: &str, default: &str) -> Option<Option<String>> {
    match map.get(key) {
        None => Some(None),
        Some(value) => {
            let name = sound_name_of(value)?;
            Some((name != default).then_some(name))
        }
    }
}

/// `minecraft:equippable`. Без `slot` — `None`.
pub(crate) fn equippable_from_tag(tag: &Tag) -> Option<components::Equippable> {
    let map = tag.as_compound()?;
    let slot_name = map.get("slot").and_then(Tag::as_str)?;
    let slot = components::equipment_slot_id(slot_name)?;
    let allowed = match map.get("allowed_entities") {
        None => None,
        Some(value) => Some(block_set_from_tag(value)?),
    };
    Some(components::Equippable {
        slot,
        equip_sound: optional_sound(
            map,
            "equip_sound",
            components::Equippable::DEFAULT_EQUIP_SOUND,
        )?,
        asset: match map.get("asset_id") {
            None => None,
            Some(value) => Some(crate::play::commands::args::resource_name(value.as_str()?)),
        },
        camera_overlay: match map.get("camera_overlay") {
            None => None,
            Some(value) => Some(crate::play::commands::args::resource_name(value.as_str()?)),
        },
        allowed,
        dispensable: flag(map, "dispensable", true)?,
        swappable: flag(map, "swappable", true)?,
        damage_on_hurt: flag(map, "damage_on_hurt", true)?,
        equip_on_interact: flag(map, "equip_on_interact", false)?,
        can_be_sheared: flag(map, "can_be_sheared", false)?,
        shearing_sound: optional_sound(
            map,
            "shearing_sound",
            components::Equippable::DEFAULT_SHEAR_SOUND,
        )?,
    })
}

fn equippable_tag(eq: &components::Equippable) -> Tag {
    let mut map = Compound::new();
    map.insert(
        "slot".into(),
        Tag::String(
            components::equipment_slot_name(eq.slot)
                .unwrap_or("mainhand")
                .into(),
        ),
    );
    map.insert(
        "equip_sound".into(),
        Tag::String(eq.equip_sound_name().into()),
    );
    if let Some(asset) = &eq.asset {
        map.insert("asset_id".into(), Tag::String(asset.clone()));
    }
    if let Some(overlay) = &eq.camera_overlay {
        map.insert("camera_overlay".into(), Tag::String(overlay.clone()));
    }
    if let Some(allowed) = &eq.allowed {
        map.insert("allowed_entities".into(), block_set_tag(allowed));
    }
    map.insert("dispensable".into(), Tag::Byte(i8::from(eq.dispensable)));
    map.insert("swappable".into(), Tag::Byte(i8::from(eq.swappable)));
    map.insert(
        "damage_on_hurt".into(),
        Tag::Byte(i8::from(eq.damage_on_hurt)),
    );
    map.insert(
        "equip_on_interact".into(),
        Tag::Byte(i8::from(eq.equip_on_interact)),
    );
    map.insert(
        "can_be_sheared".into(),
        Tag::Byte(i8::from(eq.can_be_sheared)),
    );
    map.insert(
        "shearing_sound".into(),
        Tag::String(eq.shearing_sound_name().into()),
    );
    Tag::Compound(map)
}

fn equippable_line(eq: &components::Equippable) -> Value {
    serde_json::json!({
        "slot": eq.slot,
        "equip_sound": eq.equip_sound,
        "asset": eq.asset,
        "camera_overlay": eq.camera_overlay,
        "allowed": eq.allowed.as_ref().map(block_set_line),
        "dispensable": eq.dispensable,
        "swappable": eq.swappable,
        "damage_on_hurt": eq.damage_on_hurt,
        "equip_on_interact": eq.equip_on_interact,
        "can_be_sheared": eq.can_be_sheared,
        "shearing_sound": eq.shearing_sound,
    })
}

fn equippable_from_line(value: &Value) -> Option<components::Equippable> {
    let slot = value.get("slot").and_then(Value::as_u64)?;
    if slot > 7 {
        return None;
    }
    let text = |key| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let allowed = match value.get("allowed") {
        None | Some(Value::Null) => None,
        Some(body) => Some(block_set_from_line(body)?),
    };
    Some(components::Equippable {
        slot: slot as u8,
        equip_sound: text("equip_sound"),
        asset: text("asset"),
        camera_overlay: text("camera_overlay"),
        allowed,
        dispensable: value
            .get("dispensable")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        swappable: value
            .get("swappable")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        damage_on_hurt: value
            .get("damage_on_hurt")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        equip_on_interact: value
            .get("equip_on_interact")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        can_be_sheared: value
            .get("can_be_sheared")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        shearing_sound: text("shearing_sound"),
    })
}

/// `minecraft:tool`. Без списка `rules` — `None`.
pub(crate) fn tool_from_tag(tag: &Tag) -> Option<components::ItemTool> {
    let map = tag.as_compound()?;
    let mut rules = Vec::new();
    for entry in map.get("rules")?.as_list()? {
        let rule = entry.as_compound()?;
        let blocks = block_set_from_tag(rule.get("blocks")?)?;
        let speed_bits = match rule.get("speed") {
            None => None,
            Some(value) => {
                let speed = crate::play::commands::snbt::number(value)? as f32;
                if !speed.is_finite() || speed < 0.0 {
                    return None;
                }
                Some(speed.to_bits())
            }
        };
        let correct = match rule.get("correct_for_drops") {
            None => None,
            Some(value) => Some(crate::play::commands::snbt::number(value)? != 0.0),
        };
        rules.push(components::ItemToolRule {
            blocks,
            speed_bits,
            correct,
        });
    }
    let default_speed = match map.get("default_mining_speed") {
        None => 1.0,
        Some(value) => {
            let speed = crate::play::commands::snbt::number(value)? as f32;
            if !speed.is_finite() || speed < 0.0 {
                return None;
            }
            speed
        }
    };
    let damage_per_block = match map.get("damage_per_block") {
        None => 1,
        Some(value) => {
            let damage = crate::play::commands::snbt::number(value)?;
            if damage < 0.0 || damage > i32::MAX as f64 {
                return None;
            }
            damage as i32
        }
    };
    let creative = match map.get("can_destroy_blocks_in_creative") {
        None => true,
        Some(value) => crate::play::commands::snbt::number(value)? != 0.0,
    };
    Some(components::ItemTool {
        default_speed_bits: default_speed.to_bits(),
        damage_per_block,
        creative,
        rules,
    })
}

fn tool_tag(tool: &components::ItemTool) -> Tag {
    let rules = tool
        .rules
        .iter()
        .map(|rule| {
            let mut map = Compound::new();
            map.insert("blocks".into(), block_set_tag(&rule.blocks));
            if let Some(bits) = rule.speed_bits {
                map.insert("speed".into(), Tag::Float(f32::from_bits(bits)));
            }
            if let Some(correct) = rule.correct {
                map.insert("correct_for_drops".into(), Tag::Byte(i8::from(correct)));
            }
            Tag::Compound(map)
        })
        .collect();
    let mut map = Compound::new();
    map.insert("rules".into(), Tag::List(rules));
    map.insert(
        "default_mining_speed".into(),
        Tag::Float(f32::from_bits(tool.default_speed_bits)),
    );
    map.insert("damage_per_block".into(), Tag::Int(tool.damage_per_block));
    map.insert(
        "can_destroy_blocks_in_creative".into(),
        Tag::Byte(i8::from(tool.creative)),
    );
    Tag::Compound(map)
}

fn tool_line(tool: &components::ItemTool) -> Value {
    let rules = tool
        .rules
        .iter()
        .map(|rule| {
            serde_json::json!({
                "blocks": block_set_line(&rule.blocks),
                "speed_bits": rule.speed_bits,
                "correct": rule.correct,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "default_speed_bits": tool.default_speed_bits,
        "damage_per_block": tool.damage_per_block,
        "creative": tool.creative,
        "rules": rules,
    })
}

fn block_set_line(set: &components::BlockSet) -> Value {
    match set {
        components::BlockSet::Tag(tag) => serde_json::json!({ "tag": tag }),
        components::BlockSet::Blocks(blocks) => serde_json::json!({ "blocks": blocks }),
    }
}

fn tool_from_line(value: &Value) -> Option<components::ItemTool> {
    let rules = value
        .get("rules")?
        .as_array()?
        .iter()
        .map(|rule| {
            Some(components::ItemToolRule {
                blocks: block_set_from_line(rule.get("blocks")?)?,
                speed_bits: rule
                    .get("speed_bits")
                    .and_then(Value::as_u64)
                    .map(|n| n as u32),
                correct: rule.get("correct").and_then(Value::as_bool),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let default_speed_bits = value.get("default_speed_bits").and_then(Value::as_u64)? as u32;
    let speed = f32::from_bits(default_speed_bits);
    if !speed.is_finite() || speed < 0.0 {
        return None;
    }
    let damage_per_block = value.get("damage_per_block").and_then(Value::as_i64)?;
    if !(0..=i32::MAX as i64).contains(&damage_per_block) {
        return None;
    }
    Some(components::ItemTool {
        default_speed_bits,
        damage_per_block: damage_per_block as i32,
        creative: value
            .get("creative")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        rules,
    })
}

fn block_set_from_line(value: &Value) -> Option<components::BlockSet> {
    if let Some(tag) = value.get("tag").and_then(Value::as_str) {
        return (!tag.is_empty()).then(|| components::BlockSet::Tag(tag.to_owned()));
    }
    let list = value.get("blocks").and_then(Value::as_array)?;
    let mut blocks = Vec::new();
    for entry in list {
        let pair = entry.as_array()?;
        let name = pair
            .first()
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let id = pair.get(1).and_then(Value::as_i64).unwrap_or(-1) as i32;
        blocks.push((name, id));
    }
    Some(components::BlockSet::Blocks(blocks))
}

/// `minecraft:death_protection`. Нет `death_effects` — пустой список, он тоже спасает.
pub(crate) fn death_protection_from_tag(tag: &Tag) -> Option<Vec<components::ConsumeFx>> {
    let map = tag.as_compound()?;
    let Some(list) = map.get("death_effects") else {
        return Some(Vec::new());
    };
    let mut effects = Vec::new();
    for entry in list.as_list()? {
        effects.push(consume_effect_from_tag(entry)?);
    }
    Some(effects)
}

fn death_protection_tag(effects: &[components::ConsumeFx]) -> Tag {
    let list = effects.iter().map(consume_effect_tag).collect();
    Tag::Compound(Compound::from([("death_effects".into(), Tag::List(list))]))
}

/// `minecraft:use_cooldown`. Без положительных `seconds` — `None`.
pub(crate) fn use_cooldown_from_tag(tag: &Tag) -> Option<components::UseCooldown> {
    let map = tag.as_compound()?;
    let seconds = crate::play::commands::snbt::number(map.get("seconds")?)? as f32;
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    let group = match map.get("cooldown_group") {
        Some(value) => {
            let name = value.as_str()?;
            if name.is_empty() {
                return None;
            }
            Some(crate::play::commands::args::resource_name(name))
        }
        None => None,
    };
    Some(components::UseCooldown {
        seconds_bits: seconds.to_bits(),
        group,
    })
}

/// `minecraft:consumable`. Пустой тег — значения по умолчанию.
pub(crate) fn consumable_from_tag(tag: &Tag) -> Option<components::Consumable> {
    let map = tag.as_compound()?;
    let seconds = match map.get("consume_seconds") {
        Some(value) => {
            let n = crate::play::commands::snbt::number(value)? as f32;
            if !n.is_finite() || n < 0.0 {
                return None;
            }
            n
        }
        None => 1.6,
    };
    let animation = match map.get("animation").and_then(Tag::as_str) {
        Some(name) => animation_id(name)?,
        None => 1,
    };
    let sound = match map.get("sound") {
        Some(value) => {
            let name = sound_name_of(value)?;
            (name != components::Consumable::DEFAULT_SOUND).then_some(name)
        }
        None => None,
    };
    let particles = match map.get("has_consume_particles") {
        Some(value) => crate::play::commands::snbt::number(value)? != 0.0,
        None => true,
    };
    let mut effects = Vec::new();
    if let Some(list) = map.get("on_consume_effects").and_then(Tag::as_list) {
        for entry in list {
            effects.push(consume_effect_from_tag(entry)?);
        }
    }
    Some(components::Consumable {
        seconds_bits: seconds.to_bits(),
        animation,
        sound,
        particles,
        effects,
    })
}

fn consume_fx_line(effect: &components::ConsumeFx) -> Value {
    let apply = effect
        .apply
        .iter()
        .map(|status| {
            serde_json::json!({
                "effect": status.effect,
                "amplifier": status.amplifier,
                "duration": status.duration,
                "ambient": status.ambient,
                "show_particles": status.show_particles,
                "show_icon": status.show_icon,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "kind": effect.kind,
        "probability_bits": effect.probability_bits,
        "apply": apply,
        "remove": effect.remove,
        "sound": effect.sound,
        "diameter_bits": effect.diameter_bits,
        "directional": effect.directional,
    })
}

fn consume_fx_from_line(entry: &Value) -> Option<components::ConsumeFx> {
    Some(components::ConsumeFx {
        kind: entry.get("kind").and_then(Value::as_u64)? as u8,
        probability_bits: entry
            .get("probability_bits")
            .and_then(Value::as_u64)
            .unwrap_or(1.0f32.to_bits() as u64) as u32,
        apply: entry
            .get("apply")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|status| {
                        Some(components::PotionEffect {
                            effect: status.get("effect").and_then(Value::as_i64)? as i32,
                            amplifier: status.get("amplifier").and_then(Value::as_i64).unwrap_or(0)
                                as i32,
                            duration: status.get("duration").and_then(Value::as_i64).unwrap_or(0)
                                as i32,
                            ambient: status
                                .get("ambient")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            show_particles: status
                                .get("show_particles")
                                .and_then(Value::as_bool)
                                .unwrap_or(true),
                            show_icon: status
                                .get("show_icon")
                                .and_then(Value::as_bool)
                                .unwrap_or(true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        remove: entry
            .get("remove")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        sound: entry
            .get("sound")
            .and_then(Value::as_str)
            .map(str::to_owned),
        diameter_bits: entry
            .get("diameter_bits")
            .and_then(Value::as_u64)
            .unwrap_or(16.0f32.to_bits() as u64) as u32,
        directional: entry
            .get("directional")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    })
}

fn consumable_line(item: &components::Consumable) -> Value {
    let effects = item.effects.iter().map(consume_fx_line).collect::<Vec<_>>();
    serde_json::json!({
        "seconds_bits": item.seconds_bits,
        "animation": item.animation,
        "sound": item.sound,
        "particles": item.particles,
        "effects": effects,
    })
}

fn consumable_from_line(value: &Value) -> Option<components::Consumable> {
    let seconds_bits = value.get("seconds_bits").and_then(Value::as_u64)? as u32;
    let animation = value.get("animation").and_then(Value::as_u64)?;
    if animation > 11 {
        return None;
    }
    let sound = value
        .get("sound")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let particles = value
        .get("particles")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut effects = Vec::new();
    if let Some(list) = value.get("effects").and_then(Value::as_array) {
        for entry in list {
            effects.push(consume_fx_from_line(entry)?);
        }
    }
    Some(components::Consumable {
        seconds_bits,
        animation: animation as u8,
        sound,
        particles,
        effects,
    })
}

/// `minecraft:food`. Пустой составной тег — еда с нулями. Нечисло — `None`.
pub(crate) fn food_from_tag(tag: &Tag) -> Option<components::FoodStats> {
    let map = tag.as_compound()?;
    let nutrition = match map.get("nutrition") {
        Some(value) => {
            let n = crate::play::commands::snbt::number(value)?;
            if n < 0.0 || n.fract() != 0.0 || n > f64::from(i32::MAX) {
                return None;
            }
            n as i32
        }
        None => 0,
    };
    let saturation = match map.get("saturation") {
        Some(value) => {
            let n = crate::play::commands::snbt::number(value)? as f32;
            if !n.is_finite() {
                return None;
            }
            n
        }
        None => 0.0,
    };
    let can_always_eat = match map.get("can_always_eat") {
        Some(value) => crate::play::commands::snbt::number(value)? != 0.0,
        None => false,
    };
    Some(components::FoodStats {
        nutrition,
        saturation_bits: saturation.to_bits(),
        can_always_eat,
    })
}

/// Строка для плагинов: `item count` и, если есть компоненты, JSON
/// `{"damage", "enchantments": {имя: уровень}, "name", "lore"}` до конца строки.
pub fn to_line(s: Stack, name: &str) -> String {
    let mut out = format!("{name} {}", s.count);
    if s.damage == 0 && components::get(s.extra).is_empty() {
        return out;
    }
    out.push(' ');
    out += &Value::Object(line_json(s)).to_string();
    out
}

/// Вложенная стопка: `{item, count, damage, extra}` и компоненты в `json`.
/// Java читает `json`; `extra` — номер набора, только когда его нет.
fn nested_json(st: Stack) -> Value {
    let json = line_json(Stack { damage: 0, ..st });
    let mut o = serde_json::json!({
        "item": st.item,
        "count": st.count,
        "damage": st.damage,
        "extra": if json.is_empty() { st.extra } else { 0 },
    });
    if !json.is_empty() {
        o["json"] = Value::Object(json);
    }
    o
}

fn nested_from_json(v: &Value, item_id: &dyn Fn(&str) -> Option<i32>, depth: u32) -> Option<Stack> {
    if depth > 4 {
        return None;
    }
    let item = match v.get("id").and_then(Value::as_str) {
        Some(name) => item_id(name)?,
        None => v.get("item")?.as_i64()? as i32,
    };
    let count = v.get("count").and_then(Value::as_i64).unwrap_or(1) as i32;
    if item < 0 || count <= 0 {
        return None;
    }
    let mut st = Stack::new(item, count);
    if let Some(Value::Object(j)) = v.get("json") {
        apply_json(&mut st, j, item_id, depth);
    } else {
        st.extra = v.get("extra").and_then(Value::as_u64).unwrap_or(0) as u32;
    }
    if let Some(damage) = v.get("damage").and_then(Value::as_i64).filter(|d| *d > 0) {
        st.damage = damage as i32;
    }
    Some(st)
}

fn line_json(s: Stack) -> serde_json::Map<String, Value> {
    let e = components::get(s.extra);
    let mut j = serde_json::Map::new();
    if s.damage > 0 {
        j.insert("damage".into(), s.damage.into());
    }
    if e.repair_cost > 0 {
        j.insert("repair_cost".into(), e.repair_cost.into());
    }
    if let Some(amp) = e.ominous_amplifier {
        j.insert("ominous_bottle_amplifier".into(), amp.into());
    }
    if let Some(pairs) = &e.block_state {
        let mut state = serde_json::Map::new();
        for (key, value) in pairs {
            state.insert(key.clone(), value.clone().into());
        }
        j.insert("block_state".into(), Value::Object(state));
    }
    if !e.bees.is_empty() {
        let bees = e.bees.iter().map(|bee| {
            serde_json::json!({
                "entity": hex(&bee.entity),
                "ticks_in_hive": bee.ticks_in_hive,
                "min_ticks_in_hive": bee.min_ticks_in_hive,
            })
        });
        j.insert("bees".into(), bees.collect());
    }
    if let Some(id) = e.map_id {
        j.insert("map_id".into(), id.into());
    }
    if let Some((material, pattern)) = e.trim.and_then(|(m, p)| components::trim_names(m, p)) {
        j.insert(
            "trim".into(),
            serde_json::json!({"material": material, "pattern": pattern}),
        );
    }
    if !e.banner_patterns.is_empty() {
        let layers: Vec<_> = e
            .banner_patterns
            .iter()
            .filter_map(|&(pattern, color)| {
                Some(serde_json::json!({
                    "pattern": components::banner_pattern_name(pattern)?,
                    "color": components::DYE_COLORS.get(color as usize)?,
                }))
            })
            .collect();
        j.insert("banner_patterns".into(), Value::Array(layers));
    }
    if let Some(color) = e.base_color
        && let Some(name) = components::DYE_COLORS.get(color as usize)
    {
        j.insert("base_color".into(), Value::from(*name));
    }
    if let Some(sound) = &e.note_block_sound {
        j.insert("note_block_sound".into(), Value::from(sound.clone()));
    }
    if let Some(color) = e.dyed_color {
        j.insert("dyed_color".into(), color.into());
    }
    if let Some(rarity) = e.rarity
        && let Some(name) = components::RARITY_NAMES.get(rarity as usize)
    {
        j.insert("rarity".into(), Value::from(*name));
    }
    if let Some(value) = e.lock.as_deref().and_then(snbt_to_json) {
        j.insert("lock".into(), value);
    }
    if let Some(value) = e.container_loot.as_deref().and_then(snbt_to_json) {
        j.insert("container_loot".into(), value);
    }
    if let Some(data) = &e.block_entity_data {
        j.insert(
            "block_entity_data".into(),
            serde_json::json!({"kind": data.kind, "tag": hex(&data.tag)}),
        );
    }
    if let Some(data) = &e.entity_data {
        j.insert(
            "entity_data".into(),
            serde_json::json!({"kind": data.kind, "tag": hex(&data.tag)}),
        );
    }
    if !e.enchantments.is_empty() {
        let levels = e
            .enchantments
            .iter()
            .filter_map(|&(id, lvl)| {
                Some((
                    components::enchantment_name(id)?.to_owned(),
                    Value::from(lvl),
                ))
            })
            .collect();
        j.insert("enchantments".into(), Value::Object(levels));
    }
    if !e.stored.is_empty() {
        let levels = levels_nbt(&e.stored)
            .iter()
            .map(|(k, v)| (k.clone(), tag_to_json(v)))
            .collect();
        j.insert("stored".into(), Value::Object(levels));
    }
    if let Some(n) = &e.custom_name {
        j.insert("name".into(), parse(n));
    }
    if let Some(n) = &e.item_name {
        j.insert("item_name".into(), parse(n));
    }
    if let Some(m) = &e.item_model {
        j.insert("item_model".into(), Value::from(m.clone()));
    }
    if let Some(t) = &e.tooltip_style {
        j.insert("tooltip_style".into(), Value::from(t.clone()));
    }
    if e.hide_tooltip {
        j.insert("hide_tooltip".into(), Value::Bool(true));
    }
    if !e.hidden_components.is_empty() {
        let names: Vec<Value> = e
            .hidden_components
            .iter()
            .filter_map(|id| components::component_type_name(*id).map(Value::from))
            .collect();
        if !names.is_empty() {
            j.insert("hidden_components".into(), Value::Array(names));
        }
    }
    if let Some(v) = e.glint_override {
        j.insert("glint_override".into(), Value::Bool(v));
    }
    if !e.attribute_modifiers.is_empty() {
        let modifiers: Vec<Value> = e
            .attribute_modifiers
            .iter()
            .map(|m| {
                let amount = f64::from_bits(m.amount_bits);
                let amount = if amount.is_finite() { amount } else { 0.0 };
                serde_json::json!({
                    "attribute": m.attribute,
                    "id": m.id,
                    "amount": amount,
                    "operation": m.operation,
                    "slot": m.slot,
                })
            })
            .collect();
        j.insert("attribute_modifiers".into(), Value::Array(modifiers));
    }
    if let Some(name) = e.potion.and_then(components::potion_name) {
        j.insert("potion".into(), Value::from(name));
    }
    if let Some(color) = e.potion_color {
        j.insert("potion_color".into(), Value::from(color));
    }
    if !e.potion_effects.is_empty() {
        let effects: Vec<Value> = e
            .potion_effects
            .iter()
            .filter_map(|effect| {
                Some(serde_json::json!({
                    "effect": components::effect_name(effect.effect)?,
                    "amplifier": effect.amplifier,
                    "duration": effect.duration,
                    "ambient": effect.ambient,
                    "particles": effect.show_particles,
                    "icon": effect.show_icon,
                }))
            })
            .collect();
        j.insert("potion_effects".into(), Value::Array(effects));
    }
    if !e.suspicious.is_empty() {
        let effects: Vec<Value> = e
            .suspicious
            .iter()
            .filter_map(|effect| {
                Some(serde_json::json!({
                    "effect": components::effect_name(effect.effect)?,
                    "duration": effect.duration,
                }))
            })
            .collect();
        j.insert("suspicious_stew_effects".into(), Value::Array(effects));
    }
    if let Some(ex) = &e.explosion {
        j.insert("firework_explosion".into(), explosion_json(ex));
    }
    if let Some(text) = &e.sign_front {
        j.insert("sign_text_front".into(), sign_text_json(text));
    }
    if let Some(text) = &e.sign_back {
        j.insert("sign_text_back".into(), sign_text_json(text));
    }
    if let Some(fw) = &e.fireworks {
        let explosions: Vec<Value> = fw
            .explosions
            .iter()
            .map(|ex| {
                serde_json::json!({
                    "shape": ex.shape,
                    "colors": ex.colors,
                    "fade": ex.fade,
                    "trail": ex.trail,
                    "twinkle": ex.twinkle,
                })
            })
            .collect();
        j.insert(
            "fireworks".into(),
            serde_json::json!({"flight": fw.flight, "explosions": explosions}),
        );
    }
    if let Some(name) = e.instrument.and_then(components::instrument_name) {
        j.insert("instrument".into(), Value::from(name));
    }
    if let Some(value) = &e.custom_model_data {
        j.insert("custom_model_data".into(), custom_model_data_json(value));
    }
    if e.unbreakable {
        j.insert("unbreakable".into(), Value::Bool(true));
    }
    if !e.lore.is_empty() {
        j.insert("lore".into(), e.lore.iter().map(|l| parse(l)).collect());
    }
    if let Some(book) = &e.book {
        j.insert("book".into(), book_to_json(book));
    }
    if let Some(custom) = e.custom_data.as_deref().and_then(net_to_compound) {
        j.insert("custom".into(), typed_compound(&custom));
    }
    // Непонятые сервером компоненты (зелья и т. п.) — шестнадцатеричной строкой, чтобы вернулись целыми.
    if !e.charged.is_empty() {
        j.insert(
            "charged".into(),
            e.charged.iter().map(|st| nested_json(*st)).collect(),
        );
    }
    if !e.container.is_empty() {
        j.insert(
            "container".into(),
            e.container
                .iter()
                .map(|slot| slot.map_or(Value::Null, nested_json))
                .collect(),
        );
    }
    if !e.bundle.is_empty() {
        j.insert(
            "bundle".into(),
            e.bundle.iter().map(|st| nested_json(*st)).collect(),
        );
        j.insert("bundle_selected".into(), Value::from(e.bundle_selected));
    }
    if !e.recipes.is_empty() {
        j.insert(
            "recipes".into(),
            Value::Array(e.recipes.iter().cloned().map(Value::from).collect()),
        );
    }
    if let Some(profile) = &e.profile {
        j.insert("profile".into(), tag_to_json(&profile_tag(profile)));
    }
    if let Some(pred) = &e.can_place_on {
        j.insert("can_place_on".into(), tag_to_json(&adventure_tag(pred)));
    }
    if let Some(pred) = &e.can_break {
        j.insert("can_break".into(), tag_to_json(&adventure_tag(pred)));
    }
    if let Some(rest) = e.use_remainder {
        j.insert("use_remainder".into(), nested_json(rest));
    }
    if let Some(body) = e.sulfur_content {
        j.insert("sulfur_cube_content".into(), nested_json(body));
    }
    if let Some(bytes) = &e.bucket_entity
        && let Some(tag) = net_to_compound(bytes)
    {
        j.insert(
            "bucket_entity_data".into(),
            tag_to_json(&Tag::Compound(tag)),
        );
    }
    if let Some(food) = e.food {
        j.insert(
            "food".into(),
            serde_json::json!({
                "nutrition": food.nutrition,
                "saturation_bits": food.saturation_bits,
                "can_always_eat": food.can_always_eat,
            }),
        );
    }
    if let Some(item) = &e.consumable {
        j.insert("consumable".into(), consumable_line(item));
    }
    if let Some(cool) = &e.use_cooldown {
        j.insert(
            "use_cooldown".into(),
            serde_json::json!({
                "seconds_bits": cool.seconds_bits,
                "group": cool.group,
            }),
        );
    }
    if let Some(effects) = &e.death_protection {
        j.insert(
            "death_protection".into(),
            Value::Array(effects.iter().map(consume_fx_line).collect()),
        );
    }
    if let Some(tool) = &e.tool {
        j.insert("tool".into(), tool_line(tool));
    }
    if let Some(eq) = &e.equippable {
        j.insert("equippable".into(), equippable_line(eq));
    }
    if let Some(sides) = e.pot_decorations {
        j.insert(
            "pot_decorations".into(),
            Value::Array(
                sides
                    .iter()
                    .map(|side| match side {
                        Some(id) => Value::from(*id),
                        None => Value::Null,
                    })
                    .collect(),
            ),
        );
    }
    if let Some(raw) = &e.raw {
        j.insert("raw".into(), hex(raw).into());
    }
    if let Some(tail) = &e.raw_tail {
        j.insert(
            "raw_tail".into(),
            serde_json::json!({"added": tail.added, "hex": hex(&tail.bytes)}),
        );
    }
    if let Some(v) = e.max_stack_size {
        j.insert("max_stack_size".into(), v.into());
    }
    if let Some(v) = e.max_damage {
        j.insert("max_damage".into(), v.into());
    }
    if let Some(v) = e.enchantable {
        j.insert("enchantable".into(), v.into());
    }
    if e.glider {
        j.insert("glider".into(), true.into());
    }
    if let Some(types) = &e.damage_resistant {
        let value = match types.as_slice() {
            [one] => Value::from(one.clone()),
            many => Value::from(many.to_vec()),
        };
        j.insert("damage_resistant".into(), value);
    }
    if let Some(song) = &e.jukebox_playable {
        j.insert("jukebox_playable".into(), song.clone().into());
    }
    if let Some(name) = &e.potion_name {
        j.insert("potion_name".into(), name.clone().into());
    }
    if !e.removed.is_empty() {
        j.insert("removed_components".into(), e.removed.clone().into());
    }
    // Компас Java читает из `nbt_components`, как и остальные незнакомые.
    let mut nbt: serde_json::Map<String, Value> = e
        .other
        .iter()
        .map(|(name, value)| (name.clone(), value.clone().into()))
        .collect();
    if let Some(lodestone) = &e.lodestone {
        let text = crate::play::commands::snbt::format_tag(&lodestone_tag(lodestone));
        nbt.insert(LODESTONE.into(), text.into());
    }
    if !nbt.is_empty() {
        j.insert("nbt_components".into(), Value::Object(nbt));
    }
    if e.book.is_none()
        && let Some(pages) = e.book_pages
    {
        j.insert("book_pages".into(), pages.into());
    }
    if let Some(rest) = &e.rest {
        j.insert("chunkwake_rest".into(), rest.clone().into());
    }
    if let Some(v) = e.map_post_processing {
        j.insert("map_post_processing".into(), v.into());
    }
    j
}

fn block_state_from_json(value: Option<&Value>) -> Option<Vec<(String, String)>> {
    let state = value?.as_object()?;
    components::block_state_pairs(
        state
            .iter()
            .filter_map(|(key, value)| value.as_str().map(|text| (key.clone(), text.to_owned()))),
    )
}

/// Обратно из [`to_line`]; неизвестный предмет или пустая стопка — `None`.
pub fn from_line(line: &str, item_id: impl Fn(&str) -> Option<i32>) -> Option<Stack> {
    let mut it = line.trim().splitn(3, ' ');
    let item = item_id(it.next()?)?;
    let count: i32 = it.next()?.parse().ok()?;
    if count <= 0 {
        return None;
    }
    let mut s = Stack::new(item, count);
    if let Some(Value::Object(j)) = it.next().and_then(|t| serde_json::from_str(t).ok()) {
        apply_json(&mut s, &j, &item_id, 0);
    }
    Some(s)
}

/// Компоненты из JSON строки плагинов в стопку.
fn apply_json(
    s: &mut Stack,
    j: &serde_json::Map<String, Value>,
    item_id: &dyn Fn(&str) -> Option<i32>,
    depth: u32,
) {
    s.damage = j.get("damage").and_then(Value::as_i64).unwrap_or(0).max(0) as i32;
    let mut e = Extra {
        repair_cost: j
            .get("repair_cost")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, i32::MAX as i64) as i32,
        ominous_amplifier: j
            .get("ominous_bottle_amplifier")
            .and_then(Value::as_i64)
            .map(|v| v.clamp(0, 4) as i32),
        block_state: block_state_from_json(j.get("block_state")),
        ..Extra::default()
    };
    e.map_id = j.get("map_id").and_then(Value::as_i64).map(|v| v as i32);
    e.trim = j.get("trim").and_then(|trim| {
        components::trim_ids(
            trim.get("material")?.as_str()?,
            trim.get("pattern")?.as_str()?,
        )
    });
    if let Some(layers) = j.get("banner_patterns").and_then(Value::as_array) {
        e.banner_patterns = layers
            .iter()
            .filter_map(|layer| {
                let pattern = components::banner_pattern_id(layer.get("pattern")?.as_str()?)?;
                let color_name = layer.get("color")?.as_str()?;
                let color = components::DYE_COLORS
                    .iter()
                    .position(|&n| n == color_name)? as i32;
                Some((pattern, color))
            })
            .collect();
    }
    e.base_color = j
        .get("base_color")
        .and_then(Value::as_str)
        .and_then(|name| {
            components::DYE_COLORS
                .iter()
                .position(|&c| c == name)
                .map(|i| i as i32)
        });
    e.note_block_sound = j
        .get("note_block_sound")
        .and_then(Value::as_str)
        .map(str::to_owned);
    e.dyed_color = j
        .get("dyed_color")
        .and_then(Value::as_i64)
        .map(|v| v as i32);
    e.rarity = j
        .get("rarity")
        .and_then(Value::as_str)
        .and_then(|name| components::RARITY_NAMES.iter().position(|&n| n == name))
        .map(|i| i as u8);
    e.lock = j.get("lock").map(json_to_snbt);
    e.container_loot = j.get("container_loot").map(json_to_snbt);
    e.block_entity_data = j.get("block_entity_data").and_then(|v| {
        Some(components::BlockEntityData {
            kind: v.get("kind")?.as_i64()? as i32,
            tag: unhex(v.get("tag")?.as_str()?)?,
        })
    });
    e.entity_data = j.get("entity_data").and_then(|v| {
        Some(components::BlockEntityData {
            kind: v.get("kind")?.as_i64()? as i32,
            tag: unhex(v.get("tag")?.as_str()?)?,
        })
    });
    if let Some(Value::Object(levels)) = j.get("enchantments") {
        for (name, lvl) in levels {
            if let (Some(id), Some(lvl)) = (components::enchantment_id(name), lvl.as_i64()) {
                e.enchantments.push((id, lvl.clamp(1, 255) as i32));
            }
        }
    }
    if let Some(Value::Object(levels)) = j.get("stored") {
        e.stored = levels
            .iter()
            .filter_map(|(name, lvl)| {
                Some((
                    components::enchantment_id(name)?,
                    lvl.as_i64()?.clamp(1, 255) as i32,
                ))
            })
            .collect();
    }
    e.custom_name = j.get("name").filter(|v| !v.is_null()).map(Value::to_string);
    e.item_name = j
        .get("item_name")
        .filter(|v| !v.is_null())
        .map(Value::to_string);
    e.item_model = j
        .get("item_model")
        .and_then(Value::as_str)
        .map(str::to_owned);
    e.tooltip_style = j
        .get("tooltip_style")
        .and_then(Value::as_str)
        .map(str::to_owned);
    e.hide_tooltip = j
        .get("hide_tooltip")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    e.hidden_components = j
        .get("hidden_components")
        .and_then(Value::as_array)
        .map(|list| {
            components::hidden_component_ids(
                list.iter()
                    .filter_map(|name| components::component_type_id(name.as_str()?)),
            )
        })
        .unwrap_or_default();
    e.glint_override = j.get("glint_override").and_then(Value::as_bool);
    e.attribute_modifiers = j
        .get("attribute_modifiers")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|m| {
                    Some(components::AttributeModifier {
                        attribute: m.get("attribute").and_then(Value::as_str)?.to_owned(),
                        id: m.get("id").and_then(Value::as_str).unwrap_or("").to_owned(),
                        amount_bits: m
                            .get("amount")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0)
                            .to_bits(),
                        operation: m
                            .get("operation")
                            .and_then(Value::as_str)
                            .unwrap_or("add_value")
                            .to_owned(),
                        slot: m.get("slot").and_then(Value::as_str).map(str::to_owned),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    e.potion = j
        .get("potion")
        .and_then(Value::as_str)
        .and_then(components::potion_id);
    e.potion_color = j
        .get("potion_color")
        .and_then(Value::as_i64)
        .map(|v| v as i32);
    e.potion_effects = j
        .get("potion_effects")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|effect| {
                    Some(components::PotionEffect {
                        effect: effect
                            .get("effect")
                            .and_then(Value::as_str)
                            .and_then(components::effect_id)?,
                        amplifier: effect.get("amplifier").and_then(Value::as_i64).unwrap_or(0)
                            as i32,
                        duration: effect.get("duration").and_then(Value::as_i64).unwrap_or(0)
                            as i32,
                        ambient: effect
                            .get("ambient")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        show_particles: effect
                            .get("particles")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                        show_icon: effect.get("icon").and_then(Value::as_bool).unwrap_or(true),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    e.suspicious = j
        .get("suspicious_stew_effects")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|effect| {
                    Some(components::PotionEffect {
                        effect: effect
                            .get("effect")
                            .and_then(Value::as_str)
                            .and_then(components::effect_id)?,
                        amplifier: 0,
                        duration: effect
                            .get("duration")
                            .and_then(Value::as_i64)
                            .unwrap_or(160) as i32,
                        ambient: false,
                        show_particles: true,
                        show_icon: true,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    e.explosion = j.get("firework_explosion").and_then(explosion_from_json);
    e.sign_front = j.get("sign_text_front").and_then(sign_text_from_json);
    e.sign_back = j.get("sign_text_back").and_then(sign_text_from_json);
    e.fireworks = j.get("fireworks").map(|fw| components::Fireworks {
        flight: fw.get("flight").and_then(Value::as_i64).unwrap_or(0) as i32,
        explosions: fw
            .get("explosions")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .map(|ex| components::Explosion {
                        shape: ex.get("shape").and_then(Value::as_u64).unwrap_or(0) as u8,
                        colors: json_ints(ex.get("colors")),
                        fade: json_ints(ex.get("fade")),
                        trail: ex.get("trail").and_then(Value::as_bool).unwrap_or(false),
                        twinkle: ex.get("twinkle").and_then(Value::as_bool).unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    });
    e.instrument = j
        .get("instrument")
        .and_then(Value::as_str)
        .and_then(components::instrument_id);
    e.custom_model_data = j
        .get("custom_model_data")
        .and_then(|v| parse_custom_model_data(&json_to_tag(v)).ok())
        .flatten();
    e.unbreakable = j
        .get("unbreakable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Some(Value::Array(lore)) = j.get("lore") {
        e.lore = lore.iter().map(Value::to_string).collect();
    }
    e.custom_data = j
        .get("custom")
        .and_then(untyped_compound)
        .filter(|c| !c.is_empty())
        .map(|c| compound_to_net(&c));
    let nested = |v: &Value| nested_from_json(v, item_id, depth + 1);
    if let Some(Value::Array(list)) = j.get("charged") {
        e.charged = list.iter().filter_map(nested).collect();
    }
    if let Some(Value::Array(list)) = j.get("container") {
        e.container = list.iter().take(256).map(nested).collect();
    }
    if let Some(Value::Array(list)) = j.get("bundle") {
        e.bundle = list.iter().filter_map(nested).collect();
        e.bundle_selected = j
            .get("bundle_selected")
            .and_then(Value::as_i64)
            .unwrap_or(-1) as i32;
    }
    if let Some(Value::Array(list)) = j.get("recipes") {
        e.recipes = list
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(components::recipe_id)
            .collect();
    }
    if let Some(value) = j.get("profile")
        && let Some(profile) = profile_from_tag(&json_to_tag(value))
    {
        e.profile = Some(profile);
    }
    if let Some(value) = j.get("can_place_on")
        && let Some(pred) = adventure_from_tag(&json_to_tag(value))
    {
        e.can_place_on = Some(pred);
    }
    if let Some(value) = j.get("can_break")
        && let Some(pred) = adventure_from_tag(&json_to_tag(value))
    {
        e.can_break = Some(pred);
    }
    e.use_remainder = j.get("use_remainder").and_then(nested);
    e.sulfur_content = j.get("sulfur_cube_content").and_then(nested);
    if let Some(value) = j.get("bucket_entity_data") {
        let tag = json_to_tag(value);
        let empty = Compound::new();
        e.bucket_entity = Some(compound_to_net(tag.as_compound().unwrap_or(&empty)));
    }
    if let Some(value) = j.get("food") {
        let nutrition = value.get("nutrition").and_then(Value::as_i64).unwrap_or(0);
        let bits = value
            .get("saturation_bits")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if (0..=i32::MAX as i64).contains(&nutrition) {
            e.food = Some(components::FoodStats {
                nutrition: nutrition as i32,
                saturation_bits: bits as u32,
                can_always_eat: value
                    .get("can_always_eat")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }
    if let Some(value) = j.get("consumable")
        && let Some(item) = consumable_from_line(value)
    {
        e.consumable = Some(item);
    }
    if let Some(value) = j.get("use_cooldown") {
        let bits = value
            .get("seconds_bits")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let seconds = f32::from_bits(bits);
        if seconds.is_finite() && seconds > 0.0 {
            e.use_cooldown = Some(components::UseCooldown {
                seconds_bits: bits,
                group: value
                    .get("group")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            });
        }
    }
    if let Some(Value::Array(list)) = j.get("death_protection") {
        let mut effects = Vec::new();
        let mut ok = true;
        for entry in list {
            if let Some(effect) = consume_fx_from_line(entry) {
                effects.push(effect);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            e.death_protection = Some(effects);
        }
    }
    if let Some(value) = j.get("tool")
        && let Some(tool) = tool_from_line(value)
    {
        e.tool = Some(tool);
    }
    if let Some(value) = j.get("equippable")
        && let Some(eq) = equippable_from_line(value)
    {
        e.equippable = Some(eq);
    }
    if let Some(Value::Array(list)) = j.get("pot_decorations")
        && list.len() == 4
    {
        let mut sides = [None; 4];
        for (i, value) in list.iter().enumerate() {
            if let Some(id) = value.as_i64().filter(|id| *id > 0) {
                sides[i] = Some(id as i32);
            }
        }
        if sides.iter().any(Option::is_some) {
            e.pot_decorations = Some(sides);
        }
    }
    e.book = j.get("book").and_then(book_from_json);
    if let Some(book) = &e.book {
        e.book_pages = Some(book.page_count());
    }
    e.raw = j.get("raw").and_then(Value::as_str).and_then(|h| {
        (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(h.get(i..i + 2)?, 16).ok())
            .collect()
    });
    let int = |key: &str| j.get(key).and_then(Value::as_i64).map(|v| v as i32);
    e.max_stack_size = int("max_stack_size").map(|v| v.clamp(1, 99));
    e.max_damage = int("max_damage").map(|v| v.max(1));
    e.enchantable = int("enchantable");
    e.glider = j.get("glider").and_then(Value::as_bool).unwrap_or(false);
    e.damage_resistant = j.get("damage_resistant").and_then(|v| match v {
        Value::String(one) => Some(vec![one.clone()]),
        Value::Array(list) => list.iter().map(|t| t.as_str().map(str::to_owned)).collect(),
        _ => None,
    });
    let text = |key: &str| j.get(key).and_then(Value::as_str).map(str::to_owned);
    e.jukebox_playable = text("jukebox_playable");
    e.potion_name = text("potion_name");
    e.rest = text("chunkwake_rest");
    e.map_post_processing = int("map_post_processing").map(|v| v.clamp(0, 1) as u8);
    if e.book.is_none() {
        e.book_pages = int("book_pages");
    }
    if let Some(Value::Array(list)) = j.get("removed_components") {
        e.removed = list
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    e.raw_tail = j.get("raw_tail").and_then(|v| {
        Some(components::RawTail {
            added: v.get("added")?.as_i64()? as i32,
            bytes: unhex(v.get("hex")?.as_str()?)?,
        })
    });
    if let Some(Value::Array(list)) = j.get("bees") {
        e.bees = list
            .iter()
            .filter_map(|v| {
                Some(components::HiveBee {
                    entity: unhex(v.get("entity")?.as_str()?)?,
                    ticks_in_hive: v.get("ticks_in_hive")?.as_i64()? as i32,
                    min_ticks_in_hive: v.get("min_ticks_in_hive")?.as_i64()? as i32,
                })
            })
            .collect();
    }
    if let Some(Value::Object(all)) = j.get("nbt_components") {
        apply_nbt_components(&mut e, all, item_id, depth);
    }
    s.extra = components::intern(e);
}

/// `nbt_components` плагина: то, что сервер понимает (компас, шалкер, пчёлы),
/// раскладывается по полям, остальное остаётся как пришло.
fn apply_nbt_components(
    e: &mut Extra,
    all: &serde_json::Map<String, Value>,
    item_id: &dyn Fn(&str) -> Option<i32>,
    depth: u32,
) {
    const PROBE: &str = "chunkwake:probe";
    for (name, value) in all {
        let Some(text) = value.as_str() else {
            continue;
        };
        let promoted = matches!(
            name.as_str(),
            LODESTONE | "minecraft:container" | "minecraft:bees" | "minecraft:sulfur_cube_content"
        );
        let parsed = promoted
            .then(|| crate::play::commands::snbt::parse_value(text))
            .flatten()
            .and_then(|tag| {
                let probe = Compound::from([
                    ("id".into(), Tag::String(PROBE.into())),
                    (
                        "components".into(),
                        Tag::Compound(Compound::from([(name.clone(), tag)])),
                    ),
                ]);
                let ids = |n: &str| if n == PROBE { Some(0) } else { item_id(n) };
                from_nbt_ref(&probe, &ids, depth)
            })
            .map(|st| components::get(st.extra));
        match parsed {
            Some(p) if name == LODESTONE && p.lodestone.is_some() => {
                e.lodestone = p.lodestone.clone();
            }
            Some(p) if name == "minecraft:container" => e.container = p.container.clone(),
            Some(p) if name == "minecraft:bees" => e.bees = p.bees.clone(),
            Some(p) if name == "minecraft:sulfur_cube_content" => {
                e.sulfur_content = p.sulfur_content;
            }
            _ => e.other.push((name.clone(), text.to_owned())),
        }
    }
}

const LODESTONE: &str = "minecraft:lodestone_tracker";

/// Компоненты, у которых есть своё поле в `Extra`.
const KNOWN_COMPONENTS: &[&str] = &[
    "minecraft:damage",
    "minecraft:written_book_content",
    "minecraft:writable_book_content",
    "minecraft:repair_cost",
    "minecraft:ominous_bottle_amplifier",
    "minecraft:block_state",
    "minecraft:bees",
    "minecraft:map_id",
    "minecraft:dyed_color",
    "minecraft:trim",
    "minecraft:banner_patterns",
    "minecraft:base_color",
    "minecraft:note_block_sound",
    "minecraft:rarity",
    "minecraft:lock",
    "minecraft:container_loot",
    "minecraft:block_entity_data",
    "minecraft:entity_data",
    "minecraft:enchantments",
    "minecraft:stored_enchantments",
    "minecraft:custom_name",
    "minecraft:item_name",
    "minecraft:item_model",
    "minecraft:tooltip_style",
    "minecraft:tooltip_display",
    "minecraft:enchantment_glint_override",
    "minecraft:attribute_modifiers",
    "minecraft:potion_contents",
    "minecraft:suspicious_stew_effects",
    "minecraft:fireworks",
    "minecraft:firework_explosion",
    "minecraft:sign_text_front",
    "minecraft:sign_text_back",
    "minecraft:instrument",
    "minecraft:custom_model_data",
    "minecraft:unbreakable",
    "minecraft:lore",
    "minecraft:custom_data",
    "minecraft:charged_projectiles",
    "minecraft:bundle_contents",
    "minecraft:recipes",
    "minecraft:pot_decorations",
    "minecraft:use_remainder",
    "minecraft:sulfur_cube_content",
    "minecraft:bucket_entity_data",
    "minecraft:food",
    "minecraft:container",
    "minecraft:max_stack_size",
    "minecraft:max_damage",
    "minecraft:enchantable",
    "minecraft:glider",
];

fn lodestone_tag(lodestone: &components::Lodestone) -> Tag {
    let mut map = Compound::new();
    if let Some((dimension, pos)) = &lodestone.target {
        map.insert(
            "target".into(),
            Tag::Compound(Compound::from([
                ("dimension".into(), Tag::String(dimension.clone())),
                ("pos".into(), Tag::IntArray(pos.to_vec())),
            ])),
        );
    }
    // Как кодек ваниллы: `tracked` по умолчанию true и тогда не пишется.
    if !lodestone.tracked {
        map.insert("tracked".into(), Tag::Byte(0));
    }
    Tag::Compound(map)
}

fn lodestone_from_tag(tag: &Tag) -> Option<components::Lodestone> {
    let map = tag.as_compound()?;
    let target = match map.get("target").and_then(Tag::as_compound) {
        None => None,
        Some(target) => {
            let pos = match target.get("pos")? {
                Tag::IntArray(v) => v.clone(),
                other => int_list(Some(other)),
            };
            Some((
                target.get("dimension")?.as_str()?.to_owned(),
                pos.try_into().ok()?,
            ))
        }
    };
    let tracked = map
        .get("tracked")
        .and_then(Tag::as_i64)
        .is_none_or(|v| v != 0);
    Some(components::Lodestone { target, tracked })
}

/// Сетевой NBT (`10` + содержимое) → compound.
pub fn net_to_compound(net: &[u8]) -> Option<Compound> {
    let mut named = vec![10, 0, 0];
    named.extend_from_slice(net.get(1..)?);
    chunkwake_world::nbt::read_root(&named).ok()
}

/// Compound → сетевой NBT (корень без имени).
pub fn compound_to_net(c: &Compound) -> Vec<u8> {
    let named = chunkwake_world::nbt::write_root(c);
    let mut out = vec![10];
    out.extend_from_slice(&named[3..]);
    out
}

/// Список жильцов из NBT улья (`bees` или старый `Bees`) или из компонента.
pub fn hive_bees_in(nbt: &Compound) -> Vec<components::HiveBee> {
    nbt.get("bees")
        .or_else(|| nbt.get("Bees"))
        .map(hive_bees_from_tag)
        .unwrap_or_default()
}

/// Жильцы из списка compound: `entity_data`, `ticks_in_hive`, `min_ticks_in_hive`.
pub fn hive_bees_from_tag(tag: &Tag) -> Vec<components::HiveBee> {
    let Some(list) = tag.as_list() else {
        return Vec::new();
    };
    list.iter()
        .take(16)
        .filter_map(|entry| {
            let c = entry.as_compound()?;
            let entity = c
                .get("entity_data")
                .or_else(|| c.get("EntityData"))
                .and_then(Tag::as_compound)?;
            let ticks = c
                .get("ticks_in_hive")
                .or_else(|| c.get("TicksInHive"))
                .and_then(Tag::as_i64)
                .unwrap_or(0);
            let min = c
                .get("min_ticks_in_hive")
                .or_else(|| c.get("MinOccupationTicks"))
                .and_then(Tag::as_i64)
                .unwrap_or(0);
            Some(components::HiveBee {
                entity: compound_to_net(entity),
                ticks_in_hive: ticks.clamp(0, i32::MAX as i64) as i32,
                min_ticks_in_hive: min.clamp(0, i32::MAX as i64) as i32,
            })
        })
        .collect()
}

fn bees_to_tags(bees: &[components::HiveBee]) -> Vec<Tag> {
    bees.iter()
        .filter_map(|bee| {
            let entity = net_to_compound(&bee.entity)?;
            let mut c = Compound::new();
            c.insert("entity_data".into(), Tag::Compound(entity));
            c.insert("ticks_in_hive".into(), Tag::Int(bee.ticks_in_hive));
            c.insert("min_ticks_in_hive".into(), Tag::Int(bee.min_ticks_in_hive));
            Some(Tag::Compound(c))
        })
        .collect()
}

/// NBT блок-сущности улья из компонента `bees`.
pub fn hive_block_nbt(bees: &[components::HiveBee]) -> Compound {
    Compound::from([("bees".into(), Tag::List(bees_to_tags(bees)))])
}

/// NBT для моста с типами: `{"b":1}`, `{"s":..}`, `{"i":..}`, `{"l":"..."}`,
/// `{"f":..}`, `{"d":..}`, `{"str":".."}`, `{"ba":[..]}`, `{"ia":[..]}`,
/// `{"la":["..."]}`, `{"list":[..]}`, `{"c":{..}}`. Compound — объект без обёртки.
fn typed(t: &Tag) -> Value {
    let one = |k: &str, v: Value| Value::Object(serde_json::Map::from_iter([(k.to_owned(), v)]));
    match t {
        Tag::Byte(v) => one("b", (*v).into()),
        Tag::Short(v) => one("s", (*v).into()),
        Tag::Int(v) => one("i", (*v).into()),
        Tag::Long(v) => one("l", v.to_string().into()),
        Tag::Float(v) => one("f", (*v as f64).into()),
        Tag::Double(v) => one("d", (*v).into()),
        Tag::String(v) => one("str", v.clone().into()),
        Tag::ByteArray(v) => one("ba", v.iter().map(|&x| Value::from(x)).collect()),
        Tag::IntArray(v) => one("ia", v.iter().map(|&x| Value::from(x)).collect()),
        Tag::LongArray(v) => one("la", v.iter().map(|x| Value::from(x.to_string())).collect()),
        Tag::List(v) => one("list", v.iter().map(typed).collect()),
        Tag::Compound(c) => one("c", typed_compound(c)),
    }
}

pub(crate) fn typed_compound(c: &Compound) -> Value {
    Value::Object(c.iter().map(|(k, v)| (k.clone(), typed(v))).collect())
}

fn untyped(v: &Value) -> Option<Tag> {
    let (k, v) = v.as_object()?.iter().next()?;
    let arr = || v.as_array().map(Vec::as_slice).unwrap_or_default();
    Some(match k.as_str() {
        "b" => Tag::Byte(v.as_i64()? as i8),
        "s" => Tag::Short(v.as_i64()? as i16),
        "i" => Tag::Int(v.as_i64()? as i32),
        "l" => Tag::Long(v.as_str()?.parse().ok()?),
        "f" => Tag::Float(v.as_f64()? as f32),
        "d" => Tag::Double(v.as_f64()?),
        "str" => Tag::String(v.as_str()?.to_owned()),
        "ba" => Tag::ByteArray(
            arr()
                .iter()
                .filter_map(|x| Some(x.as_i64()? as i8))
                .collect(),
        ),
        "ia" => Tag::IntArray(
            arr()
                .iter()
                .filter_map(|x| Some(x.as_i64()? as i32))
                .collect(),
        ),
        "la" => Tag::LongArray(
            arr()
                .iter()
                .filter_map(|x| x.as_str()?.parse().ok())
                .collect(),
        ),
        "list" => Tag::List(arr().iter().filter_map(untyped).collect()),
        "c" => Tag::Compound(untyped_compound(v)?),
        _ => return None,
    })
}

pub(crate) fn untyped_compound(v: &Value) -> Option<Compound> {
    Some(
        v.as_object()?
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), untyped(v)?)))
            .collect(),
    )
}

/// Чары `(ID, уровень)` → `{имя: уровень}`.
fn levels_nbt(list: &[(i32, i32)]) -> Compound {
    list.iter()
        .filter_map(|&(id, lvl)| {
            Some((components::enchantment_name(id)?.to_owned(), Tag::Int(lvl)))
        })
        .collect()
}

/// Текстовый компонент из сохранённой JSON-строки (как `custom_name`).
pub fn text_json(text: &str) -> Value {
    parse(text)
}

/// Слои `banner_patterns` → список NBT `{pattern, color}`.
pub fn banner_layers_to_tag(layers: &[(i32, i32)]) -> Tag {
    Tag::List(
        layers
            .iter()
            .filter_map(|&(pattern, color)| {
                Some(Tag::Compound(Compound::from([
                    (
                        "pattern".into(),
                        Tag::String(components::banner_pattern_name(pattern)?.to_owned()),
                    ),
                    (
                        "color".into(),
                        Tag::String(components::DYE_COLORS.get(color as usize)?.to_string()),
                    ),
                ])))
            })
            .collect(),
    )
}

/// Список NBT `{pattern, color}` → слои `banner_patterns`.
pub fn banner_layers_from_tag(t: &Tag) -> Vec<(i32, i32)> {
    t.as_list()
        .map(|l| {
            l.iter()
                .filter_map(|layer| {
                    let layer = layer.as_compound()?;
                    let pattern = components::banner_pattern_id(layer.get("pattern")?.as_str()?)?;
                    let name = layer.get("color")?.as_str()?;
                    Some((
                        pattern,
                        components::DYE_COLORS.iter().position(|&n| n == name)? as i32,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn json_line(line: &str) -> Tag {
    serde_json::from_str::<serde_json::Value>(line)
        .map(|v| json_to_tag(&v))
        .unwrap_or_else(|_| Tag::String(line.to_owned()))
}

fn text_lines(tag: &Tag) -> Option<Vec<String>> {
    Some(
        tag.as_list()?
            .iter()
            .map(|line| tag_to_json(line).to_string())
            .collect(),
    )
}

/// `SignText`: четыре строки, цвет и свечение. Фильтр пишется, только если отличается.
pub fn sign_text_tag(text: &components::SignText) -> Compound {
    let mut messages: Vec<Tag> = text
        .messages
        .iter()
        .take(4)
        .map(|line| json_line(line))
        .collect();
    messages.resize(4, Tag::String(String::new()));
    let mut c = Compound::new();
    c.insert("messages".into(), Tag::List(messages));
    if let Some(filtered) = &text.filtered {
        let mut lines: Vec<Tag> = filtered
            .iter()
            .take(4)
            .map(|line| json_line(line))
            .collect();
        lines.resize(4, Tag::String(String::new()));
        c.insert("filtered_messages".into(), Tag::List(lines));
    }
    c.insert("color".into(), Tag::String(text.color.clone()));
    c.insert("has_glowing_text".into(), Tag::Byte(i8::from(text.glowing)));
    c
}

pub fn sign_text_from_compound(c: &Compound) -> Option<components::SignText> {
    let messages = text_lines(c.get("messages")?)?;
    if messages.len() != 4 {
        return None;
    }
    let filtered = match c.get("filtered_messages") {
        None => None,
        Some(tag) => {
            let lines = text_lines(tag)?;
            if lines.len() != 4 {
                return None;
            }
            (lines != messages).then_some(lines)
        }
    };
    let color = c.get("color").and_then(Tag::as_str).unwrap_or("black");
    if !components::DYE_COLORS.contains(&color) {
        return None;
    }
    let glowing = match c.get("has_glowing_text") {
        None => false,
        Some(Tag::Byte(b)) => *b != 0,
        Some(Tag::Short(n)) => *n != 0,
        Some(Tag::Int(n)) => *n != 0,
        Some(Tag::Long(n)) => *n != 0,
        _ => return None,
    };
    Some(components::SignText {
        messages,
        filtered,
        color: color.to_owned(),
        glowing,
    })
}

fn sign_text_json(text: &components::SignText) -> serde_json::Value {
    tag_to_json(&Tag::Compound(sign_text_tag(text)))
}

fn sign_text_from_json(v: &serde_json::Value) -> Option<components::SignText> {
    let Tag::Compound(c) = json_to_tag(v) else {
        return None;
    };
    sign_text_from_compound(&c)
}

fn explosion_tag(ex: &components::Explosion) -> Compound {
    Compound::from([
        ("shape".into(), Tag::String(firework_shape_name(ex.shape))),
        (
            "colors".into(),
            Tag::List(ex.colors.iter().copied().map(Tag::Int).collect()),
        ),
        (
            "fade_colors".into(),
            Tag::List(ex.fade.iter().copied().map(Tag::Int).collect()),
        ),
        ("has_trail".into(), Tag::Byte(i8::from(ex.trail))),
        ("has_twinkle".into(), Tag::Byte(i8::from(ex.twinkle))),
    ])
}

fn explosion_from_compound(ex: &Compound) -> Option<components::Explosion> {
    Some(components::Explosion {
        shape: ex
            .get("shape")
            .and_then(Tag::as_str)
            .and_then(firework_shape_id)
            .unwrap_or(0),
        colors: int_list(ex.get("colors")),
        fade: int_list(ex.get("fade_colors")),
        trail: ex
            .get("has_trail")
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0),
        twinkle: ex
            .get("has_twinkle")
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0),
    })
}

fn explosion_json(ex: &components::Explosion) -> Value {
    serde_json::json!({
        "shape": ex.shape,
        "colors": ex.colors,
        "fade": ex.fade,
        "trail": ex.trail,
        "twinkle": ex.twinkle,
    })
}

fn explosion_from_json(ex: &Value) -> Option<components::Explosion> {
    Some(components::Explosion {
        shape: ex.get("shape").and_then(Value::as_u64).unwrap_or(0) as u8,
        colors: json_ints(ex.get("colors")),
        fade: json_ints(ex.get("fade")),
        trail: ex.get("trail").and_then(Value::as_bool).unwrap_or(false),
        twinkle: ex.get("twinkle").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn firework_shape_name(shape: u8) -> String {
    match shape {
        1 => "large_ball".into(),
        2 => "star".into(),
        3 => "creeper".into(),
        4 => "burst".into(),
        _ => "small_ball".into(),
    }
}

fn firework_shape_id(name: &str) -> Option<u8> {
    Some(match name {
        "small_ball" => 0,
        "large_ball" => 1,
        "star" => 2,
        "creeper" => 3,
        "burst" => 4,
        _ => return None,
    })
}

fn tag_f64(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(f64::from(*v)),
        Tag::Int(v) => Some(f64::from(*v)),
        Tag::Long(v) => Some(*v as f64),
        Tag::Short(v) => Some(f64::from(*v)),
        Tag::Byte(v) => Some(f64::from(*v)),
        _ => None,
    }
}

fn int_list(tag: Option<&Tag>) -> Vec<i32> {
    tag.and_then(Tag::as_list)
        .map(|l| l.iter().filter_map(Tag::as_i64).map(|v| v as i32).collect())
        .unwrap_or_default()
}

fn json_ints(v: Option<&Value>) -> Vec<i32> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_i64)
                .map(|v| v as i32)
                .collect()
        })
        .unwrap_or_default()
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
}

/// Текстовый компонент JSON → NBT (строки, числа, флаги-байты, списки, словари).
fn custom_model_data_tag(data: &components::CustomModelData) -> Compound {
    let floats = data
        .floats
        .iter()
        .map(|bits| Tag::Float(f32::from_bits(*bits)))
        .collect();
    let flags = data
        .flags
        .iter()
        .map(|flag| Tag::Byte(i8::from(*flag)))
        .collect();
    let strings = data.strings.iter().cloned().map(Tag::String).collect();
    let colors = data.colors.iter().copied().map(Tag::Int).collect();
    Compound::from([
        ("floats".into(), Tag::List(floats)),
        ("flags".into(), Tag::List(flags)),
        ("strings".into(), Tag::List(strings)),
        ("colors".into(), Tag::List(colors)),
    ])
}

fn custom_model_data_json(data: &components::CustomModelData) -> Value {
    if let Some(n) = data.legacy_int().filter(|_| data.is_legacy_int()) {
        return Value::from(n);
    }
    let floats: Vec<f64> = data
        .floats
        .iter()
        .map(|bits| f64::from(f32::from_bits(*bits)))
        .collect();
    serde_json::json!({
        "floats": floats,
        "flags": data.flags,
        "strings": data.strings,
        "colors": data.colors,
    })
}

fn model_list<'a>(map: &'a Compound, key: &str) -> Result<Option<&'a [Tag]>, ()> {
    match map.get(key) {
        None => Ok(None),
        Some(tag) => tag.as_list().map(Some).ok_or(()),
    }
}

/// `custom_model_data`: число — старый целый float, compound — четыре списка.
/// `Ok(None)` — списки пустые. `Err` — форма списка битая или их больше 256.
#[allow(clippy::result_unit_err)]
pub fn parse_custom_model_data(tag: &Tag) -> Result<Option<components::CustomModelData>, ()> {
    if tag.as_compound().is_none() {
        let n = tag_f64(tag).filter(|n| n.is_finite()).ok_or(())?;
        return Ok(Some(components::CustomModelData::from_legacy(n as i32)));
    }
    let map = tag.as_compound().unwrap();
    let known = ["floats", "flags", "strings", "colors"];
    if !map.keys().any(|key| known.contains(&key.as_str())) {
        return Err(());
    }
    let floats = match model_list(map, "floats")? {
        None => Vec::new(),
        Some(list) => {
            if list.len() > components::CustomModelData::MAX {
                return Err(());
            }
            list.iter()
                .map(|tag| {
                    tag_f64(tag)
                        .filter(|n| n.is_finite())
                        .map(|n| (n as f32).to_bits())
                        .ok_or(())
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let flags = match model_list(map, "flags")? {
        None => Vec::new(),
        Some(list) => {
            if list.len() > components::CustomModelData::MAX {
                return Err(());
            }
            list.iter()
                .map(|tag| tag_f64(tag).map(|n| n != 0.0).ok_or(()))
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let strings = match model_list(map, "strings")? {
        None => Vec::new(),
        Some(list) => {
            if list.len() > components::CustomModelData::MAX {
                return Err(());
            }
            list.iter()
                .map(|tag| tag.as_str().map(str::to_owned).ok_or(()))
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let colors = match model_list(map, "colors")? {
        None => Vec::new(),
        Some(list) => {
            if list.len() > components::CustomModelData::MAX {
                return Err(());
            }
            list.iter()
                .map(|tag| {
                    let n = tag_f64(tag).ok_or(())?;
                    i32::try_from(n as i64).map_err(|_| ())
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let data = components::CustomModelData {
        floats,
        flags,
        strings,
        colors,
    };
    Ok((!data.is_empty()).then_some(data))
}

/// `ResolvableProfile` из SNBT: строка — только имя, составной тег — имя, uuid и текстуры.
pub fn profile_from_tag(tag: &Tag) -> Option<components::ItemProfile> {
    match tag {
        Tag::String(name) => {
            let name = player_name(name)?;
            Some(components::ItemProfile {
                name: Some(name),
                id: None,
                properties: Vec::new(),
                texture: None,
                cape: None,
                elytra: None,
                slim: None,
            })
        }
        Tag::Compound(map) => profile_from_compound(map),
        _ => None,
    }
}

/// Тот же составной тег, что ваниль пишет в `SkullBlockEntity` (`profile`).
const SHERD_SIDES: [&str; 4] = ["back", "left", "right", "front"];

/// `PotDecorations`: compound с необязательными `back`, `left`, `right`, `front`.
pub fn sherds_tag(
    sides: &[Option<i32>; 4],
    item_name: &dyn Fn(i32) -> Option<String>,
) -> Option<Tag> {
    let mut map = Compound::new();
    for (key, side) in SHERD_SIDES.iter().zip(sides) {
        let Some(id) = side.filter(|id| *id > 0) else {
            continue;
        };
        let Some(name) = item_name(id).filter(|name| !name.is_empty() && name != "minecraft:air")
        else {
            continue;
        };
        map.insert(
            (*key).into(),
            Tag::Compound(Compound::from([("id".into(), Tag::String(name))])),
        );
    }
    (!map.is_empty()).then_some(Tag::Compound(map))
}

/// Читает стороны вазы. Строка — id предмета, compound — `{id}`.
pub fn sherds_from_tag(
    tag: &Tag,
    mut item_id: impl FnMut(&str) -> Option<i32>,
) -> Option<[Option<i32>; 4]> {
    let map = tag.as_compound()?;
    let mut sides = [None; 4];
    for (i, key) in SHERD_SIDES.iter().enumerate() {
        let Some(value) = map.get(*key) else {
            continue;
        };
        let name = match value {
            Tag::String(name) => name.as_str(),
            Tag::Compound(item) => item.get("id").and_then(Tag::as_str)?,
            _ => continue,
        };
        if let Some(id) = item_id(name).filter(|id| *id > 0) {
            sides[i] = Some(id);
        }
    }
    sides.iter().any(Option::is_some).then_some(sides)
}

/// `AdventureModePredicate` из SNBT: один предикат или непустой список.
/// `nbt` и непустые `components` не разбираем — иначе провод соврал бы клиенту.
pub fn adventure_from_tag(tag: &Tag) -> Option<components::AdventurePredicate> {
    let predicates = match tag {
        Tag::List(list) if !list.is_empty() && list.len() <= 256 => list
            .iter()
            .map(adventure_predicate)
            .collect::<Option<_>>()?,
        Tag::Compound(_) => vec![adventure_predicate(tag)?],
        _ => return None,
    };
    Some(components::AdventurePredicate { predicates })
}

fn adventure_predicate(tag: &Tag) -> Option<components::BlockExpect> {
    let map = tag.as_compound()?;
    if map.contains_key("nbt") {
        return None;
    }
    if map
        .get("components")
        .is_some_and(|tag| !matches!(tag, Tag::Compound(c) if c.is_empty()))
    {
        return None;
    }
    let blocks = match map.get("blocks") {
        None => None,
        Some(tag) => Some(block_set_from_tag(tag)?),
    };
    let state = match map.get("state") {
        None => Vec::new(),
        Some(Tag::Compound(props)) => {
            let mut pairs: Vec<_> = props
                .iter()
                .map(|(key, value)| Some((key.clone(), state_expect(value)?)))
                .collect::<Option<_>>()?;
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            pairs
        }
        Some(_) => return None,
    };
    Some(components::BlockExpect { blocks, state })
}

fn block_set_from_tag(tag: &Tag) -> Option<components::BlockSet> {
    match tag {
        Tag::String(text) => block_token(text),
        Tag::List(list) if !list.is_empty() && list.len() <= 256 => {
            let mut blocks = Vec::new();
            for entry in list {
                match block_token(entry.as_str()?)? {
                    components::BlockSet::Blocks(one) => blocks.extend(one),
                    components::BlockSet::Tag(_) => return None,
                }
            }
            Some(components::BlockSet::Blocks(blocks))
        }
        _ => None,
    }
}

fn block_token(text: &str) -> Option<components::BlockSet> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(tag) = text.strip_prefix('#') {
        let tag = plain_name(tag);
        return (!tag.is_empty()).then_some(components::BlockSet::Tag(tag));
    }
    Some(components::BlockSet::Blocks(vec![(plain_name(text), -1)]))
}

fn plain_name(text: &str) -> String {
    if text.contains(':') {
        text.to_owned()
    } else {
        format!("minecraft:{text}")
    }
}

fn state_expect(tag: &Tag) -> Option<components::StateExpect> {
    match tag {
        Tag::String(value) => Some(components::StateExpect::Exact(value.clone())),
        Tag::Compound(map) => {
            let bound = |key: &str| match map.get(key) {
                None => Some(None),
                Some(Tag::String(value)) if !value.is_empty() => Some(Some(value.clone())),
                _ => None,
            };
            if map.keys().any(|key| key != "min" && key != "max") {
                return None;
            }
            Some(components::StateExpect::Range(bound("min")?, bound("max")?))
        }
        _ => None,
    }
}

pub fn adventure_tag(pred: &components::AdventurePredicate) -> Tag {
    Tag::List(pred.predicates.iter().map(predicate_tag).collect())
}

fn predicate_tag(expect: &components::BlockExpect) -> Tag {
    let mut map = Compound::new();
    if let Some(set) = &expect.blocks {
        map.insert("blocks".into(), block_set_tag(set));
    }
    if !expect.state.is_empty() {
        let mut props = Compound::new();
        for (key, expect) in &expect.state {
            props.insert(key.clone(), state_expect_tag(expect));
        }
        map.insert("state".into(), Tag::Compound(props));
    }
    Tag::Compound(map)
}

fn block_set_tag(set: &components::BlockSet) -> Tag {
    match set {
        components::BlockSet::Tag(tag) => Tag::String(format!("#{tag}")),
        components::BlockSet::Blocks(blocks) if blocks.len() == 1 => {
            Tag::String(blocks[0].0.clone())
        }
        components::BlockSet::Blocks(blocks) => Tag::List(
            blocks
                .iter()
                .map(|(name, _)| Tag::String(name.clone()))
                .collect(),
        ),
    }
}

fn state_expect_tag(expect: &components::StateExpect) -> Tag {
    match expect {
        components::StateExpect::Exact(value) => Tag::String(value.clone()),
        components::StateExpect::Range(min, max) => {
            let mut map = Compound::new();
            if let Some(min) = min {
                map.insert("min".into(), Tag::String(min.clone()));
            }
            if let Some(max) = max {
                map.insert("max".into(), Tag::String(max.clone()));
            }
            Tag::Compound(map)
        }
    }
}

pub fn profile_tag(profile: &components::ItemProfile) -> Tag {
    let mut map = Compound::new();
    if let Some(name) = &profile.name {
        map.insert("name".into(), Tag::String(name.clone()));
    }
    if let Some(id) = profile.id {
        map.insert("id".into(), Tag::IntArray(uuid_ints(id)));
    }
    if !profile.properties.is_empty() {
        let list = profile
            .properties
            .iter()
            .map(|property| {
                let mut compound = Compound::new();
                compound.insert("name".into(), Tag::String(property.name.clone()));
                compound.insert("value".into(), Tag::String(property.value.clone()));
                if let Some(signature) = &property.signature {
                    compound.insert("signature".into(), Tag::String(signature.clone()));
                }
                Tag::Compound(compound)
            })
            .collect();
        map.insert("properties".into(), Tag::List(list));
    }
    if let Some(texture) = &profile.texture {
        map.insert("texture".into(), Tag::String(texture.clone()));
    }
    if let Some(cape) = &profile.cape {
        map.insert("cape".into(), Tag::String(cape.clone()));
    }
    if let Some(elytra) = &profile.elytra {
        map.insert("elytra".into(), Tag::String(elytra.clone()));
    }
    if let Some(slim) = profile.slim {
        map.insert(
            "model".into(),
            Tag::String(if slim { "slim" } else { "wide" }.into()),
        );
    }
    Tag::Compound(map)
}

fn profile_from_compound(map: &Compound) -> Option<components::ItemProfile> {
    let name = match map.get("name") {
        None => None,
        Some(tag) => Some(player_name(tag.as_str()?)?),
    };
    let id = match map.get("id") {
        None => None,
        Some(tag) => Some(uuid_from_tag(tag)?),
    };
    let properties = match map.get("properties") {
        None => Vec::new(),
        Some(Tag::List(list)) if list.len() <= 16 => {
            list.iter().map(property_of).collect::<Option<_>>()?
        }
        Some(_) => return None,
    };
    let texture = optional_skin(map, "texture")?;
    let cape = optional_skin(map, "cape")?;
    let elytra = optional_skin(map, "elytra")?;
    let slim = match map.get("model") {
        None => None,
        Some(tag) => match tag.as_str()? {
            "slim" => Some(true),
            "wide" | "default" => Some(false),
            _ => return None,
        },
    };
    let profile = components::ItemProfile {
        name,
        id,
        properties,
        texture,
        cape,
        elytra,
        slim,
    };
    let set = profile.name.is_some()
        || profile.id.is_some()
        || !profile.properties.is_empty()
        || profile.texture.is_some()
        || profile.cape.is_some()
        || profile.elytra.is_some()
        || profile.slim.is_some();
    set.then_some(profile)
}

fn player_name(name: &str) -> Option<String> {
    (1..=16)
        .contains(&name.chars().count())
        .then(|| name.to_owned())
}

fn optional_skin(map: &Compound, key: &str) -> Option<Option<String>> {
    match map.get(key) {
        None => Some(None),
        Some(tag) => {
            let text = tag.as_str()?;
            (!text.is_empty() && text.chars().count() <= 32767).then(|| Some(text.to_owned()))
        }
    }
}

fn property_of(tag: &Tag) -> Option<components::ProfileProperty> {
    let map = tag.as_compound()?;
    let name = map.get("name").and_then(Tag::as_str)?;
    let value = map.get("value").and_then(Tag::as_str)?;
    if name.is_empty()
        || name.chars().count() > 64
        || value.is_empty()
        || value.chars().count() > 32767
    {
        return None;
    }
    let signature = match map.get("signature") {
        None => None,
        Some(tag) => {
            let signature = tag.as_str()?;
            if signature.is_empty() || signature.chars().count() > 1024 {
                return None;
            }
            Some(signature.to_owned())
        }
    };
    Some(components::ProfileProperty {
        name: name.to_owned(),
        value: value.to_owned(),
        signature,
    })
}

fn uuid_from_tag(tag: &Tag) -> Option<uuid::Uuid> {
    match tag {
        Tag::IntArray(ints) => uuid_from_ints(ints),
        Tag::List(list) => {
            let ints = list
                .iter()
                .map(|entry| entry.as_i64().and_then(|n| i32::try_from(n).ok()))
                .collect::<Option<Vec<_>>>()?;
            uuid_from_ints(&ints)
        }
        Tag::String(text) => uuid::Uuid::parse_str(text).ok(),
        _ => None,
    }
}

fn uuid_from_ints(ints: &[i32]) -> Option<uuid::Uuid> {
    if ints.len() != 4 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, value) in ints.iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    Some(uuid::Uuid::from_bytes(bytes))
}

fn uuid_ints(id: uuid::Uuid) -> Vec<i32> {
    let bytes = id.as_bytes();
    (0..4)
        .map(|index| {
            i32::from_be_bytes([
                bytes[index * 4],
                bytes[index * 4 + 1],
                bytes[index * 4 + 2],
                bytes[index * 4 + 3],
            ])
        })
        .collect()
}

pub fn json_to_tag(v: &Value) -> Tag {
    match v {
        Value::Null => Tag::String(String::new()),
        Value::Bool(b) => Tag::Byte(*b as i8),
        Value::Number(n) => match n.as_i64() {
            Some(i) if i32::try_from(i).is_ok() => Tag::Int(i as i32),
            Some(i) => Tag::Long(i),
            None => Tag::Double(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => Tag::String(s.clone()),
        Value::Array(a) => Tag::List(a.iter().map(json_to_tag).collect()),
        Value::Object(o) => {
            Tag::Compound(o.iter().map(|(k, v)| (k.clone(), json_to_tag(v))).collect())
        }
    }
}

/// NBT → JSON; байт 0/1 — флаг стиля (`bold` и т. п.).
pub fn tag_to_json(t: &Tag) -> Value {
    match t {
        Tag::Byte(0) => Value::Bool(false),
        Tag::Byte(1) => Value::Bool(true),
        Tag::Byte(b) => Value::from(*b),
        Tag::Short(v) => Value::from(*v),
        Tag::Int(v) => Value::from(*v),
        Tag::Long(v) => Value::from(*v),
        Tag::Float(v) => Value::from(*v as f64),
        Tag::Double(v) => Value::from(*v),
        Tag::String(s) => Value::String(s.clone()),
        Tag::List(l) => Value::Array(l.iter().map(tag_to_json).collect()),
        Tag::Compound(c) => {
            Value::Object(c.iter().map(|(k, v)| (k.clone(), tag_to_json(v))).collect())
        }
        Tag::ByteArray(a) => Value::from(a.iter().map(|&b| b as i64).collect::<Vec<_>>()),
        Tag::IntArray(a) => Value::from(a.clone()),
        Tag::LongArray(a) => Value::from(a.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Тесты делят глобальный реестр эффектов (`components::set_effects`):
    /// параллельный прогон иначе затирает имена эффектов друг друга.
    static EFFECTS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn effects_guard() -> std::sync::MutexGuard<'static, ()> {
        EFFECTS_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// По стопке на компонент: line, NBT и сеть туда-обратно без потерь.
    #[test]
    fn every_component_survives_line_nbt_and_network() {
        use chunkwake_protocol::inventory::{read_stack, write_stack};
        use chunkwake_protocol::{Reader, Writer, components as c};
        use std::sync::atomic::Ordering::Relaxed;

        let _effects = effects_guard();
        c::install_component_types(&std::collections::HashMap::from([
            ("minecraft:enchantments".into(), 12),
            ("minecraft:lore".into(), 3),
        ]));
        for (id, component) in [
            &c::ENCHANTMENTS_COMPONENT,
            &c::STORED_ENCHANTMENTS_COMPONENT,
            &c::CUSTOM_NAME_COMPONENT,
            &c::LORE_COMPONENT,
            &c::CUSTOM_DATA_COMPONENT,
            &c::CONTAINER_COMPONENT,
            &c::BUNDLE_CONTENTS_COMPONENT,
            &c::CHARGED_PROJECTILES_COMPONENT,
            &c::USE_REMAINDER_COMPONENT,
            &c::MAX_STACK_SIZE_COMPONENT,
            &c::MAX_DAMAGE_COMPONENT,
            &c::ENCHANTABLE_COMPONENT,
            &c::GLIDER_COMPONENT,
            &c::DAMAGE_RESISTANT_COMPONENT,
            &c::JUKEBOX_PLAYABLE_COMPONENT,
            &c::LODESTONE_TRACKER_COMPONENT,
            &c::ITEM_NAME_COMPONENT,
            &c::ITEM_MODEL_COMPONENT,
            &c::TOOLTIP_STYLE_COMPONENT,
            &c::GLINT_OVERRIDE_COMPONENT,
            &c::DYED_COLOR_COMPONENT,
            &c::INSTRUMENT_COMPONENT,
            &c::POTION_CONTENTS_COMPONENT,
            &c::RECIPES_COMPONENT,
            &c::CONTAINER_LOOT_COMPONENT,
            &c::MAP_ID_COMPONENT,
            &c::REPAIR_COST_COMPONENT,
            &c::UNBREAKABLE_COMPONENT,
        ]
        .into_iter()
        .enumerate()
        {
            component.store(400 + id as i32, Relaxed);
        }
        chunkwake_protocol::inventory::DAMAGE_COMPONENT.store(399, Relaxed);
        c::set_enchantments(vec![
            "minecraft:efficiency".into(),
            "minecraft:unbreaking".into(),
        ]);
        c::set_damage_types(vec!["minecraft:in_fire".into()]);
        c::set_jukebox_songs(vec!["minecraft:cat".into()]);
        c::set_instruments(vec!["minecraft:ponder_goat_horn".into()]);
        c::set_potions(vec!["minecraft:water".into()]);

        let names = |id: i32| Some(format!("minecraft:i{id}"));
        let ids = |name: &str| name.strip_prefix("minecraft:i")?.parse::<i32>().ok();
        let stack = |item: i32, e: Extra| Stack {
            extra: c::intern(e),
            ..Stack::new(item, 1)
        };
        let enchanted = Stack {
            damage: 7,
            ..stack(
                2,
                Extra {
                    enchantments: vec![(0, 5), (1, 3)],
                    custom_name: Some(r#"{"text":"Кирка"}"#.into()),
                    max_damage: Some(5000),
                    ..Extra::default()
                },
            )
        };
        let nested = stack(
            3,
            Extra {
                bundle: vec![enchanted, Stack::new(4, 9)],
                bundle_selected: -1,
                ..Extra::default()
            },
        );
        let cases = [
            Extra {
                container: vec![Some(enchanted), None, Some(nested), Some(Stack::new(5, 64))],
                ..Extra::default()
            },
            Extra {
                bundle: vec![enchanted],
                bundle_selected: -1,
                ..Extra::default()
            },
            Extra {
                charged: vec![enchanted],
                ..Extra::default()
            },
            Extra {
                use_remainder: Some(enchanted),
                ..Extra::default()
            },
            Extra {
                max_stack_size: Some(16),
                ..Extra::default()
            },
            Extra {
                max_damage: Some(300),
                ..Extra::default()
            },
            Extra {
                enchantable: Some(15),
                ..Extra::default()
            },
            Extra {
                glider: true,
                ..Extra::default()
            },
            Extra {
                damage_resistant: Some(vec!["#minecraft:is_fire".into()]),
                ..Extra::default()
            },
            Extra {
                damage_resistant: Some(vec!["minecraft:in_fire".into()]),
                ..Extra::default()
            },
            Extra {
                jukebox_playable: Some("minecraft:cat".into()),
                ..Extra::default()
            },
            Extra {
                lodestone: Some(c::Lodestone {
                    target: Some(("minecraft:the_nether".into(), [-30_000, -64, 12])),
                    tracked: true,
                }),
                ..Extra::default()
            },
            Extra {
                lodestone: Some(c::Lodestone {
                    target: None,
                    tracked: false,
                }),
                ..Extra::default()
            },
            Extra {
                removed: vec!["minecraft:lore".into()],
                ..Extra::default()
            },
            Extra {
                custom_data: Some(compound_to_net(&Compound::from([(
                    "k".into(),
                    Tag::Long(1 << 40),
                )]))),
                ..Extra::default()
            },
            Extra {
                item_name: Some(r#""Камень""#.into()),
                item_model: Some("minecraft:apple".into()),
                tooltip_style: Some("minecraft:default".into()),
                glint_override: Some(true),
                dyed_color: Some(0x12_34_56),
                instrument: Some(0),
                unbreakable: true,
                repair_cost: 3,
                map_id: Some(4),
                ..Extra::default()
            },
            Extra {
                stored: vec![(1, 2)],
                lore: vec![r#""строка""#.into()],
                potion: Some(0),
                potion_color: Some(255),
                potion_name: Some("healing".into()),
                ..Extra::default()
            },
            Extra {
                recipes: vec!["minecraft:stick".into()],
                container_loot: Some(r#"{loot_table:"minecraft:chests/igloo",seed:42L}"#.into()),
                ..Extra::default()
            },
        ];
        for e in cases {
            let s = stack(1, e);
            let line = to_line(s, "minecraft:i1");
            assert_eq!(from_line(&line, ids), Some(s), "line: {line}");
            let nbt = named_nbt(s, "minecraft:i1", &names).unwrap();
            assert_eq!(from_nbt(&nbt, ids), Some(s), "nbt: {nbt:?}");
            let mut w = Writer::new();
            write_stack(&mut w, Some(s));
            let mut r = Reader::new(&w.buf);
            let back = read_stack(&mut r).unwrap();
            assert_eq!(back, Some(s), "net: {line}");
            assert!(r.remaining().is_empty(), "хвост: {line}");
        }

        // Непонятые компоненты: в сеть не идут, но line и NBT их не теряют.
        let fish = stack(
            1,
            Extra {
                other: vec![("minecraft:axolotl/variant".into(), "\"cyan\"".into())],
                ..Extra::default()
            },
        );
        assert_eq!(from_line(&to_line(fish, "minecraft:i1"), ids), Some(fish));
        let nbt = named_nbt(fish, "minecraft:i1", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(fish));
    }

    /// Строка, как её шлёт Java: вложенные компоненты в `json`, компас и шалкер
    /// (`setData`) в `nbt_components`.
    #[test]
    fn java_line_nested_json_and_nbt_components() {
        components::set_enchantments(vec![
            "minecraft:efficiency".into(),
            "minecraft:unbreaking".into(),
        ]);
        let ids = |name: &str| name.strip_prefix("minecraft:i")?.parse::<i32>().ok();
        let line = concat!(
            "minecraft:i1 1 {\"container\":[null,{\"item\":2,\"count\":3,\"damage\":4,\"extra\":0,",
            "\"json\":{\"max_stack_size\":5}}],\"nbt_components\":{\"minecraft:lodestone_tracker\":",
            "\"{target:{dimension:\\\"minecraft:overworld\\\",pos:[I;1,64,-2]},tracked:1b}\"}}"
        );
        let e = components::get(from_line(line, ids).unwrap().extra);
        let inner = e.container[1].unwrap();
        assert!(e.container[0].is_none());
        assert_eq!((inner.item, inner.count, inner.damage), (2, 3, 4));
        assert_eq!(components::get(inner.extra).max_stack_size, Some(5));
        let target = e.lodestone.as_ref().unwrap().target.clone().unwrap();
        assert_eq!(target, ("minecraft:overworld".into(), [1, 64, -2]));
        assert!(e.other.is_empty());
    }

    #[test]
    fn hex_roundtrip() {
        let bytes: Vec<u8> = (0u8..=255).collect();
        let text = hex(&bytes);
        assert_eq!(text.len(), 512);
        assert_eq!(unhex(&text).as_deref(), Some(bytes.as_slice()));
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
        assert_eq!(hex(&[]), "");
        assert_eq!(unhex("").as_deref(), Some(&[][..]));
    }

    #[test]
    fn banner_patterns_round_trip_through_playerdata() {
        components::set_banner_pattern_names(vec!["minecraft:stripe_bottom".into()]);
        let stack = Stack {
            extra: components::intern(Extra {
                banner_patterns: vec![(0, 14)],
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let nbt = to_nbt(stack, "minecraft:white_banner").unwrap();
        let back = from_nbt(&nbt, |n| (n == "minecraft:white_banner").then_some(7)).unwrap();
        assert_eq!(back, stack);
    }

    #[test]
    fn base_color_round_trips_through_playerdata() {
        components::set_banner_pattern_names(vec!["minecraft:stripe_bottom".into()]);
        let stack = Stack {
            extra: components::intern(Extra {
                banner_patterns: vec![(0, 14)],
                base_color: Some(14),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let nbt = to_nbt(stack, "minecraft:red_banner").unwrap();
        let back = from_nbt(&nbt, |n| (n == "minecraft:red_banner").then_some(7)).unwrap();
        assert_eq!(back, stack);
    }

    #[test]
    fn rarity_round_trips_through_playerdata() {
        let stack = Stack {
            extra: components::intern(Extra {
                rarity: Some(3),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = to_nbt(stack, "minecraft:diamond_sword").unwrap();
        let back = from_nbt(&nbt, |n| (n == "minecraft:diamond_sword").then_some(1)).unwrap();
        assert_eq!(back, stack);
    }

    #[test]
    fn note_block_sound_round_trips_through_playerdata() {
        let stack = Stack {
            extra: components::intern(Extra {
                note_block_sound: Some("minecraft:block.note_block.basedrum".into()),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let nbt = to_nbt(stack, "minecraft:player_head").unwrap();
        let back = from_nbt(&nbt, |n| (n == "minecraft:player_head").then_some(7)).unwrap();
        assert_eq!(back, stack);
    }

    #[test]
    fn book_page_count_survives_playerdata_and_lectern_nbt() {
        let stack = Stack {
            extra: components::intern(Extra {
                book_pages: Some(5),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let nbt = to_nbt(stack, "minecraft:written_book").unwrap();
        assert_eq!(crate::redstone::book_pages(&nbt), 5);
        let restored = from_nbt(&nbt, |n| (n == "minecraft:written_book").then_some(7)).unwrap();
        assert_eq!(components::get(restored.extra).book_pages, Some(5));
    }

    #[test]
    fn books_round_trip_through_nbt_and_bridge_line() {
        let book = components::Book {
            written: true,
            pages: vec![
                ("{\"text\":\"Hi\"}".into(), None),
                ("\"plain\"".into(), None),
            ],
            title: ("Title".into(), None),
            author: "Steve".into(),
            generation: 2,
            resolved: false,
        };
        let stack = Stack {
            extra: components::intern(Extra {
                book_pages: Some(2),
                book: Some(book),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let nbt = to_nbt(stack, "minecraft:written_book").unwrap();
        // Ваниль: страницы подписанной книги — JSON строкой в `{raw: ...}`.
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let content = comps
            .get("minecraft:written_book_content")
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(content.get("generation").and_then(Tag::as_i64), Some(2));
        assert_eq!(crate::redstone::book_pages(&nbt), 2);
        let id = |n: &str| (n == "minecraft:written_book").then_some(7);
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
        let line = to_line(stack, "minecraft:written_book");
        assert!(line.contains("\"title\":\"Title\""), "{line}");
        assert_eq!(from_line(&line, id).unwrap(), stack);

        let draft = Stack {
            extra: components::intern(Extra {
                book_pages: Some(1),
                book: Some(components::Book::writable(vec![("a {b}".into(), None)])),
                ..Default::default()
            }),
            ..Stack::new(8, 1)
        };
        let id = |n: &str| (n == "minecraft:writable_book").then_some(8);
        let nbt = to_nbt(draft, "minecraft:writable_book").unwrap();
        assert_eq!(from_nbt(&nbt, id).unwrap(), draft);
        assert_eq!(
            from_line(&to_line(draft, "minecraft:writable_book"), id).unwrap(),
            draft
        );
    }

    #[test]
    fn trim_round_trips_through_playerdata() {
        components::set_trim_names(
            vec!["minecraft:gold".into()],
            vec!["minecraft:coast".into()],
        );
        let stack = Stack {
            extra: components::intern(Extra {
                trim: Some((0, 0)),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let nbt = to_nbt(stack, "minecraft:diamond_chestplate").unwrap();
        let trim = nbt["components"].as_compound().unwrap()["minecraft:trim"]
            .as_compound()
            .unwrap();
        assert_eq!(trim["material"].as_str(), Some("minecraft:gold"));
        assert_eq!(
            from_nbt(&nbt, |name| (name == "minecraft:diamond_chestplate")
                .then_some(7)),
            Some(stack)
        );
    }

    #[test]
    fn legacy_custom_model_data_and_unbreakable_round_trip() {
        let stack = Stack {
            extra: components::intern(Extra {
                custom_model_data: Some(components::CustomModelData::from_legacy(42)),
                unbreakable: true,
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:diamond_sword").then_some(7);
        let nbt = to_nbt(stack, "minecraft:diamond_sword").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let cmd = comps
            .get("minecraft:custom_model_data")
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(
            cmd.get("floats").and_then(Tag::as_list),
            Some(&[Tag::Float(42.0)][..])
        );
        assert_eq!(
            comps.get("minecraft:unbreakable"),
            Some(&Tag::Compound(Compound::new()))
        );
        assert_eq!(from_nbt(&nbt, id), Some(stack));

        let line = to_line(stack, "minecraft:diamond_sword");
        assert!(line.contains("\"custom_model_data\":42"), "{line}");
        assert!(line.contains("\"unbreakable\":true"), "{line}");
        assert_eq!(from_line(&line, id), Some(stack));
    }

    #[test]
    fn custom_model_data_reads_first_float_and_unbreakable_by_presence() {
        let nbt = Compound::from([
            ("id".into(), Tag::String("minecraft:paper".into())),
            ("count".into(), Tag::Int(1)),
            (
                "components".into(),
                Tag::Compound(Compound::from([
                    (
                        "minecraft:custom_model_data".into(),
                        Tag::Compound(Compound::from([
                            (
                                "floats".into(),
                                Tag::List(vec![Tag::Float(17.0), Tag::Float(99.0)]),
                            ),
                            ("flags".into(), Tag::List(vec![Tag::Byte(1)])),
                            ("strings".into(), Tag::List(vec![Tag::String("x".into())])),
                            ("colors".into(), Tag::List(vec![Tag::Int(0xff0000)])),
                        ])),
                    ),
                    (
                        "minecraft:unbreakable".into(),
                        Tag::Compound(Compound::new()),
                    ),
                ])),
            ),
        ]);
        let stack = from_nbt(&nbt, |n| (n == "minecraft:paper").then_some(3)).unwrap();
        let e = components::get(stack.extra);
        assert_eq!(
            e.custom_model_data,
            Some(components::CustomModelData {
                floats: vec![17.0f32.to_bits(), 99.0f32.to_bits()],
                flags: vec![true],
                strings: vec!["x".into()],
                colors: vec![0xff0000],
            })
        );
        assert!(e.unbreakable);
        let line = to_line(stack, "minecraft:paper");
        assert!(line.contains("\"strings\":[\"x\"]"), "{line}");
        assert_eq!(
            from_line(&line, |n| (n == "minecraft:paper").then_some(3)),
            Some(stack)
        );
    }

    #[test]
    fn lock_and_container_loot_round_trip_through_nbt_and_line() {
        let lock = r#"{items:"minecraft:paper"}"#;
        let loot = r#"{loot_table:"minecraft:chests/simple_dungeon",seed:42}"#;
        let stack = Stack {
            extra: components::intern(Extra {
                lock: Some(lock.into()),
                container_loot: Some(loot.into()),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:shulker_box").then_some(7);
        let nbt = to_nbt(stack, "minecraft:shulker_box").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        assert_eq!(
            comps
                .get("minecraft:lock")
                .map(crate::play::commands::snbt::format_tag),
            Some(lock.to_owned())
        );
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);

        let line = to_line(stack, "minecraft:shulker_box");
        assert_eq!(from_line(&line, id).unwrap(), stack);
    }

    #[test]
    fn block_entity_data_round_trips_through_nbt_and_line() {
        components::set_block_entity_types(vec![
            "minecraft:jukebox".into(),
            "minecraft:chest".into(),
            "minecraft:sign".into(),
        ]);
        let data = Compound::from([(
            "RecordItem".into(),
            Tag::Compound(Compound::from([
                ("id".into(), Tag::String("minecraft:music_disc_cat".into())),
                ("count".into(), Tag::Int(1)),
            ])),
        )]);
        let stack = Stack {
            extra: components::intern(Extra {
                block_entity_data: Some(components::BlockEntityData {
                    kind: 0,
                    tag: compound_to_net(&data),
                }),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:jukebox").then_some(7);
        let nbt = to_nbt(stack, "minecraft:jukebox").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let tag = comps
            .get("minecraft:block_entity_data")
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(
            tag.get("id").and_then(Tag::as_str),
            Some("minecraft:jukebox")
        );
        assert_eq!(tag.get("RecordItem"), data.get("RecordItem"));
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
        let line = to_line(stack, "minecraft:jukebox");
        assert_eq!(from_line(&line, id).unwrap(), stack);
    }

    #[test]
    fn entity_data_round_trips_through_nbt_and_line() {
        components::set_entity_types(vec![
            "minecraft:item_frame".into(),
            "minecraft:glow_item_frame".into(),
        ]);
        let data = Compound::from([
            ("ItemRotation".into(), Tag::Byte(3)),
            ("Invisible".into(), Tag::Byte(1)),
        ]);
        let stack = Stack {
            extra: components::intern(Extra {
                entity_data: Some(components::BlockEntityData {
                    kind: 0,
                    tag: compound_to_net(&data),
                }),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:item_frame").then_some(7);
        let nbt = to_nbt(stack, "minecraft:item_frame").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let tag = comps
            .get("minecraft:entity_data")
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(
            tag.get("id").and_then(Tag::as_str),
            Some("minecraft:item_frame")
        );
        assert_eq!(tag.get("ItemRotation"), data.get("ItemRotation"));
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
        let line = to_line(stack, "minecraft:item_frame");
        assert_eq!(from_line(&line, id).unwrap(), stack);
    }

    #[test]
    fn attribute_modifiers_round_trip_nbt_and_line() {
        let stack = Stack {
            extra: components::intern(Extra {
                attribute_modifiers: vec![
                    components::AttributeModifier {
                        attribute: "minecraft:generic.attack_damage".into(),
                        id: "minecraft:test_bonus".into(),
                        amount_bits: 2.5f64.to_bits(),
                        operation: "add_value".into(),
                        slot: Some("mainhand".into()),
                    },
                    components::AttributeModifier {
                        attribute: "minecraft:generic.armor".into(),
                        id: "minecraft:test_armor".into(),
                        amount_bits: 0.25f64.to_bits(),
                        operation: "add_multiplied_base".into(),
                        slot: None,
                    },
                ],
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:diamond_sword").then_some(7);
        let nbt = to_nbt(stack, "minecraft:diamond_sword").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let modifiers = comps
            .get("minecraft:attribute_modifiers")
            .and_then(Tag::as_compound)
            .and_then(|c| c.get("modifiers"))
            .and_then(Tag::as_list)
            .unwrap();
        assert_eq!(modifiers.len(), 2);
        assert_eq!(
            modifiers[0]
                .as_compound()
                .and_then(|c| c.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:test_bonus")
        );
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
        let line = to_line(stack, "minecraft:diamond_sword");
        assert_eq!(from_line(&line, id).unwrap(), stack);
    }

    #[test]
    fn potion_custom_effects_round_trip_nbt_and_line() {
        let _effects = effects_guard();
        components::set_effects(vec![
            "minecraft:speed".into(),
            "minecraft:poison".into(),
            "minecraft:regeneration".into(),
        ]);
        components::set_potions(vec!["minecraft:water".into()]);
        let stack = Stack {
            extra: components::intern(Extra {
                potion: Some(0),
                potion_effects: vec![
                    components::PotionEffect {
                        effect: 0,
                        amplifier: 1,
                        duration: 200,
                        ambient: false,
                        show_particles: true,
                        show_icon: true,
                    },
                    components::PotionEffect {
                        effect: 1,
                        amplifier: 0,
                        duration: 60,
                        ambient: true,
                        show_particles: false,
                        show_icon: true,
                    },
                ],
                potion_color: Some(0x12_34_56),
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:potion").then_some(7);
        let nbt = to_nbt(stack, "minecraft:potion").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let contents = comps
            .get("minecraft:potion_contents")
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(
            contents.get("custom_color").and_then(Tag::as_i64),
            Some(0x12_34_56)
        );
        let effects = contents
            .get("custom_effects")
            .and_then(Tag::as_list)
            .unwrap();
        assert_eq!(effects.len(), 2);
        assert_eq!(
            effects[0]
                .as_compound()
                .and_then(|c| c.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:speed")
        );
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
        let line = to_line(stack, "minecraft:potion");
        assert_eq!(from_line(&line, id).unwrap(), stack);
    }

    #[test]
    fn suspicious_stew_effect_round_trips_nbt_and_line() {
        let _effects = effects_guard();
        components::set_effects(vec![
            "minecraft:speed".into(),
            "minecraft:poison".into(),
            "minecraft:regeneration".into(),
        ]);
        let stack = Stack {
            extra: components::intern(Extra {
                suspicious: vec![components::PotionEffect {
                    effect: 1,
                    amplifier: 0,
                    duration: 160,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                }],
                ..Default::default()
            }),
            ..Stack::new(7, 1)
        };
        let id = |n: &str| (n == "minecraft:suspicious_stew").then_some(7);
        let nbt = to_nbt(stack, "minecraft:suspicious_stew").unwrap();
        let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
        let effects = comps
            .get("minecraft:suspicious_stew_effects")
            .and_then(Tag::as_list)
            .unwrap();
        assert_eq!(effects.len(), 1);
        assert_eq!(
            effects[0]
                .as_compound()
                .and_then(|c| c.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:poison")
        );
        assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
        let line = to_line(stack, "minecraft:suspicious_stew");
        assert_eq!(from_line(&line, id).unwrap(), stack);
    }

    #[test]
    fn container_contents_survive_nbt() {
        let names = |id: i32| {
            Some(
                match id {
                    10 => "minecraft:dirt",
                    11 => "minecraft:stone",
                    20 => "minecraft:shulker_box",
                    _ => return None,
                }
                .to_owned(),
            )
        };
        let ids = |name: &str| match name {
            "minecraft:dirt" => Some(10),
            "minecraft:stone" => Some(11),
            "minecraft:shulker_box" => Some(20),
            _ => None,
        };
        let stack = Stack {
            extra: components::intern(Extra {
                container: vec![Some(Stack::new(10, 3)), None, Some(Stack::new(11, 1))],
                ..Default::default()
            }),
            ..Stack::new(20, 1)
        };
        let nbt = named_nbt(stack, "minecraft:shulker_box", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
    }

    #[test]
    fn bundle_contents_survive_nbt() {
        let names = |id: i32| {
            Some(
                match id {
                    1 => "minecraft:bundle",
                    10 => "minecraft:dirt",
                    _ => return None,
                }
                .to_owned(),
            )
        };
        let ids = |name: &str| match name {
            "minecraft:bundle" => Some(1),
            "minecraft:dirt" => Some(10),
            _ => None,
        };
        let stack = Stack {
            extra: components::intern(Extra {
                bundle: vec![Stack::new(10, 3)],
                bundle_selected: -1,
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:bundle", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:bundle");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
    }

    #[test]
    fn knowledge_book_recipes_survive_nbt() {
        let names = |id: i32| (id == 1).then(|| "minecraft:knowledge_book".to_owned());
        let ids = |name: &str| (name == "minecraft:knowledge_book").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                recipes: vec!["minecraft:oak_planks".into(), "minecraft:stick".into()],
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:knowledge_book", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:knowledge_book");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
    }

    #[test]
    fn head_profile_survive_nbt() {
        let names = |id: i32| (id == 1).then(|| "minecraft:player_head".to_owned());
        let ids = |name: &str| (name == "minecraft:player_head").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                profile: Some(components::ItemProfile {
                    name: Some("Ada".into()),
                    id: Some(uuid::Uuid::nil()),
                    properties: vec![components::ProfileProperty {
                        name: "textures".into(),
                        value: "abc".into(),
                        signature: Some("sig".into()),
                    }],
                    texture: None,
                    cape: None,
                    elytra: None,
                    slim: Some(false),
                }),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:player_head", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:player_head");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        let tag = profile_tag(components::get(stack.extra).profile.as_ref().unwrap());
        let Tag::Compound(map) = tag else {
            panic!("profile")
        };
        assert!(matches!(map.get("id"), Some(Tag::IntArray(v)) if v == &vec![0, 0, 0, 0]));
    }

    #[test]
    fn pot_decorations_survive_nbt() {
        let names = |id: i32| match id {
            1 => Some("minecraft:decorated_pot".into()),
            4 => Some("minecraft:angler_pottery_sherd".into()),
            5 => Some("minecraft:brick".into()),
            _ => None,
        };
        let ids = |name: &str| match name {
            "minecraft:decorated_pot" => Some(1),
            "minecraft:angler_pottery_sherd" => Some(4),
            "minecraft:brick" => Some(5),
            _ => None,
        };
        let stack = Stack {
            extra: components::intern(Extra {
                pot_decorations: Some([Some(4), Some(5), None, None]),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:decorated_pot", &names).unwrap();
        let sides = nbt["components"].as_compound().unwrap()["minecraft:pot_decorations"]
            .as_compound()
            .unwrap();
        assert_eq!(
            sides
                .get("back")
                .and_then(Tag::as_compound)
                .and_then(|c| c.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:angler_pottery_sherd")
        );
        assert!(sides.get("right").is_none());
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:decorated_pot");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
    }

    #[test]
    fn consumable_round_trips() {
        let _effects = effects_guard();
        components::set_effects(vec![
            "minecraft:speed".into(),
            "minecraft:poison".into(),
            "minecraft:regeneration".into(),
        ]);
        let names = |id: i32| (id == 1).then(|| "minecraft:apple".to_owned());
        let ids = |name: &str| (name == "minecraft:apple").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                consumable: Some(components::Consumable {
                    seconds_bits: 0.5f32.to_bits(),
                    animation: 2,
                    sound: Some("minecraft:entity.generic.drink".into()),
                    particles: false,
                    effects: vec![components::ConsumeFx {
                        kind: components::ConsumeFx::APPLY,
                        probability_bits: 1.0f32.to_bits(),
                        apply: vec![components::PotionEffect {
                            effect: 0,
                            amplifier: 1,
                            duration: 200,
                            ..components::PotionEffect::default()
                        }],
                        remove: Vec::new(),
                        sound: None,
                        diameter_bits: 16.0f32.to_bits(),
                        directional: true,
                    }],
                }),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:apple", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:apple");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        let empty = consumable_from_tag(&Tag::Compound(Compound::new())).unwrap();
        assert_eq!(empty.seconds(), 1.6);
        assert_eq!(empty.animation, 1);
        assert!(empty.sound.is_none());
        assert!(empty.particles);
        assert!(empty.effects.is_empty());
    }

    #[test]
    fn equippable_round_trips() {
        let names = |id: i32| (id == 1).then(|| "minecraft:stick".to_owned());
        let ids = |name: &str| (name == "minecraft:stick").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                equippable: Some(components::Equippable {
                    slot: 4,
                    equip_sound: Some("minecraft:item.armor.equip_diamond".into()),
                    asset: Some("minecraft:diamond".into()),
                    camera_overlay: None,
                    allowed: Some(components::BlockSet::Tag(
                        "minecraft:can_wear_horse_armor".into(),
                    )),
                    dispensable: true,
                    swappable: false,
                    damage_on_hurt: false,
                    equip_on_interact: true,
                    can_be_sheared: true,
                    shearing_sound: None,
                }),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:stick", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:stick");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        let bare = equippable_from_tag(&Tag::Compound(Compound::from([(
            "slot".into(),
            Tag::String("head".into()),
        )])))
        .unwrap();
        assert_eq!(bare.slot, 4);
        assert!(bare.equip_sound.is_none());
        assert!(bare.dispensable);
        assert!(!bare.equip_on_interact);
        assert!(equippable_from_tag(&Tag::Compound(Compound::new())).is_none());
    }

    #[test]
    fn tool_round_trips() {
        let names = |id: i32| (id == 1).then(|| "minecraft:stick".to_owned());
        let ids = |name: &str| (name == "minecraft:stick").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                tool: Some(components::ItemTool {
                    default_speed_bits: 2.0f32.to_bits(),
                    damage_per_block: 2,
                    creative: false,
                    rules: vec![components::ItemToolRule {
                        blocks: components::BlockSet::Tag("minecraft:mineable/pickaxe".into()),
                        speed_bits: Some(8.0f32.to_bits()),
                        correct: Some(true),
                    }],
                }),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:stick", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:stick");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        assert!(tool_from_tag(&Tag::Compound(Compound::new())).is_none());
        let defaults = tool_from_tag(&Tag::Compound(Compound::from([(
            "rules".into(),
            Tag::List(vec![]),
        )])))
        .unwrap();
        assert_eq!(f32::from_bits(defaults.default_speed_bits), 1.0);
        assert_eq!(defaults.damage_per_block, 1);
        assert!(defaults.creative);
        assert!(defaults.rules.is_empty());
    }

    #[test]
    fn death_protection_round_trips() {
        let _effects = effects_guard();
        components::set_effects(vec![
            "minecraft:speed".into(),
            "minecraft:poison".into(),
            "minecraft:regeneration".into(),
        ]);
        let names = |id: i32| (id == 1).then(|| "minecraft:stick".to_owned());
        let ids = |name: &str| (name == "minecraft:stick").then_some(1);
        let effects = vec![
            components::ConsumeFx {
                kind: components::ConsumeFx::CLEAR,
                probability_bits: 1.0f32.to_bits(),
                apply: Vec::new(),
                remove: Vec::new(),
                sound: None,
                diameter_bits: 16.0f32.to_bits(),
                directional: true,
            },
            components::ConsumeFx {
                kind: components::ConsumeFx::APPLY,
                probability_bits: 1.0f32.to_bits(),
                apply: vec![components::PotionEffect {
                    effect: 0,
                    amplifier: 1,
                    duration: 900,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                }],
                remove: Vec::new(),
                sound: None,
                diameter_bits: 16.0f32.to_bits(),
                directional: true,
            },
        ];
        let stack = Stack {
            extra: components::intern(Extra {
                death_protection: Some(effects),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:stick", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:stick");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        let bare = death_protection_from_tag(&Tag::Compound(Compound::new())).unwrap();
        assert!(bare.is_empty());
    }

    #[test]
    fn use_cooldown_round_trips() {
        let names = |id: i32| (id == 1).then(|| "minecraft:chorus_fruit".to_owned());
        let ids = |name: &str| (name == "minecraft:chorus_fruit").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                use_cooldown: Some(components::UseCooldown {
                    seconds_bits: 1.0f32.to_bits(),
                    group: Some("minecraft:chorus_fruit".into()),
                }),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:chorus_fruit", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:chorus_fruit");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        assert!(use_cooldown_from_tag(&Tag::Compound(Compound::new())).is_none());
        let bare = use_cooldown_from_tag(&Tag::Compound(Compound::from([(
            "seconds".into(),
            Tag::Float(0.5),
        )])))
        .unwrap();
        assert_eq!(bare.ticks(), Some(10));
        assert!(bare.group.is_none());
    }

    #[test]
    fn food_round_trips() {
        let names = |id: i32| (id == 1).then(|| "minecraft:apple".to_owned());
        let ids = |name: &str| (name == "minecraft:apple").then_some(1);
        let stack = Stack {
            extra: components::intern(Extra {
                food: Some(components::FoodStats {
                    nutrition: 6,
                    saturation_bits: 1.2f32.to_bits(),
                    can_always_eat: true,
                }),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:apple", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:apple");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
        assert_eq!(
            food_from_tag(&Tag::Compound(Compound::new()))
                .unwrap()
                .nutrition,
            0
        );
        assert!(
            food_from_tag(&Tag::Compound(Compound::from([(
                "nutrition".into(),
                Tag::Int(-1)
            )])))
            .is_none()
        );
    }

    #[test]
    fn use_remainder_round_trips() {
        let names = |id: i32| match id {
            1 => Some("minecraft:honey_bottle".into()),
            10 => Some("minecraft:bucket".into()),
            _ => None,
        };
        let ids = |name: &str| match name {
            "minecraft:honey_bottle" => Some(1),
            "minecraft:bucket" => Some(10),
            _ => None,
        };
        let stack = Stack {
            extra: components::intern(Extra {
                use_remainder: Some(Stack::new(10, 1)),
                ..Extra::default()
            }),
            ..Stack::new(1, 1)
        };
        let nbt = named_nbt(stack, "minecraft:honey_bottle", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(stack));
        let line = to_line(stack, "minecraft:honey_bottle");
        assert_eq!(from_line(&line, ids).unwrap(), stack);
    }

    #[test]
    fn adventure_predicate_reads_tag_and_state() {
        let mut state = Compound::new();
        state.insert("axis".into(), Tag::String("y".into()));
        let mut map = Compound::new();
        map.insert("blocks".into(), Tag::String("#mineable/pickaxe".into()));
        map.insert("state".into(), Tag::Compound(state));
        let pred = adventure_from_tag(&Tag::Compound(map)).unwrap();
        assert!(matches!(
            &pred.predicates[0].blocks,
            Some(components::BlockSet::Tag(tag)) if tag == "minecraft:mineable/pickaxe"
        ));
        assert!(matches!(
            &pred.predicates[0].state[..],
            [(axis, components::StateExpect::Exact(value))] if axis == "axis" && value == "y"
        ));
        let mut nbt = Compound::new();
        nbt.insert("nbt".into(), Tag::Compound(Compound::new()));
        assert!(adventure_from_tag(&Tag::Compound(nbt)).is_none());
    }

    #[test]
    fn round_trip_with_components() {
        components::set_enchantments(vec![
            "minecraft:efficiency".into(),
            "minecraft:unbreaking".into(),
        ]);
        components::set_potions(vec!["minecraft:water".into()]);
        components::set_instruments(vec!["minecraft:ponder_goat_horn".into()]);
        let e = Extra {
            enchantments: vec![(0, 5), (1, 3)],
            stored: vec![(1, 2)],
            custom_name: Some(r#"{"text":"Кирка","italic":false}"#.into()),
            repair_cost: 5,
            trim: None,
            banner_patterns: Vec::new(),
            base_color: None,
            book_pages: None,
            book: None,
            lore: vec![r#""строка""#.into()],
            raw: None,
            raw_tail: None,
            rest: None,
            map_id: Some(12),
            map_post_processing: None,
            dyed_color: None,
            item_name: Some(r#""Visual Stone""#.into()),
            item_model: Some("minecraft:apple".into()),
            tooltip_style: Some("minecraft:default".into()),
            note_block_sound: None,
            rarity: None,
            lock: None,
            container_loot: None,
            block_entity_data: None,
            entity_data: None,
            hide_tooltip: true,
            hidden_components: Vec::new(),
            glint_override: Some(false),
            potion: Some(0),
            attribute_modifiers: Vec::new(),
            potion_effects: Vec::new(),
            potion_color: None,
            suspicious: Vec::new(),
            instrument: Some(0),
            fireworks: Some(components::Fireworks {
                flight: 2,
                explosions: vec![components::Explosion {
                    shape: 2,
                    colors: vec![0xff0000],
                    fade: vec![0x0000ff],
                    trail: true,
                    twinkle: false,
                }],
            }),
            explosion: None,
            charged: Vec::new(),
            container: Vec::new(),
            custom_model_data: Some(components::CustomModelData::from_legacy(9)),
            unbreakable: true,
            ominous_amplifier: None,
            block_state: None,
            bees: Vec::new(),
            sign_front: None,
            sign_back: None,
            bundle: Vec::new(),
            bundle_selected: 0,
            recipes: Vec::new(),
            profile: None,
            pot_decorations: None,
            can_place_on: None,
            can_break: None,
            use_remainder: None,
            food: None,
            consumable: None,
            use_cooldown: None,
            death_protection: None,
            tool: None,
            equippable: None,
            sulfur_content: None,
            bucket_entity: None,
            max_stack_size: None,
            max_damage: None,
            enchantable: None,
            glider: false,
            damage_resistant: None,
            jukebox_playable: None,
            lodestone: None,
            potion_name: None,
            removed: Vec::new(),
            other: Vec::new(),
            custom_data: Some(compound_to_net(&Compound::from([(
                "PublicBukkitValues".into(),
                Tag::Compound(Compound::from([
                    ("test:n".into(), Tag::Long(1 << 40)),
                    ("test:a".into(), Tag::IntArray(vec![1, -2])),
                    ("test:l".into(), Tag::List(vec![Tag::String("x".into())])),
                ])),
            )]))),
        };
        let s = Stack {
            item: 7,
            count: 1,
            damage: 12,
            extra: components::intern(e),
        };
        let c = to_nbt(s, "minecraft:diamond_pickaxe").unwrap();
        let comps = c["components"].as_compound().unwrap();
        assert_eq!(
            comps["minecraft:enchantments"].as_compound().unwrap()["minecraft:efficiency"],
            Tag::Int(5)
        );
        let back = from_nbt(&c, |n| (n == "minecraft:diamond_pickaxe").then_some(7)).unwrap();
        assert_eq!(
            comps["minecraft:item_model"].as_str(),
            Some("minecraft:apple")
        );
        assert_eq!(
            comps["minecraft:tooltip_style"].as_str(),
            Some("minecraft:default")
        );
        assert_eq!(comps["minecraft:item_name"].as_str(), Some("Visual Stone"));
        assert_eq!(
            comps["minecraft:tooltip_display"].as_compound().unwrap()["hide_tooltip"],
            Tag::Byte(1)
        );
        assert_eq!(comps["minecraft:enchantment_glint_override"], Tag::Byte(0));
        assert_eq!(
            comps["minecraft:potion_contents"].as_compound().unwrap()["potion"].as_str(),
            Some("minecraft:water")
        );
        let fw = comps["minecraft:fireworks"].as_compound().unwrap();
        assert_eq!(fw["flight_duration"], Tag::Byte(2));
        let ex = fw["explosions"].as_list().unwrap()[0]
            .as_compound()
            .unwrap();
        assert_eq!(ex["shape"].as_str(), Some("star"));
        assert_eq!(ex["colors"].as_list().unwrap()[0], Tag::Int(0xff0000));
        assert_eq!(ex["has_trail"], Tag::Byte(1));
        assert_eq!(
            comps["minecraft:instrument"].as_str(),
            Some("minecraft:ponder_goat_horn")
        );
        assert_eq!(back, s);
        components::install_component_types(&std::collections::HashMap::from([
            ("minecraft:enchantments".into(), 12),
            ("minecraft:lore".into(), 3),
        ]));
        let hidden = Stack {
            item: 1,
            count: 1,
            damage: 0,
            extra: components::intern(Extra {
                hidden_components: vec![3, 12],
                ..Extra::default()
            }),
        };
        let tagged = to_nbt(hidden, "minecraft:stone").unwrap();
        let names = tagged["components"].as_compound().unwrap()["minecraft:tooltip_display"]
            .as_compound()
            .unwrap()["hidden_components"]
            .as_list()
            .unwrap();
        assert_eq!(
            names,
            &[
                Tag::String("minecraft:lore".into()),
                Tag::String("minecraft:enchantments".into())
            ]
        );
        let restored = from_nbt(&tagged, |n| (n == "minecraft:stone").then_some(1)).unwrap();
        assert_eq!(restored, hidden);
        let line = to_line(s, "minecraft:diamond_pickaxe");
        assert_eq!(
            from_line(&line, |n| (n == "minecraft:diamond_pickaxe").then_some(7)),
            Some(s)
        );

        let potion = Stack {
            item: 3,
            count: 1,
            damage: 0,
            extra: components::intern(Extra {
                raw: Some(vec![1, 0, 42, 7]),
                ..Default::default()
            }),
        };
        let saved = to_nbt(potion, "minecraft:potion").unwrap();
        let loaded = from_nbt(&saved, |n| (n == "minecraft:potion").then_some(3)).unwrap();
        assert_eq!(loaded, potion);

        for st in [s, potion] {
            let line = to_line(st, "minecraft:x");
            assert!(line.starts_with("minecraft:x 1 {"), "{line}");
            assert_eq!(from_line(&line, |_| Some(st.item)), Some(st));
        }
        assert_eq!(
            from_line("minecraft:stone 3", |_| Some(1)),
            Some(Stack::new(1, 3))
        );
    }
}
