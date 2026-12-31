//! `/attribute`: база и модификаторы живых сущностей.
//!
//! Игрок получает набор `Player.createAttributes`, корова и остальные мобы —
//! `Mob.createMobAttributes` с их `movement_speed` и `max_health`.
//! Пакет `update_attributes` забирает ту же базу, поэтому `/attribute base set`
//! не затирается следующей отправкой скорости.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::selector::{Kind, Target};
use crate::attributes::{self, AttrMod, AttrState, Bounds, GearMod, operation};
use crate::mobs::Species;
use crate::play::PlayPlan;
use crate::survival::{self, OFFHAND};
use chunkwake_protocol::inventory::Slot;
use chunkwake_protocol::inventory::update_attribute;
use chunkwake_units::own_unit;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use uuid::Uuid;

#[own_unit]
impl PlayPlan {
    /// Дальность взаимодействия с сущностью для `isWithinEntityInteractionRange`.
    pub(crate) fn entity_interaction_range(&self, uuid: Uuid) -> f64 {
        self.interaction_range(uuid, "minecraft:entity_interaction_range", 2.0)
    }

    /// `Player.blockInteractionRange`: атрибут с модификатором творческого
    /// режима `creative_mode_block_range` (+0.5).
    pub(crate) fn block_interaction_range(&self, uuid: Uuid) -> f64 {
        self.interaction_range(uuid, "minecraft:block_interaction_range", 0.5)
    }

