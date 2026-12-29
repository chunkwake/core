//! Атрибуты: базы, модификаторы и вклад снаряжения.
//!
//! Правки `/attribute` и плагинов, компонент `attribute_modifiers` предметов и
//! заводские модификаторы оружия и брони складываются здесь по правилам
//! `AttributeInstance.calculateValue`. У моба они лежат в нём самом
//! (`Mob::attrs`): без правок и снаряжения поле пустое, и чтение
//! скорости или здоровья ничего не стоит.

use chunkwake_data::enchanting::Enchanting;
use chunkwake_data::world::ItemInfo;
use chunkwake_protocol::components;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use std::sync::Arc;

/// Правка атрибута. `None` у базы — значение сущности по умолчанию.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttrState {
    pub base: Option<f64>,
    pub modifiers: Vec<AttrMod>,
}

#[chunkwake_units::own_unit]
impl AttrState {
    pub fn is_empty(&self) -> bool {
        self.base.is_none() && self.modifiers.is_empty()
    }
}

/// Модификатор: id, величина и операция (`add_value` = 0, база = 1, итог = 2).
#[derive(Clone, Debug, PartialEq)]
pub struct AttrMod {
    pub id: String,
    pub amount: f64,
    pub op: i32,
    /// `addTransientModifier`: в сохранение не идёт.
    pub transient: bool,
}

/// Модификатор вместе с атрибутом, которому он принадлежит.
#[derive(Clone, Debug, PartialEq)]
pub struct GearMod {
    pub attribute: String,
    pub id: String,
    pub amount: f64,
    pub op: i32,
}

/// Умолчание и границы атрибута из реестра (`RangedAttribute`).
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub base: f64,
    pub min: f64,
    pub max: f64,
}

#[chunkwake_units::own_unit]
impl Bounds {
    pub fn clamp(&self, v: f64) -> f64 {
        v.clamp(self.min, self.max)
    }
}

/// `Attribute.isClientSyncable`: остальные клиенту не посылают.
pub fn synced(name: &str) -> bool {
    !matches!(
        name,
        "minecraft:attack_damage"
            | "minecraft:attack_knockback"
            | "minecraft:follow_range"
            | "minecraft:knockback_resistance"
            | "minecraft:spawn_reinforcements"
            | "minecraft:tempt_range"
            | "minecraft:waypoint_transmit_range"
            | "minecraft:waypoint_receive_range"
    )
}

pub fn bounds(name: &str) -> Option<Bounds> {
    let (base, min, max) = match name {
        "minecraft:air_drag_modifier" => (1.0, 0.0, 2048.0),
        "minecraft:armor" => (0.0, 0.0, 30.0),
        "minecraft:armor_toughness" => (0.0, 0.0, 20.0),
        "minecraft:attack_damage" => (2.0, 0.0, 2048.0),
        "minecraft:attack_knockback" => (0.0, 0.0, 5.0),
        "minecraft:attack_speed" => (4.0, 0.0, 1024.0),
        "minecraft:below_name_distance" => (10.0, 0.0, 512.0),
        "minecraft:block_break_speed" => (1.0, 0.0, 1024.0),
        "minecraft:block_interaction_range" => (4.5, 0.0, 64.0),
        "minecraft:bounciness" => (0.0, 0.0, 1.0),
        "minecraft:burning_time" => (1.0, 0.0, 1024.0),
        "minecraft:camera_distance" => (4.0, 0.0, 32.0),
        "minecraft:entity_interaction_range" => (3.0, 0.0, 64.0),
        "minecraft:explosion_knockback_resistance" => (0.0, 0.0, 1.0),
        "minecraft:fall_damage_multiplier" => (1.0, 0.0, 100.0),
        "minecraft:flying_speed" => (0.4, 0.0, 1024.0),
        "minecraft:follow_range" => (32.0, 0.0, 2048.0),
        "minecraft:friction_modifier" => (1.0, 0.0, 2048.0),
        "minecraft:gravity" => (0.08, -1.0, 1.0),
        "minecraft:jump_strength" => (0.41999998688697815, 0.0, 32.0),
        "minecraft:knockback_resistance" => (0.0, -2.0, 1.0),
        "minecraft:luck" => (0.0, -1024.0, 1024.0),
        "minecraft:max_absorption" => (0.0, 0.0, 2048.0),
        "minecraft:max_health" => (20.0, 1.0, 1024.0),
        "minecraft:mining_efficiency" => (0.0, 0.0, 1024.0),
        "minecraft:movement_efficiency" => (0.0, 0.0, 1.0),
        "minecraft:movement_speed" => (0.7, 0.0, 1024.0),
        "minecraft:name_tag_distance" => (64.0, 0.0, 512.0),
        "minecraft:oxygen_bonus" => (0.0, 0.0, 1024.0),
        "minecraft:safe_fall_distance" => (3.0, -1024.0, 1024.0),
        "minecraft:scale" => (1.0, 0.0625, 16.0),
        "minecraft:sneaking_speed" => (0.3, 0.0, 1.0),
        "minecraft:spawn_reinforcements" => (0.0, 0.0, 1.0),
        "minecraft:step_height" => (0.6, 0.0, 10.0),
        "minecraft:submerged_mining_speed" => (0.2, 0.0, 20.0),
        "minecraft:sweeping_damage_ratio" => (0.0, 0.0, 1.0),
        "minecraft:tempt_range" => (10.0, 0.0, 2048.0),
        "minecraft:water_movement_efficiency" => (0.0, 0.0, 1.0),
        "minecraft:waypoint_receive_range" | "minecraft:waypoint_transmit_range" => {
            (0.0, 0.0, 60_000_000.0)
        }
        _ => return None,
    };
    Some(Bounds { base, min, max })
}