    /// `ServerPlayer.updateCreativeModeAttributes`: в творческом к дальности
    /// добавляется временный `ADD_VALUE` (+0.5 к блокам, +2 к сущностям).
    fn interaction_range(&self, uuid: Uuid, name: &str, creative_bonus: f64) -> f64 {
        let bounds = attributes::bounds(name).expect("vanilla interaction range");
        let base = self.attribute_base(uuid, name, bounds.base);
        let mut mods = self.enchant_attribute_modifiers(uuid, name);
        let creative = self
            .live
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|p| p.game_mode == 1);
        if creative {
            mods.push((String::new(), creative_bonus, 0));
        }
        let mods = self.merge_attribute_modifiers(uuid, name, &mods);
        combine(base, &mods, &bounds)
    }

    /// База для пакета: правка команды или запасное значение сущности.
    pub(crate) fn attribute_base(&self, uuid: Uuid, name: &str, fallback: f64) -> f64 {
        self.entity_attributes
            .lock()
            .unwrap()
            .get(&uuid)
            .and_then(|map| map.get(name))
            .and_then(|state| state.base)
            .unwrap_or(fallback)
    }

    /// Модификаторы команды после уже собранных (эффекты, чары).
    pub(crate) fn merge_attribute_modifiers(
        &self,
        uuid: Uuid,
        name: &str,
        leading: &[(String, f64, i32)],
    ) -> Vec<(String, f64, i32)> {
        let mut out = leading.to_vec();
        let stored = self.entity_attributes.lock().unwrap();
        let Some(list) = stored.get(&uuid).and_then(|map| map.get(name)) else {
            return out;
        };
        for modifier in &list.modifiers {
            if out.iter().any(|(id, _, _)| id == &modifier.id) {
                continue;
            }
            out.push((modifier.id.clone(), modifier.amount, modifier.op));
        }
        out
    }

    /// Модификаторы чар и предметов в руках и на теле игрока, по атрибутам
    /// (`LivingEntity.detectEquipmentUpdates`).
    pub(crate) fn equipment_modifiers(
        &self,
        slots: &[Slot],
        held: usize,
    ) -> std::collections::BTreeMap<String, Vec<(String, f64, i32)>> {
        let worn = [
            ("mainhand", held),
            ("offhand", OFFHAND),
            ("head", 5),
            ("chest", 6),
            ("legs", 7),
            ("feet", 8),
        ]
        .map(|(name, i)| (name, slots.get(i).copied().flatten()));
        let mut gear: Vec<GearMod> = Vec::new();
        let mut enchantments: Vec<(&str, Vec<(i32, i32)>)> = Vec::new();
        for (slot, stack) in &worn {
            let Some(stack) = stack else { continue };
            let info = self.survival.items.get(stack.item as usize);
            attributes::stack_modifiers(stack, info, slot, &mut gear);
            if stack.extra != 0 {
                let extra = chunkwake_protocol::components::get(stack.extra);
                if !extra.enchantments.is_empty() {
                    enchantments.push((*slot, extra.enchantments.clone()));
                }
            }
        }
        let view: Vec<_> = enchantments
            .iter()
            .map(|(slot, list)| (*slot, list.as_slice()))
            .collect();
        let mut out = crate::enchanting::attribute_modifiers(&self.survival.enchanting, &view);
        for m in gear {
            out.entry(m.attribute)
                .or_default()
                .push((m.id, m.amount, m.op));
        }
        out
    }

    /// То же для одного атрибута по снимку игрока.
    pub(crate) fn enchant_attribute_modifiers(
        &self,
        uuid: Uuid,
        name: &str,
    ) -> Vec<(String, f64, i32)> {
        let (slots, selected, soul) = {
            let live = self.live.lock().unwrap();
            let Some(player) = live.get(&uuid) else {
                return Vec::new();
            };
            (player.slots, player.selected, player.extra.soul_speed)
        };
        let mut mods = self
            .equipment_modifiers(&slots, 36 + selected.min(8))
            .remove(name)
            .unwrap_or_default();
        mods.extend(crate::enchanting::soul_speed_modifier(name, soul));
        mods
    }

    /// Несколько атрибутов игрока разом: снаряжение разбирается один раз.
    pub(crate) fn gear_attributes<const N: usize>(
        &self,
        uuid: Uuid,
        names: [&str; N],
        slots: &[Slot],
        held: usize,
        effects: &[survival::Effect],
    ) -> [f64; N] {
        let mut gear = self.equipment_modifiers(slots, held);
        names.map(|name| {
            let Some(bounds) = player_bounds(name) else {
                return 0.0;
            };
            let mut mods = effect_modifiers(self, name, effects, false);
            mods.extend(gear.remove(name).unwrap_or_default());
            let mods = self.merge_attribute_modifiers(uuid, name, &mods);
            combine(self.attribute_base(uuid, name, bounds.base), &mods, &bounds)
        })
    }

    /// Значение атрибута игрока, пока его инвентарь и эффекты держит сессия.
    pub(crate) fn session_attribute(
        &self,
        uuid: Uuid,
        name: &str,
        inv: &survival::Inventory,
        effects: &[survival::Effect],
    ) -> f64 {
        let Some(bounds) = player_bounds(name) else {
            return 0.0;
        };
        let mut mods = effect_modifiers(self, name, effects, false);
        if let Some(gear) = self
            .equipment_modifiers(&inv.slots, inv.held_slot())
            .remove(name)
        {
            mods.extend(gear);
        }
        let mods = self.merge_attribute_modifiers(uuid, name, &mods);
        combine(self.attribute_base(uuid, name, bounds.base), &mods, &bounds)
    }

    /// Значение атрибута игрока по его снимку: для ударов со стороны.
    pub(crate) fn player_attribute(&self, uuid: Uuid, name: &str) -> f64 {
        let Some(bounds) = player_bounds(name) else {
            return 0.0;
        };
        let Some((slots, selected, effects, soul)) = self
            .live
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| (p.slots, p.selected, p.effects.clone(), p.extra.soul_speed))
        else {
            return bounds.base;
        };
        let mut mods = effect_modifiers(self, name, &effects, false);
        if let Some(gear) = self
            .equipment_modifiers(&slots, 36 + selected.min(8))
            .remove(name)
        {
            mods.extend(gear);
        }
        mods.extend(crate::enchanting::soul_speed_modifier(name, soul));
        let mods = self.merge_attribute_modifiers(uuid, name, &mods);
        combine(self.attribute_base(uuid, name, bounds.base), &mods, &bounds)
    }

    /// Правки атрибутов игрока для сохранения (`attributes`).
    pub(crate) fn saved_attributes(&self, uuid: Uuid) -> Vec<(String, AttrState)> {
        let map = self.entity_attributes.lock().unwrap();
        let mut out: Vec<_> = map
            .get(&uuid)
            .into_iter()
            .flatten()
            .map(|(name, state)| {
                let mut state = state.clone();
                state.modifiers.retain(|m| !m.transient);
                state.base = state.base.or_else(|| player_bounds(name).map(|b| b.base));
                (name.clone(), state)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Вход игрока: правки из файла. `true` — что-то поднято.
    pub(crate) fn load_attributes(&self, uuid: Uuid, saved: &[(String, AttrState)]) {
        let map: std::collections::HashMap<String, AttrState> = saved
            .iter()
            .filter_map(|(name, state)| {
                let bounds = player_bounds(name)?;
                let mut state = state.clone();
                state.base = state.base.filter(|b| (b - bounds.base).abs() > 1e-9);
                (!state.is_empty()).then(|| (name.clone(), state))
            })
            .collect();
        let mut all = self.entity_attributes.lock().unwrap();
        if map.is_empty() {
            all.remove(&uuid);
        } else {
            all.insert(uuid, map);
        }
    }

    /// `ServerPlayer.restoreFrom` после смерти: базы остаются, модификаторы нет.
    pub(crate) fn respawn_attributes(&self, uuid: Uuid) {
        if let Some(map) = self.entity_attributes.lock().unwrap().get_mut(&uuid) {
            map.retain(|_, s| {
                s.modifiers.clear();
                !s.is_empty()
            });
        }
        self.attribute_version.fetch_add(1, Ordering::Relaxed);
    }

    /// Атрибуты сменились не командой: приручение, порода.
    pub(crate) fn refresh_mob_attributes(&self, id: i32) {
        let packets = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else {
                return;
            };
            self.mob_attribute_packets(id, &e.mob)
        };
        for packet in packets {
            self.hub.send_about(id, packet);
        }
    }

    /// То же для жителя: скорость всегда, прочее — если его правили.
    pub(crate) fn villager_attribute_packets(
        &self,
        id: i32,
        v: &crate::play::villagers::Villager,
    ) -> Vec<Vec<u8>> {
        const SPEED: &str = "minecraft:movement_speed";
        let states = v.attrs.iter().flat_map(|a| &a.states);
        let edited = states
            .clone()
            .filter(|(name, _)| attributes::synced(name))
            .map(|(name, state)| (name.as_str(), Some(state)));
        let speed = states.clone().all(|(name, _)| name != SPEED);
        speed
            .then_some((SPEED, None))
            .into_iter()
            .chain(edited)
            .filter_map(|(name, state): (&str, Option<&AttrState>)| {
                let attribute = *self.survival.attributes.get(name)?;
                let base = state.and_then(|s| s.base).unwrap_or(v.attr_base(name));
                let mods: Vec<_> = state
                    .into_iter()
                    .flat_map(|s| &s.modifiers)
                    .map(|m| (m.id.clone(), m.amount, m.op))
                    .collect();
                let packet = self.ids.update_attributes;
                Some(update_attribute(packet, id, attribute, base, &mods))
            })
            .collect()
    }

    /// Атрибуты моба новому наблюдателю (`ServerEntity.sendPairingData`).
    pub(crate) fn mob_attribute_packets(&self, id: i32, mob: &crate::mobs::Mob) -> Vec<Vec<u8>> {
        // Кристалл Края не живой: на его атрибуты клиент отвечает ошибкой
        // («non-living entity») и отключается.
        if mob.synced_health().is_none() {
            return Vec::new();
        }
        // Случайная прибавка `finalizeSpawn` сюда не входит: `follow_range` и
        // `knockback_resistance` клиенту не шлют.
        let changed = |name: &str| {
            let attrs = mob.attrs.as_ref();
            attrs.is_some_and(|attrs| attrs.states.iter().any(|(n, _)| n == name))
        };
        // `ServerEntity.sendPairingData`: скорость шлётся всегда, прыжок — у
        // лошадей: под седоком моба двигает клиент и считает по ним.
        // Здоровье — у кубов и у тех, чей максимум не как у вида: по нему
        // рисуются сердца скакуна.
        let health = mob.attr_base("minecraft:max_health");
        let own_health = mob.species.is_cube()
            || mob.species == crate::mobs::Species::SulfurCube
            || health != Some(f64::from(mob.species.max_health()));
        // Клиент знает прыжок вида: 0,7 у лошадей, 0,5 у остальных.
        let jump = if matches!(
            mob.species,
            crate::mobs::Species::Horse
                | crate::mobs::Species::SkeletonHorse
                | crate::mobs::Species::ZombieHorse
        ) {
            0.7
        } else {
            0.5
        };
        let own_jump = mob.attr_base("minecraft:jump_strength") != Some(jump);
        let mut out: Vec<Vec<u8>> = ["minecraft:movement_speed"]
            .into_iter()
            .chain(own_jump.then_some("minecraft:jump_strength"))
            .chain(own_health.then_some("minecraft:max_health"))
            .filter(|name| !changed(name))
            .filter_map(|name| {
                let attribute = *self.survival.attributes.get(name)?;
                let base = mob.attr_base(name)?;
                let packet = self.ids.update_attributes;
                Some(update_attribute(packet, id, attribute, base, &[]))
            })
            .collect();
        let Some(attrs) = &mob.attrs else {
            return out;
        };
        let changed = attrs.states.iter().filter_map(|(name, state)| {
            if !attributes::synced(name) {
                return None;
            }
            let attribute = *self.survival.attributes.get(name)?;
            let base = state
                .base
                .or_else(|| mob.attr_base(name))
                .or_else(|| attributes::bounds(name).map(|b| b.base))?;
            let mut mods = attrs.gear(name);
            mods.extend(
                state
                    .modifiers
                    .iter()
                    .map(|m| (m.id.clone(), m.amount, m.op)),
            );
            Some(update_attribute(
                self.ids.update_attributes,
                id,
                attribute,
                base,
                &mods,
            ))
        });
        out.extend(changed);
        out
    }
}

/// `/attribute`.
pub(super) fn attribute(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(who) = input.word() else {
        return usage("/attribute <target> <attribute> <get|base|modifier>");
    };
    let Some(attribute_name) = input.word() else {
        return usage("/attribute <target> <attribute> <get|base|modifier>");
    };
    let selector = match super::selector::Selector::parse(who) {
        Ok(selector) => selector,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let single = selector.expects_single() || selector.kind == Kind::Self_;
    if !single {
        return failed("argument.entity.toomany", Vec::new());
    }
    let targets = match ctx.select(call.source, who, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(target) = targets.first() else {
        return failed("argument.entity.notfound.entity", Vec::new());
    };
    if targets.len() != 1 {
        return failed("argument.entity.toomany", Vec::new());
    }
    let _there = ctx.plan.enter(target);
    let name = match location(attribute_name) {
        Some(name) => name,
        None => return invalid_resource(attribute_name),
    };
    if !ctx.plan.survival.attributes.contains_key(&name) {
        return invalid_resource(&name);
    }
    let Some(bounds) = bounds_of(ctx.plan, target, &name) else {
        if profile(target).is_none() {
            return failed(
                "commands.attribute.failed.entity",
                vec![entity_name(target)],
            );
        }
        return failed(
            "commands.attribute.failed.no_attribute",
            vec![entity_name(target), json!({"text": name})],
        );
    };
    match input.word() {
        Some("get") => get_value(ctx, target, &name, &bounds, &mut input, false),
        Some("base") => base_command(ctx, target, &name, &bounds, &mut input),
        Some("modifier") => modifier_command(ctx, target, &name, &bounds, &mut input),
        _ => usage("/attribute <target> <attribute> <get|base|modifier>"),
    }
}

fn base_command(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    bounds: &Bounds,
    input: &mut args::Input<'_>,
) -> Outcome {
    match input.word() {
        Some("get") => get_value(ctx, target, name, bounds, input, true),
        Some("set") => set_base(ctx, target, name, bounds, input),
        Some("reset") => reset_base(ctx, target, name, bounds),
        _ => usage("/attribute <target> <attribute> base <get|set|reset>"),
    }
}

fn modifier_command(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    bounds: &Bounds,
    input: &mut args::Input<'_>,
) -> Outcome {
    match input.word() {
        Some("add") => add_modifier(ctx, target, name, bounds, input),
        Some("remove") => remove_modifier(ctx, target, name, input),
        Some("value") => match input.word() {
            Some("get") => modifier_value(ctx, target, name, input),
            _ => usage("/attribute <target> <attribute> modifier value get <id>"),
        },
        _ => usage("/attribute <target> <attribute> modifier <add|remove|value>"),
    }
}

fn get_value(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    bounds: &Bounds,
    input: &mut args::Input<'_>,
    base_only: bool,
) -> Outcome {
    let Some(scale) = scale_of(input) else {
        return usage("/attribute <target> <attribute> get [scale]");
    };
    let base = base_of(ctx.plan, target, name, bounds);
    let number = if base_only {
        base.clamp(bounds.min, bounds.max)
    } else {
        let mods = visible_modifiers(ctx.plan, target, name);
        combine(base, &mods, bounds)
    };
    let shown = number * scale;
    let key = if base_only {
        "commands.attribute.base_value.get.success"
    } else {
        "commands.attribute.value.get.success"
    };
    Outcome::Feedback(translate(
        key,
        vec![
            attribute_title(name),
            entity_name(target),
            Value::from(shown),
        ],
    ))
}

/// `Attribute.getDescriptionId`: имя атрибута на языке клиента.
fn attribute_title(name: &str) -> Value {
    let path = name.strip_prefix("minecraft:").unwrap_or(name);
    json!({"translate": format!("attribute.name.{path}")})
}

fn set_base(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    bounds: &Bounds,
    input: &mut args::Input<'_>,
) -> Outcome {
    let Some(token) = input.word() else {
        return usage("/attribute <target> <attribute> base set <value>");
    };
    let Some(value) = token.parse::<f64>().ok() else {
        return usage("/attribute <target> <attribute> base set <value>");
    };
    if input.word().is_some() {
        return usage("/attribute <target> <attribute> base set <value>");
    }
    let value = value.clamp(bounds.min, bounds.max);
    edit(ctx.plan, target, name, |state| state.base = Some(value));
    publish(ctx.plan, target, name, bounds);
    Outcome::Feedback(translate(
        "commands.attribute.base_value.set.success",
        vec![
            attribute_title(name),
            entity_name(target),
            Value::from(value),
        ],
    ))
}

fn reset_base(ctx: &Context<'_>, target: &Target, name: &str, bounds: &Bounds) -> Outcome {
    edit(ctx.plan, target, name, |state| state.base = None);
    publish(ctx.plan, target, name, bounds);
    Outcome::Feedback(translate(
        "commands.attribute.base_value.reset.success",
        vec![
            attribute_title(name),
            entity_name(target),
            Value::from(bounds.base),
        ],
    ))
}

fn add_modifier(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    bounds: &Bounds,
    input: &mut args::Input<'_>,
) -> Outcome {
    let (Some(id_token), Some(amount_token), Some(op_token)) =
        (input.word(), input.word(), input.word())
    else {
        return usage(
            "/attribute <target> <attribute> modifier add <id> <value> <add_value|add_multiplied_base|add_multiplied_total>",
        );
    };
    let Some(id) = location(id_token) else {
        return invalid_resource(id_token);
    };
    let Some(amount) = amount_token.parse::<f64>().ok() else {
        return usage(
            "/attribute <target> <attribute> modifier add <id> <value> <add_value|add_multiplied_base|add_multiplied_total>",
        );
    };
    let Some(op) = operation(op_token) else {
        return usage(
            "/attribute <target> <attribute> modifier add <id> <value> <add_value|add_multiplied_base|add_multiplied_total>",
        );
    };
    if input.word().is_some() {
        return usage(
            "/attribute <target> <attribute> modifier add <id> <value> <add_value|add_multiplied_base|add_multiplied_total>",
        );
    }
    let duplicate = with_state(ctx.plan, target, name, |state| {
        state.is_some_and(|s| s.modifiers.iter().any(|m| m.id == id))
    });
    if duplicate {
        return failed(
            "commands.attribute.failed.modifier_already_present",
            vec![
                json!({"text": id}),
                attribute_title(name),
                entity_name(target),
            ],
        );
    }
    edit(ctx.plan, target, name, |state| {
        state.modifiers.push(AttrMod {
            id: id.clone(),
            amount,
            op,
            transient: false,
        });
    });
    publish(ctx.plan, target, name, bounds);
    Outcome::Feedback(translate(
        "commands.attribute.modifier.add.success",
        vec![
            json!({"text": id}),
            attribute_title(name),
            entity_name(target),
        ],
    ))
}

fn remove_modifier(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    input: &mut args::Input<'_>,
) -> Outcome {
    let Some(id_token) = input.word() else {
        return usage("/attribute <target> <attribute> modifier remove <id>");
    };
    let Some(id) = location(id_token) else {
        return invalid_resource(id_token);
    };
    let Some(bounds) = bounds_of(ctx.plan, target, name) else {
        return failed(
            "commands.attribute.failed.no_attribute",
            vec![entity_name(target), json!({"text": name})],
        );
    };
    let mut removed = false;
    if with_state(ctx.plan, target, name, |s| s.is_some()) {
        edit(ctx.plan, target, name, |state| {
            let before = state.modifiers.len();
            state.modifiers.retain(|modifier| modifier.id != id);
            removed = state.modifiers.len() != before;
        });
    }
    if !removed {
        return failed(
            "commands.attribute.failed.no_modifier",
            vec![
                attribute_title(name),
                entity_name(target),
                json!({"text": id}),
            ],
        );
    }
    publish(ctx.plan, target, name, &bounds);
    Outcome::Feedback(translate(
        "commands.attribute.modifier.remove.success",
        vec![
            json!({"text": id}),
            attribute_title(name),
            entity_name(target),
        ],
    ))
}

fn modifier_value(
    ctx: &Context<'_>,
    target: &Target,
    name: &str,
    input: &mut args::Input<'_>,
) -> Outcome {
    let Some(id_token) = input.word() else {
        return usage("/attribute <target> <attribute> modifier value get <id>");
    };
    let Some(id) = location(id_token) else {
        return invalid_resource(id_token);
    };
    let Some(scale) = scale_of(input) else {
        return usage("/attribute <target> <attribute> modifier value get <id> [scale]");
    };
    let amount = with_state(ctx.plan, target, name, |state| {
        state?
            .modifiers
            .iter()
            .find(|modifier| modifier.id == id)
            .map(|modifier| modifier.amount)
    });
    let Some(amount) = amount else {
        return failed(
            "commands.attribute.failed.no_modifier",
            vec![
                attribute_title(name),
                entity_name(target),
                json!({"text": id}),
            ],
        );
    };
    Outcome::Feedback(translate(
        "commands.attribute.modifier.value.get.success",
        vec![
            json!({"text": id}),
            attribute_title(name),
            entity_name(target),
            Value::from(amount * scale),
        ],
    ))
}

/// Правка атрибута сущности: у моба она лежит в нём, у остальных — в общей карте.
fn with_state<R>(
    plan: &PlayPlan,
    target: &Target,
    name: &str,
    read: impl FnOnce(Option<&AttrState>) -> R,
) -> R {
    if target.game_mode.is_none()
        && let Some(e) = plan.sim().mobs.lock().unwrap().get(&target.entity_id)
    {
        return read(e.mob.attr_state(name).as_ref());
    }
    if target.game_mode.is_none()
        && let Some(v) = plan.sim().villagers.lock().unwrap().get(&target.entity_id)
    {
        return read(v.attrs.as_ref().and_then(|a| a.state(name)));
    }
    let map = plan.entity_attributes.lock().unwrap();
    read(map.get(&target.uuid).and_then(|map| map.get(name)))
}

fn base_of(plan: &PlayPlan, target: &Target, name: &str, bounds: &Bounds) -> f64 {
    with_state(plan, target, name, |s| s.and_then(|s| s.base)).unwrap_or(bounds.base)
}

/// Имена модификаторов атрибута для подсказок.
pub(super) fn modifier_ids(plan: &PlayPlan, target: &Target, name: &str) -> Vec<String> {
    let mods = visible_modifiers(plan, target, name);
    mods.into_iter().map(|(id, _, _)| id).collect()
}

fn visible_modifiers(plan: &PlayPlan, target: &Target, name: &str) -> Vec<(String, f64, i32)> {
    if target.game_mode.is_none() {
        let gear = plan
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&target.entity_id)
            .and_then(|e| Some(e.mob.attrs.as_ref()?.gear(name)));
        let mut mods = gear.unwrap_or_default();
        with_state(plan, target, name, |state| {
            for m in state.into_iter().flat_map(|s| &s.modifiers) {
                mods.push((m.id.clone(), m.amount, m.op));
            }
        });
        return mods;
    }
    let (effects, sprinting) = plan
        .live
        .lock()
        .unwrap()
        .get(&target.uuid)
        .map_or((Vec::new(), false), |p| (p.effects.clone(), p.sprinting));
    let mut mods = effect_modifiers(plan, name, &effects, sprinting);
    mods.extend(plan.enchant_attribute_modifiers(target.uuid, name));
    plan.merge_attribute_modifiers(target.uuid, name, &mods)
}

/// Атрибуты, которые меняют эффекты, кроме движения: их сессия шлёт клиенту
/// вместе с модификаторами снаряжения.
pub(crate) const EFFECT_ATTRIBUTES: [&str; 5] = [
    "minecraft:attack_damage",
    "minecraft:attack_speed",
    "minecraft:luck",
    "minecraft:max_absorption",
    "minecraft:max_health",
];

/// `MobEffects`: модификаторы активных эффектов для атрибута.
pub(crate) fn effect_modifiers(
    plan: &PlayPlan,
    name: &str,
    effects: &[survival::Effect],
    sprinting: bool,
) -> Vec<(String, f64, i32)> {
    let amp = |effect: &str| {
        let id = *plan.survival.effects.get(effect)?;
        effects
            .iter()
            .find(|active| active.id == id)
            .map(|active| active.amplifier)
    };
    let table: &[(&str, f64, i32)] = match name {
        "minecraft:movement_speed" => {
            return survival::speed_modifiers(
                sprinting,
                amp("minecraft:speed"),
                amp("minecraft:slowness"),
            );
        }
        "minecraft:safe_fall_distance" => {
            return survival::safe_fall_modifiers(amp("minecraft:jump_boost"));
        }
        "minecraft:attack_damage" => &[("strength", 3.0, 0), ("weakness", -4.0, 0)],
        "minecraft:attack_speed" => &[
            ("haste", 0.1f32 as f64, 2),
            ("mining_fatigue", -0.1f32 as f64, 2),
        ],
        "minecraft:max_health" => &[("health_boost", 4.0, 0)],
        "minecraft:max_absorption" => &[("absorption", 4.0, 0)],
        "minecraft:luck" => &[("luck", 1.0, 0), ("unluck", -1.0, 0)],
        _ => return Vec::new(),
    };
    table
        .iter()
        .filter_map(|&(effect, amount, op)| {
            let level = f64::from(amp(&format!("minecraft:{effect}"))?) + 1.0;
            Some((format!("minecraft:effect.{effect}"), amount * level, op))
        })
        .collect()
}

fn publish(plan: &PlayPlan, target: &Target, name: &str, bounds: &Bounds) {
    let Some(&id) = plan.survival.attributes.get(name) else {
        return;
    };
    if target.entity_id < 0 || !attributes::synced(name) {
        return;
    }
    let mods = visible_modifiers(plan, target, name);
    let base = base_of(plan, target, name, bounds);
    let packet = update_attribute(
        plan.ids.update_attributes,
        target.entity_id,
        id,
        base,
        &mods,
    );
    if target.game_mode.is_some() {
        plan.send_to(target.uuid, packet);
        if name == "minecraft:max_health" {
            let max = plan.player_attribute(target.uuid, name) as f32;
            if let Some(live) = plan.live.lock().unwrap().get_mut(&target.uuid) {
                live.extra.max_health = max;
                live.health = live.health.min(max);
            }
        }
        // Сессия пересчитает максимум здоровья и прочее, что держит сама.
        plan.attribute_version.fetch_add(1, Ordering::Relaxed);
    } else {
        plan.broadcast_packet(packet);
    }
}

fn edit(plan: &PlayPlan, target: &Target, name: &str, change: impl FnOnce(&mut AttrState)) {
    if target.game_mode.is_none()
        && let Some(e) = plan.sim().mobs.lock().unwrap().get_mut(&target.entity_id)
    {
        e.mob.edit_attr(name, change);
        return;
    }
    if target.game_mode.is_none()
        && let Some(v) = plan
            .sim()
            .villagers
            .lock()
            .unwrap()
            .get_mut(&target.entity_id)
    {
        v.edit_attr(name, change);
        return;
    }
    let mut map = plan.entity_attributes.lock().unwrap();
    let states = map.entry(target.uuid).or_default();
    change(states.entry(name.to_owned()).or_default());
    if states.get(name).is_some_and(AttrState::is_empty) {
        states.remove(name);
    }
}

fn combine(base: f64, mods: &[(String, f64, i32)], bounds: &Bounds) -> f64 {
    bounds.clamp(attributes::combine(
        base,
        mods.iter().map(|(_, amount, op)| (*amount, *op)),
    ))
}

fn scale_of(input: &mut args::Input<'_>) -> Option<f64> {
    match input.word() {
        None => Some(1.0),
        Some(token) => token.parse().ok().filter(|_| input.word().is_none()),
    }
}

enum Profile {
    Player,
    Mob(Species),
    /// Житель и странствующий торговец (`Mob.createMobAttributes`).
    Villager,
}

fn profile(target: &Target) -> Option<Profile> {
    if target.game_mode.is_some() {
        Some(Profile::Player)
    } else if matches!(
        target.name.trim_start_matches("minecraft:"),
        "villager" | "wandering_trader"
    ) {
        Some(Profile::Villager)
    } else {
        Species::from_name(&target.name)
            .filter(|&species| species != Species::EndCrystal)
            .map(Profile::Mob)
    }
}

/// Умолчания атрибутов игрока (`Player.createAttributes`).
fn player_bounds(name: &str) -> Option<Bounds> {
    if !entity_has(&Profile::Player, name) {
        return None;
    }
    let mut bounds = attributes::bounds(name)?;
    match name {
        "minecraft:movement_speed" => bounds.base = survival::BASE_MOVEMENT_SPEED,
        "minecraft:jump_strength" => bounds.base = survival::BASE_JUMP_STRENGTH,
        "minecraft:gravity" => bounds.base = survival::BASE_GRAVITY,
        "minecraft:waypoint_transmit_range" | "minecraft:waypoint_receive_range" => {
            bounds.base = 60_000_000.0;
        }
        "minecraft:attack_damage" => bounds.base = 1.0,
        _ => {}
    }
    Some(bounds)
}

/// База атрибута игрока до правок.
pub(crate) fn player_base(name: &str) -> f64 {
    player_bounds(name).map_or(0.0, |b| b.base)
}

fn bounds_of(plan: &PlayPlan, target: &Target, name: &str) -> Option<Bounds> {
    let species = match profile(target)? {
        Profile::Player => return player_bounds(name),
        Profile::Villager => {
            let mut bounds = attributes::bounds(name)?;
            if !entity_has(&Profile::Villager, name) {
                return None;
            }
            let villagers = plan.sim().villagers.lock().unwrap();
            bounds.base = villagers.get(&target.entity_id)?.attr_base(name);
            return Some(bounds);
        }
        Profile::Mob(species) => species,
    };
    if !entity_has(&Profile::Mob(species), name) {
        return None;
    }
    let mut bounds = attributes::bounds(name)?;
    // База самого моба: у слизня и лошади она своя, а не вида.
    let own = plan
        .sim()
        .mobs
        .lock()
        .unwrap()
        .get(&target.entity_id)
        .and_then(|e| e.mob.attr_base(name));
    bounds.base = own.unwrap_or_else(|| match name {
        "minecraft:movement_speed" => species.speed(),
        "minecraft:max_health" => f64::from(species.max_health()),
        "minecraft:follow_range" => species.follow_range(),
        "minecraft:armor" => species.info().armor,
        "minecraft:knockback_resistance" => species.info().knockback_resistance,
        "minecraft:step_height" => species.info().step_height,
        "minecraft:attack_damage" => f64::from(species.attack_damage()),
        "minecraft:flying_speed" => species.flying_speed(),
        "minecraft:tempt_range" if species == Species::HappyGhast => 16.0,
        "minecraft:camera_distance" if species == Species::HappyGhast => 8.0,
        _ => bounds.base,
    });
    Some(bounds)
}

fn entity_has(profile: &Profile, name: &str) -> bool {
    if living(name) {
        return true;
    }
    match profile {
        Profile::Player => player_only(name),
        Profile::Villager => name == "minecraft:follow_range",
        Profile::Mob(species) => {
            (name == "minecraft:follow_range" && *species != Species::Mannequin)
                || (name == "minecraft:attack_damage"
                    && (species.is_monster()
                        || species.is_nautilus()
                        || species.attack_damage() > 0.0))
                || (name == "minecraft:tempt_range" && species.is_ageable())
                || (name == "minecraft:spawn_reinforcements" && species.is_zombie_like())
                || (name == "minecraft:flying_speed"
                    && matches!(
                        species,
                        Species::Allay
                            | Species::Bee
                            | Species::Ghast
                            | Species::HappyGhast
                            | Species::Parrot
                            | Species::Wither
                    ))
        }
    }
}

fn living(name: &str) -> bool {
    matches!(
        name,
        "minecraft:air_drag_modifier"
            | "minecraft:armor"
            | "minecraft:armor_toughness"
            | "minecraft:attack_knockback"
            | "minecraft:below_name_distance"
            | "minecraft:bounciness"
            | "minecraft:burning_time"
            | "minecraft:camera_distance"
            | "minecraft:entity_interaction_range"
            | "minecraft:explosion_knockback_resistance"
            | "minecraft:fall_damage_multiplier"
            | "minecraft:friction_modifier"
            | "minecraft:gravity"
            | "minecraft:jump_strength"
            | "minecraft:knockback_resistance"
            | "minecraft:max_absorption"
            | "minecraft:max_health"
            | "minecraft:movement_efficiency"
            | "minecraft:movement_speed"
            | "minecraft:name_tag_distance"
            | "minecraft:oxygen_bonus"
            | "minecraft:safe_fall_distance"
            | "minecraft:scale"
            | "minecraft:step_height"
            | "minecraft:water_movement_efficiency"
            | "minecraft:waypoint_transmit_range"
    )
}

fn player_only(name: &str) -> bool {
    matches!(
        name,
        "minecraft:attack_damage"
            | "minecraft:attack_speed"
            | "minecraft:block_break_speed"
            | "minecraft:block_interaction_range"
            | "minecraft:luck"
            | "minecraft:mining_efficiency"
            | "minecraft:sneaking_speed"
            | "minecraft:submerged_mining_speed"
            | "minecraft:sweeping_damage_ratio"
            | "minecraft:waypoint_receive_range"
    )
}

/// Умолчание атрибута (`Attribute.getDefaultValue` плагинов).
pub fn default_value(name: &str) -> Option<f64> {
    attributes::bounds(name).map(|b| b.base)
}

fn location(token: &str) -> Option<String> {
    let name = args::resource_name(token);
    let (namespace, path) = name.split_once(':')?;
    let ok = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'_' | b'.' | b'/' | b'-')
            })
    };
    (ok(namespace) && ok(path)).then_some(name)
}

fn entity_name(target: &Target) -> Value {
    target.shown()
}

fn invalid_resource(name: &str) -> Outcome {
    failed(
        "argument.resource.not_found",
        vec![
            Value::String(name.to_owned()),
            Value::String("minecraft:attribute".into()),
        ],
    )
}

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), Value::String("red".into()));
    }
    Outcome::Feedback(value)
}

/// Узлы сверены с `commands.json` 26.3.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, double, ent, resource_location};
    let scale = || Spec::arg_leaf("scale", GAMEMASTERS, double(f64::MIN, f64::MAX), attribute);
    let id = |exec: bool| {
        if exec {
            Spec::arg_leaf("id", GAMEMASTERS, resource_location(), attribute)
        } else {
            Spec::arg("id", GAMEMASTERS, resource_location(), Vec::new())
        }
    };
    let ops = ["add_multiplied_base", "add_multiplied_total", "add_value"]
        .into_iter()
        .map(|op| Spec::literal_leaf(op, GAMEMASTERS, attribute))
        .collect();
    let value = Spec::arg("value", GAMEMASTERS, double(f64::MIN, f64::MAX), ops);
    let add_id = id(false).with_children(vec![value]);
    let remove_id = id(true);
    let modifier_get_id = id(true).with_children(vec![scale()]);
    vec![
        Spec::group(
            "attribute",
            GAMEMASTERS,
            vec![Spec::arg(
                "target",
                GAMEMASTERS,
                ent(false, true),
                vec![Spec::arg(
                    "attribute",
                    GAMEMASTERS,
                    chunkwake_protocol::text::Parser::Resource("minecraft:attribute"),
                    vec![
                        Spec::group(
                            "base",
                            GAMEMASTERS,
                            vec![
                                Spec::exec("get", GAMEMASTERS, attribute, vec![scale()]),
                                Spec::literal_leaf("reset", GAMEMASTERS, attribute),
                                Spec::group(
                                    "set",
                                    GAMEMASTERS,
                                    vec![Spec::arg_leaf(
                                        "value",
                                        GAMEMASTERS,
                                        double(f64::MIN, f64::MAX),
                                        attribute,
                                    )],
                                ),
                            ],
                        ),
                        Spec::exec("get", GAMEMASTERS, attribute, vec![scale()]),
                        Spec::group(
                            "modifier",
                            GAMEMASTERS,
                            vec![
                                Spec::group("add", GAMEMASTERS, vec![add_id]),
                                Spec::group("remove", GAMEMASTERS, vec![remove_id]),
                                Spec::group(
                                    "value",
                                    GAMEMASTERS,
                                    vec![Spec::group("get", GAMEMASTERS, vec![modifier_get_id])],
                                ),
                            ],
                        ),
                    ],
                )],
            )],
        )
        .with_handler(attribute),
    ]
}