/// `AttributeInstance.calculateValue`: сложение, доли базы, доли итога.
pub fn combine(base: f64, mods: impl IntoIterator<Item = (f64, i32)>) -> f64 {
    let mut added = base;
    let mut multiplied_base = 0.0;
    let mut multiplied_total = 1.0;
    for (amount, op) in mods {
        match op {
            0 => added += amount,
            1 => multiplied_base += amount,
            _ => multiplied_total *= 1.0 + amount,
        }
    }
    added * (1.0 + multiplied_base) * multiplied_total
}

pub fn operation(token: &str) -> Option<i32> {
    Some(match token {
        "add_value" => 0,
        "add_multiplied_base" => 1,
        "add_multiplied_total" => 2,
        _ => return None,
    })
}

pub fn operation_name(op: i32) -> &'static str {
    match op {
        0 => "add_value",
        1 => "add_multiplied_base",
        _ => "add_multiplied_total",
    }
}

/// Полное имя атрибута: без пространства и с прежней приставкой `generic.`.
pub fn full_name(name: &str) -> String {
    let (space, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let path = ["generic.", "player.", "zombie."]
        .iter()
        .find_map(|p| path.strip_prefix(p))
        .unwrap_or(path);
    format!("{space}:{path}")
}

/// `ItemStack.forEachModifier` для слота: компонент предмета заменяет
/// заводские модификаторы целиком. Одинаковый id у двух предметов — один
/// модификатор: последний снимает прежний, как `addTransientModifier`.
pub fn stack_modifiers(stack: &Stack, info: Option<&ItemInfo>, slot: &str, out: &mut Vec<GearMod>) {
    let mut put = |attribute: String, id: String, amount: f64, op: i32| {
        out.retain(|m| m.id != id || m.attribute != attribute);
        out.push(GearMod {
            attribute,
            id,
            amount,
            op,
        });
    };
    if stack.extra != 0 {
        let extra = components::get(stack.extra);
        if !extra.attribute_modifiers.is_empty() {
            for m in &extra.attribute_modifiers {
                if m.slot
                    .as_deref()
                    .is_none_or(|g| crate::enchanting::in_group(g, slot))
                {
                    put(
                        full_name(&m.attribute),
                        m.id.clone(),
                        f64::from_bits(m.amount_bits),
                        operation(&m.operation).unwrap_or(0),
                    );
                }
            }
            return;
        }
        if extra
            .removed
            .iter()
            .any(|n| n == "minecraft:attribute_modifiers")
        {
            return;
        }
    }
    let Some(info) = info else { return };
    if slot == "mainhand" {
        for (name, amount) in [
            ("attack_damage", info.attack),
            ("attack_speed", info.attack_speed),
        ] {
            if amount != 0.0 {
                put(
                    format!("minecraft:{name}"),
                    format!("minecraft:base_{name}"),
                    f64::from(amount),
                    0,
                );
            }
        }
    }
    if info.equip != Some(slot) || (info.armor == 0.0 && info.toughness == 0.0) {
        return;
    }
    let id = match slot {
        "head" => "minecraft:armor.helmet",
        "chest" => "minecraft:armor.chestplate",
        "legs" => "minecraft:armor.leggings",
        "feet" => "minecraft:armor.boots",
        _ => "minecraft:armor.body",
    };
    // Стойкость 3 и `knockback_resistance` 0.1 есть только у незерита.
    let resistance = if info.toughness >= 3.0 { 0.1f32 } else { 0.0 };
    for (name, amount) in [
        ("minecraft:armor", info.armor),
        ("minecraft:armor_toughness", info.toughness),
        ("minecraft:knockback_resistance", resistance),
    ] {
        if amount != 0.0 {
            put(name.to_owned(), id.to_owned(), f64::from(amount), 0);
        }
    }
}

/// Правки атрибутов моба и вклад его снаряжения.
#[derive(Clone, Default)]
pub struct MobAttrs {
    pub states: Vec<(String, AttrState)>,
    gear: Vec<GearMod>,
    /// Снаряжение, по которому собран `gear`: предмет и компоненты.
    seen: [(i32, u32); 7],
    /// Правила чар: нужны, только если надето что-то зачарованное.
    rules: Option<Arc<Enchanting>>,
}

impl std::fmt::Debug for MobAttrs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MobAttrs")
            .field("states", &self.states)
            .field("gear", &self.gear)
            .finish_non_exhaustive()
    }
}