#[own_unit]
impl PlayPlan {
    /// `AttributeInstance` плагинов: `<uuid> <атрибут> <действие>…`, та же
    /// база, модификаторы и пакет `update_attributes`, что у `/attribute`.
    ///
    /// - `get` → `база значение умолчание`, затем `id величина операция` по
    ///   строке (видимые модификаторы: эффекты, чары, команды и плагины);
    ///   пусто — у сущности нет такого атрибута;
    /// - `base V` / `reset` / `add ID V OP` / `remove ID` → `1` или пусто;
    ///   повторный `add` → `0`.
    pub(crate) fn plugin_attribute(&self, line: &str) -> String {
        let mut it = line.split_whitespace();
        let (Some(uuid), Some(name), Some(action)) = (it.next(), it.next(), it.next()) else {
            return String::new();
        };
        let Ok(uuid) = uuid.parse::<Uuid>() else {
            return String::new();
        };
        let Some(target) = self.command_target(uuid) else {
            return String::new();
        };
        let Some(bounds) = bounds_of(self, &target, name) else {
            return String::new();
        };
        let ok = |done: bool| if done { "1".to_owned() } else { String::new() };
        match action {
            "get" => {
                let base = base_of(self, &target, name, &bounds);
                let mods = visible_modifiers(self, &target, name);
                let mut out = format!(
                    "{} {} {}",
                    base.clamp(bounds.min, bounds.max),
                    combine(base, &mods, &bounds),
                    bounds.base
                );
                for (id, amount, op) in mods {
                    out.push_str(&format!("\n{id} {amount} {op}"));
                }
                out
            }
            "base" => {
                let Some(v) = it.next().and_then(|v| v.parse::<f64>().ok()) else {
                    return String::new();
                };
                let v = v.clamp(bounds.min, bounds.max);
                edit(self, &target, name, |s| s.base = Some(v));
                publish(self, &target, name, &bounds);
                ok(true)
            }
            "reset" => {
                edit(self, &target, name, |s| s.base = None);
                publish(self, &target, name, &bounds);
                ok(true)
            }
            "add" | "transient" => {
                let (Some(id), Some(amount), Some(op)) = (
                    it.next().and_then(location),
                    it.next().and_then(|v| v.parse::<f64>().ok()),
                    it.next()
                        .and_then(|v| v.parse::<i32>().ok())
                        .filter(|o| (0..=2).contains(o)),
                ) else {
                    return String::new();
                };
                let mut added = false;
                edit(self, &target, name, |s| {
                    if !s.modifiers.iter().any(|m| m.id == id) {
                        s.modifiers.push(AttrMod {
                            id,
                            amount,
                            op,
                            transient: action == "transient",
                        });
                        added = true;
                    }
                });
                if added {
                    publish(self, &target, name, &bounds);
                }
                // `0` — такой уже есть; пустой ответ — сущности больше нет.
                u8::from(added).to_string()
            }
            "remove" => {
                let Some(id) = it.next().and_then(location) else {
                    return String::new();
                };
                let mut removed = false;
                edit(self, &target, name, |s| {
                    let before = s.modifiers.len();
                    s.modifiers.retain(|m| m.id != id);
                    removed = s.modifiers.len() != before;
                });
                if removed {
                    publish(self, &target, name, &bounds);
                }
                ok(removed)
            }
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_follow_attribute_math() {
        let bounds = Bounds {
            base: 0.1,
            min: 0.0,
            max: 1024.0,
        };
        let mods = vec![
            ("add".into(), 1.0, 0),
            ("base".into(), 1.0, 1),
            ("total".into(), 0.5, 2),
        ];
        // (0.1 + 1) * (1 + 1) * 1.5 = 3.3
        assert!((combine(0.1, &mods, &bounds) - 3.3).abs() < 1e-9);
    }
}