impl PartialEq for MobAttrs {
    fn eq(&self, o: &Self) -> bool {
        self.states == o.states && self.gear == o.gear
    }
}

/// Слоты моба в порядке `Mob::equipment`, затем броня скакуна.
const SLOTS: [&str; 7] = [
    "mainhand", "offhand", "feet", "legs", "chest", "head", "body",
];

#[chunkwake_units::own_unit]
impl MobAttrs {
    pub fn state(&self, name: &str) -> Option<&AttrState> {
        self.states.iter().find(|(n, _)| n == name).map(|(_, s)| s)
    }

    /// Правит атрибут; пустая правка не хранится.
    pub fn edit(&mut self, name: &str, change: impl FnOnce(&mut AttrState)) {
        let at = self.states.iter().position(|(n, _)| n == name);
        let at = at.unwrap_or_else(|| {
            self.states.push((name.to_owned(), AttrState::default()));
            self.states.len() - 1
        });
        change(&mut self.states[at].1);
        if self.states[at].1.is_empty() {
            self.states.remove(at);
        }
    }

    pub fn value(&self, name: &str, base: f64) -> f64 {
        let state = self.state(name);
        let mut gear = self.gear.iter().filter(|m| m.attribute == name).peekable();
        if state.is_none() && gear.peek().is_none() {
            return base;
        }
        let own = state.map_or(&[][..], |s| s.modifiers.as_slice());
        let value = combine(
            state.and_then(|s| s.base).unwrap_or(base),
            gear.map(|m| (m.amount, m.op))
                .chain(own.iter().map(|m| (m.amount, m.op))),
        );
        bounds(name).map_or(value, |b| b.clamp(value))
    }

    /// Модификаторы снаряжения одного атрибута (`getModifiers`).
    pub fn gear(&self, name: &str) -> Vec<(String, f64, i32)> {
        self.gear
            .iter()
            .filter(|m| m.attribute == name)
            .map(|m| (m.id.clone(), m.amount, m.op))
            .collect()
    }

    /// `LivingEntity.detectEquipmentUpdates`: снаряжение сменилось — его
    /// модификаторы собираются заново. Пустой ответ — менять нечего.
    pub fn refresh<'a>(
        attrs: &mut Option<Box<Self>>,
        worn: [Option<Stack>; 7],
        info: impl Fn(i32) -> Option<&'a ItemInfo>,
        rules: &Arc<Enchanting>,
    ) {
        if attrs.is_none() && worn.iter().all(Option::is_none) {
            return;
        }
        let seen = worn.map(|s| s.map_or((0, 0), |s| (s.item, s.extra)));
        if attrs.as_ref().is_some_and(|a| a.seen == seen) {
            return;
        }
        let a = attrs.get_or_insert_default();
        a.seen = seen;
        a.gear.clear();
        a.rules = None;
        for (slot, stack) in SLOTS.iter().zip(&worn) {
            let Some(stack) = stack else { continue };
            stack_modifiers(stack, info(stack.item), slot, &mut a.gear);
            if stack.extra != 0 && a.rules.is_none() {
                let extra = components::get(stack.extra);
                if !extra.enchantments.is_empty() {
                    a.rules = Some(rules.clone());
                }
            }
        }
        if let Some(rules) = &a.rules {
            let list = worn.map(|s| {
                s.filter(|s| s.extra != 0)
                    .map(|s| components::get(s.extra).enchantments.clone())
                    .unwrap_or_default()
            });
            let view: Vec<_> = SLOTS
                .iter()
                .copied()
                .zip(list.iter().map(Vec::as_slice))
                .collect();
            for (attribute, mods) in crate::enchanting::attribute_modifiers(rules, &view) {
                a.gear
                    .extend(mods.into_iter().map(|(id, amount, op)| GearMod {
                        attribute: attribute.clone(),
                        id,
                        amount,
                        op,
                    }));
            }
        }
    }

    /// `EnchantmentHelper.getDamageProtection` надетого снаряжения.
    pub fn protection(&self, worn: &[Option<Stack>; 7], damage_type: &str) -> f32 {
        let Some(rules) = &self.rules else { return 0.0 };
        let list = worn.map(|s| {
            s.filter(|s| s.extra != 0)
                .map(|s| components::get(s.extra).enchantments.clone())
                .unwrap_or_default()
        });
        let view: Vec<_> = SLOTS
            .iter()
            .copied()
            .zip(list.iter().map(Vec::as_slice))
            .collect();
        crate::enchanting::damage_protection(rules, &view, damage_type)
    }
}

/// `AttributeMap.save`: список `{id, base, modifiers}`; временные не пишутся.
pub fn to_nbt<'a>(states: impl Iterator<Item = (&'a str, f64, &'a AttrState)>) -> Vec<Tag> {
    states
        .map(|(name, base, state)| {
            let mut c = Compound::new();
            c.insert("id".into(), Tag::String(name.to_owned()));
            c.insert("base".into(), Tag::Double(state.base.unwrap_or(base)));
            let mods: Vec<Tag> = state
                .modifiers
                .iter()
                .filter(|m| !m.transient)
                .map(|m| {
                    let mut c = Compound::new();
                    c.insert("id".into(), Tag::String(m.id.clone()));
                    c.insert("amount".into(), Tag::Double(m.amount));
                    c.insert(
                        "operation".into(),
                        Tag::String(operation_name(m.op).to_owned()),
                    );
                    Tag::Compound(c)
                })
                .collect();
            if !mods.is_empty() {
                c.insert("modifiers".into(), Tag::List(mods));
            }
            Tag::Compound(c)
        })
        .collect()
}

/// `AttributeMap.load`. База, совпавшая с `default`, правкой не считается.
pub fn from_nbt(c: &Compound, default: impl Fn(&str) -> Option<f64>) -> Vec<(String, AttrState)> {
    let Some(Tag::List(list)) = c.get("attributes") else {
        return Vec::new();
    };
    let number = crate::snbt::number;
    let mut out = Vec::new();
    for tag in list {
        let Tag::Compound(a) = tag else { continue };
        let Some(Tag::String(id)) = a.get("id") else {
            continue;
        };
        let name = full_name(id);
        let base = a
            .get("base")
            .and_then(number)
            .filter(|b| default(&name).is_none_or(|d| (d - b).abs() > 1e-9));
        let mut state = AttrState {
            base,
            modifiers: Vec::new(),
        };
        if let Some(Tag::List(mods)) = a.get("modifiers") {
            for m in mods {
                let Tag::Compound(m) = m else { continue };
                let (Some(Tag::String(id)), Some(amount), Some(Tag::String(op))) = (
                    m.get("id"),
                    m.get("amount").and_then(number),
                    m.get("operation"),
                ) else {
                    continue;
                };
                state.modifiers.push(AttrMod {
                    id: id.clone(),
                    amount,
                    op: operation(op).unwrap_or(0),
                    transient: false,
                });
            }
        }
        if !state.is_empty() {
            out.push((name, state));
        }
    }
    out
}

/// `#minecraft:bypasses_armor` по ключу урона моба; `poison` и `melting` —
/// наши имена для `magic` и `on_fire`.
pub fn bypasses_armor(kind: &str) -> bool {
    matches!(
        kind.strip_prefix("minecraft:").unwrap_or(kind),
        "" | "on_fire"
            | "in_wall"
            | "cramming"
            | "drown"
            | "fly_into_wall"
            | "generic"
            | "wither"
            | "dragon_breath"
            | "starve"
            | "fall"
            | "ender_pearl"
            | "freeze"
            | "stalagmite"
            | "magic"
            | "indirect_magic"
            | "out_of_world"
            | "generic_kill"
            | "sonic_boom"
            | "outside_border"
            | "poison"
            | "melting"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sword() -> ItemInfo {
        ItemInfo {
            attack: 7.0,
            attack_speed: -2.4,
            ..ItemInfo::default()
        }
    }

    fn helmet() -> ItemInfo {
        ItemInfo {
            equip: Some("head"),
            armor: 3.0,
            toughness: 3.0,
            ..ItemInfo::default()
        }
    }

    fn stack(item: i32, extra: u32) -> Stack {
        Stack {
            item,
            count: 1,
            damage: 0,
            extra,
        }
    }

    fn custom(slot: Option<&str>) -> u32 {
        components::intern(components::Extra {
            attribute_modifiers: vec![components::AttributeModifier {
                attribute: "minecraft:generic.max_health".into(),
                id: "test:heart".into(),
                amount_bits: 4.0f64.to_bits(),
                operation: "add_value".into(),
                slot: slot.map(str::to_owned),
                display: Default::default(),
            }],
            ..Default::default()
        })
    }

    #[test]
    fn default_modifiers_follow_the_slot() {
        let mut out = Vec::new();
        stack_modifiers(&stack(1, 0), Some(&sword()), "offhand", &mut out);
        assert!(out.is_empty(), "меч бьёт только из основной руки");
        stack_modifiers(&stack(1, 0), Some(&sword()), "mainhand", &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].id, "minecraft:base_attack_damage");
        out.clear();
        stack_modifiers(&stack(2, 0), Some(&helmet()), "mainhand", &mut out);
        assert!(out.is_empty(), "шлем в руке не защищает");
        stack_modifiers(&stack(2, 0), Some(&helmet()), "head", &mut out);
        let names: Vec<_> = out.iter().map(|m| m.attribute.as_str()).collect();
        assert_eq!(
            names,
            [
                "minecraft:armor",
                "minecraft:armor_toughness",
                "minecraft:knockback_resistance"
            ]
        );
    }

    #[test]
    fn component_replaces_defaults_and_same_id_counts_once() {
        let mut out = Vec::new();
        let s = stack(1, custom(None));
        stack_modifiers(&s, Some(&sword()), "mainhand", &mut out);
        stack_modifiers(&s, Some(&sword()), "offhand", &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].attribute, "minecraft:max_health");
        out.clear();
        let s = stack(1, custom(Some("armor")));
        stack_modifiers(&s, None, "mainhand", &mut out);
        assert!(out.is_empty());
        stack_modifiers(&s, None, "legs", &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn mob_value_uses_base_gear_and_own_modifiers() {
        let info = [ItemInfo::default(), sword(), helmet()];
        let mut attrs = None;
        let mut worn = [None; 7];
        MobAttrs::refresh(&mut attrs, worn, |i| info.get(i as usize), &Arc::default());
        assert!(attrs.is_none(), "голому мобу хранить нечего");
        worn[0] = Some(stack(1, 0));
        worn[5] = Some(stack(2, 0));
        MobAttrs::refresh(&mut attrs, worn, |i| info.get(i as usize), &Arc::default());
        let a = attrs.as_mut().unwrap();
        assert_eq!(a.value("minecraft:attack_damage", 3.0), 10.0);
        assert_eq!(a.value("minecraft:armor", 2.0), 5.0);
        assert_eq!(a.value("minecraft:max_health", 20.0), 20.0);
        a.edit("minecraft:attack_damage", |s| {
            s.base = Some(1.0);
            s.modifiers.push(AttrMod {
                id: "test:double".into(),
                amount: 1.0,
                op: 2,
                transient: false,
            });
        });
        assert_eq!(a.value("minecraft:attack_damage", 3.0), 16.0);
        a.edit("minecraft:attack_damage", |s| *s = AttrState::default());
        assert!(a.states.is_empty());
        MobAttrs::refresh(
            &mut attrs,
            [None; 7],
            |i| info.get(i as usize),
            &Arc::default(),
        );
        assert_eq!(attrs.unwrap().value("minecraft:armor", 2.0), 2.0);
    }

    #[test]
    fn saved_attributes_come_back_without_transient_ones() {
        let state = AttrState {
            base: Some(40.0),
            modifiers: vec![
                AttrMod {
                    id: "a:kept".into(),
                    amount: 0.5,
                    op: 1,
                    transient: false,
                },
                AttrMod {
                    id: "a:gone".into(),
                    amount: 1.0,
                    op: 0,
                    transient: true,
                },
            ],
        };
        let mut c = Compound::new();
        c.insert(
            "attributes".into(),
            Tag::List(to_nbt([("minecraft:max_health", 20.0, &state)].into_iter())),
        );
        let back = from_nbt(&c, |_| Some(20.0));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].1.base, Some(40.0));
        assert_eq!(back[0].1.modifiers.len(), 1);
        assert!(from_nbt(&c, |_| Some(40.0))[0].1.base.is_none());
    }
}
