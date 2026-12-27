//! Еда, питьё и их эффекты.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Рука с питьевым зельем: слот, предмет, компоненты, секунды. Наблюдатель не пьёт.
    pub(super) fn drink_use(
        &self,
        inv: &Inventory,
        hand: i32,
        dead: bool,
        mode: u8,
    ) -> Option<(usize, i32, u32, f32)> {
        if dead || mode == 3 {
            return None;
        }
        let slot = match hand {
            0 => inv.held_slot(),
            1 => survival::OFFHAND,
            _ => return None,
        };
        let stack = inv.slots.get(slot)?.as_ref()?;
        let drink = self.survival.items.get(stack.item as usize)?.drink?;
        let seconds = chunkwake_protocol::components::get(stack.extra)
            .consumable
            .as_ref()
            .map(chunkwake_protocol::components::Consumable::seconds)
            .unwrap_or(drink.seconds);
        Some((slot, stack.item, stack.extra, seconds))
    }

    /// Допить: в выживании бутылка вместо зелья, затем эффекты (`POTION_DRINK`).
    pub(super) async fn finish_drink(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        slot: usize,
        takes_damage: bool,
    ) -> Result<(), NetError> {
        let Some(stack) = state.inv.slots[slot] else {
            return Ok(());
        };
        if self
            .consume_cancelled(me.entry.uuid, Some(stack), slot)
            .await
        {
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
            return Ok(());
        }
        if let Some((feet, _, _)) = self.player_at(me.entry.uuid) {
            self.emit_vibration_from(feet, "minecraft:drink", me.entry.uuid);
        }
        if takes_damage {
            let defined = self
                .survival
                .items
                .get(stack.item as usize)
                .and_then(|i| i.drink)
                .map(|d| d.remainder)
                .filter(|&id| id >= 0)
                .map(|id| Stack::new(id, 1));
            let remainder = chunkwake_protocol::components::get(stack.extra)
                .use_remainder
                .filter(|rest| rest.count > 0)
                .or(defined);
            if stack.count <= 1 {
                state.inv.slots[slot] = remainder;
            } else {
                state.inv.slots[slot] = Some(Stack {
                    count: stack.count - 1,
                    ..stack
                });
                if let Some(rest) = remainder {
                    let _ = state.inv.add_stack(rest, 64);
                }
            }
            self.send_inventory(conn, &mut state.inv).await?;
        }
        let mut list = self.potion_effects(stack.extra);
        if self.item_name(stack.item) == "minecraft:ominous_bottle"
            && let Some(&id) = self.survival.effects.get("minecraft:bad_omen")
        {
            let amp = chunkwake_protocol::components::get(stack.extra)
                .ominous_amplifier
                .unwrap_or(0);
            list.push(survival::Effect::ominous_bottle(id, amp));
        }
        for e in list {
            if !survival::will_apply(&state.vitals.effects, e, false) {
                continue;
            }
            let old = state.vitals.effect(e.id).copied();
            let action = if old.is_some() { "CHANGED" } else { "ADDED" };
            let name = self.effect_name(e.id).unwrap_or_default();
            if self
                .potion_cancelled(
                    me.entry.uuid,
                    "POTION_DRINK",
                    action,
                    name,
                    Some(&e),
                    old.as_ref(),
                )
                .await
            {
                continue;
            }
            self.grant_effect(
                conn,
                me,
                &mut state.vitals,
                &mut state.inv,
                &mut state.xp,
                takes_damage,
                e,
                false,
                false,
            )
            .await?;
        }
        self.apply_consume(conn, me, state, stack.item, stack.extra, takes_damage)
            .await?;
        self.arm_item_cooldown(conn, me.entry.uuid, stack.item, stack.extra)
            .await?;
        conn.send(&chunkwake_protocol::inventory::entity_event(
            self.ids.entity_event,
            me.entity_id,
            chunkwake_protocol::inventory::ENTITY_EVENT_USE_ITEM_COMPLETE,
        ))
        .await?;
        Ok(())
    }

    /// `Consumable.onConsume`: эффекты еды и питья из данных предмета.
    pub(super) async fn apply_consume(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        item: i32,
        extra: u32,
        takes_damage: bool,
    ) -> Result<(), NetError> {
        if let Some(item) = chunkwake_protocol::components::get(extra)
            .consumable
            .clone()
        {
            return self
                .apply_stack_consume(conn, me, state, &item.effects, takes_damage)
                .await;
        }
        let effects = self
            .survival
            .items
            .get(item as usize)
            .map(|info| info.consume)
            .unwrap_or(&[]);
        for effect in effects {
            if effect.probability < 1.0 && rand::random::<f32>() >= effect.probability {
                continue;
            }
            match effect.kind {
                chunkwake_data::world::ConsumeKind::Apply => {
                    for spec in effect.effects {
                        let Some(&id) = self.survival.effects.get(spec.id) else {
                            continue;
                        };
                        self.grant_effect(
                            conn,
                            me,
                            &mut state.vitals,
                            &mut state.inv,
                            &mut state.xp,
                            takes_damage,
                            survival::Effect::plain(id, spec.amplifier, spec.duration),
                            false,
                            false,
                        )
                        .await?;
                    }
                }
                chunkwake_data::world::ConsumeKind::Clear => {
                    self.revoke_effects(conn, me, &mut state.vitals, None, false)
                        .await?;
                }
                chunkwake_data::world::ConsumeKind::Remove => {
                    for name in effect.remove {
                        let Some(id) = self.survival.effects.get(*name).copied() else {
                            continue;
                        };
                        self.revoke_effects(conn, me, &mut state.vitals, Some(id), false)
                            .await?;
                    }
                }
                chunkwake_data::world::ConsumeKind::Sound => {
                    if let Some(sound) = effect.sound {
                        self.player_sound(me.entry.uuid, sound, 1.0, 1.0);
                    }
                }
                chunkwake_data::world::ConsumeKind::Teleport => {
                    if self.chorus_teleport(me.entry.uuid, effect.diameter) {
                        state.vitals.clear_fall();
                    }
                }
            }
        }
        Ok(())
    }

    /// Эффекты `minecraft:consumable` этой стопки вместо описания предмета.
    pub(super) async fn apply_stack_consume(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        effects: &[chunkwake_protocol::components::ConsumeFx],
        takes_damage: bool,
    ) -> Result<(), NetError> {
        use chunkwake_protocol::components::ConsumeFx;
        for effect in effects {
            if effect.probability() < 1.0 && rand::random::<f32>() >= effect.probability() {
                continue;
            }
            match effect.kind {
                ConsumeFx::APPLY => {
                    for spec in &effect.apply {
                        self.grant_effect(
                            conn,
                            me,
                            &mut state.vitals,
                            &mut state.inv,
                            &mut state.xp,
                            takes_damage,
                            survival::Effect::plain(
                                spec.effect,
                                spec.amplifier.clamp(0, 255) as u8,
                                spec.duration,
                            ),
                            false,
                            false,
                        )
                        .await?;
                    }
                }
                ConsumeFx::CLEAR => {
                    self.revoke_effects(conn, me, &mut state.vitals, None, false)
                        .await?;
                }
                ConsumeFx::REMOVE => {
                    for name in &effect.remove {
                        let members: Vec<String> = if let Some(tag) = name.strip_prefix('#') {
                            self.survival
                                .effect_tags
                                .get(tag)
                                .map(|set| set.iter().map(|n| n.to_string()).collect())
                                .unwrap_or_default()
                        } else {
                            vec![name.clone()]
                        };
                        for member in members {
                            let Some(id) = self.survival.effects.get(&member).copied() else {
                                continue;
                            };
                            self.revoke_effects(conn, me, &mut state.vitals, Some(id), false)
                                .await?;
                        }
                    }
                }
                ConsumeFx::SOUND => {
                    if let Some(sound) = effect.sound.as_deref() {
                        self.player_sound(me.entry.uuid, sound, 1.0, 1.0);
                    }
                }
                ConsumeFx::TELEPORT if self.chorus_teleport(me.entry.uuid, effect.diameter()) => {
                    state.vitals.clear_fall();
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// `TeleportRandomlyConsumeEffect`: 16 попыток встать на твёрдый блок.
    pub(super) fn chorus_teleport(&self, uuid: Uuid, diameter: f32) -> bool {
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let diameter = if diameter > 0.0 {
            f64::from(diameter)
        } else {
            16.0
        };
        let min_y = self.min_y();
        for _ in 0..16 {
            let x = feet[0] + (rand::random::<f64>() - 0.5) * diameter;
            let z = feet[2] + (rand::random::<f64>() - 0.5) * diameter;
            let mut gy = feet[1] + f64::from(rand::random::<u32>() % 16) - 8.0;
            let mut cursor = gy.floor() as i32;
            let mut ground = false;
            while cursor > min_y {
                let below = [x.floor() as i32, cursor - 1, z.floor() as i32];
                if self
                    .block(below)
                    .is_some_and(|state| self.survival.placement.sturdy(state, 1))
                {
                    ground = true;
                    break;
                }
                gy -= 1.0;
                cursor -= 1;
            }
            if !ground {
                continue;
            }
            let dest = [x, gy, z];
            if self.player_space_free(dest) && self.teleport_player(uuid, dest, yaw, pitch) {
                // Из команд и жемчуга вибрации нет: она только здесь, на прежнем месте.
                self.emit_vibration_from(feet, "minecraft:teleport", uuid);
                self.player_sound(uuid, "minecraft:item.chorus_fruit.teleport", 1.0, 1.0);
                return true;
            }
        }
        false
    }

    /// Хитбокс игрока не пересекает полный блок и жидкость.
    pub(super) fn player_space_free(&self, feet: [f64; 3]) -> bool {
        let min_x = (feet[0] - 0.3).floor() as i32;
        let max_x = (feet[0] + 0.3 - 1e-6).floor() as i32;
        let min_y = feet[1].floor() as i32;
        let max_y = (feet[1] + PLAYER_HEIGHT - 1e-6).floor() as i32;
        let min_z = (feet[2] - 0.3).floor() as i32;
        let max_z = (feet[2] + 0.3 - 1e-6).floor() as i32;
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    let Some(state) = self.block([x, y, z]) else {
                        return false;
                    };
                    let name = self.state_name(state);
                    if name == "minecraft:air" || name.ends_with("_air") {
                        continue;
                    }
                    if crate::fluids::state_fluid(&self.survival.placement, state).is_some() {
                        return false;
                    }
                    if (0..6).all(|face| self.survival.placement.sturdy(state, face)) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `EntityPotionEffectEvent` с сервера. `true` — отменено.
    pub(super) async fn potion_cancelled(
        &self,
        uuid: Uuid,
        cause: &str,
        action: &str,
        name: &str,
        new_effect: Option<&survival::Effect>,
        old: Option<&survival::Effect>,
    ) -> bool {
        let fmt = |e: &survival::Effect| {
            format!(
                "{} {} {} {} {}",
                e.amplifier,
                e.duration,
                u8::from(e.ambient),
                u8::from(e.particles),
                u8::from(e.show_icon)
            )
        };
        let arg = match (action, new_effect, old) {
            ("CLEARED", _, _) => format!("{cause} CLEARED"),
            (_, Some(n), Some(o)) => format!("{cause} {action} {name} {} {}", fmt(n), fmt(o)),
            (_, Some(n), None) | (_, None, Some(n)) => {
                format!("{cause} {action} {name} {}", fmt(n))
            }
            _ => format!("{cause} {action}"),
        };
        self.plugin_event(Event::Potion, uuid, || arg)
            .await
            .is_some_and(|r| r.trim() == "c")
    }
}

/// Сытость стопки вместо описания. Нет ни того, ни другого — предмет не еда.
/// Время и остаток без описания: 1.6 с и ничего (`Consumable.DEFAULT_CONSUME_SECONDS`).
pub(super) fn effective_food(
    base: Option<chunkwake_data::world::Food>,
    extra: u32,
) -> Option<chunkwake_data::world::Food> {
    let stored = chunkwake_protocol::components::get(extra);
    let over = stored.food;
    let mut food = match (base, over) {
        (Some(mut food), Some(over)) => {
            food.nutrition = over.nutrition;
            food.saturation = over.saturation();
            food.can_always_eat = over.can_always_eat;
            Some(food)
        }
        (None, Some(over)) => Some(chunkwake_data::world::Food {
            nutrition: over.nutrition,
            saturation: over.saturation(),
            can_always_eat: over.can_always_eat,
            seconds: 1.6,
            remainder: -1,
        }),
        (base, None) => base,
    };
    if let Some(food) = food.as_mut()
        && let Some(item) = stored.consumable.as_ref()
    {
        food.seconds = item.seconds();
    }
    food
}

#[cfg(test)]
#[test]
pub(super) fn food_component_overrides_the_item_and_makes_a_plain_item_edible() {
    use chunkwake_protocol::components::{Extra, FoodStats, intern};
    let apple = chunkwake_data::world::Food {
        nutrition: 4,
        saturation: 2.4,
        can_always_eat: false,
        seconds: 1.6,
        remainder: 9,
    };
    let over = intern(Extra {
        food: Some(FoodStats {
            nutrition: 8,
            saturation_bits: 1.0f32.to_bits(),
            can_always_eat: true,
        }),
        ..Extra::default()
    });
    let merged = effective_food(Some(apple), over).unwrap();
    assert_eq!(merged.nutrition, 8);
    assert_eq!(merged.saturation, 1.0);
    assert!(merged.can_always_eat);
    assert_eq!(merged.seconds, 1.6);
    assert_eq!(merged.remainder, 9);
    let plain = effective_food(None, over).unwrap();
    assert_eq!(plain.nutrition, 8);
    assert_eq!(plain.seconds, 1.6);
    assert_eq!(plain.remainder, -1);
    assert_eq!(effective_food(Some(apple), 0).unwrap(), apple);
    let slow = intern(chunkwake_protocol::components::Extra {
        consumable: Some(chunkwake_protocol::components::Consumable {
            seconds_bits: 3.0f32.to_bits(),
            ..chunkwake_protocol::components::Consumable::vanilla_default()
        }),
        ..chunkwake_protocol::components::Extra::default()
    });
    assert_eq!(effective_food(Some(apple), slow).unwrap().seconds, 3.0);
    assert!(effective_food(None, slow).is_none());
    let chorus = chunkwake_protocol::components::UseCooldown {
        seconds_bits: 0.5f32.to_bits(),
        group: Some("minecraft:shared".into()),
    };
    assert_eq!(
        cooldown_choice(Some((1.0, None)), Some(&chorus), "minecraft:chorus_fruit"),
        Some(("minecraft:shared".into(), 10))
    );
    assert_eq!(
        cooldown_choice(
            Some((1.0, Some("minecraft:old"))),
            None,
            "minecraft:ender_pearl"
        ),
        Some(("minecraft:old".into(), 20))
    );
    let zero = chunkwake_protocol::components::UseCooldown {
        seconds_bits: 0.01f32.to_bits(),
        group: None,
    };
    assert!(cooldown_choice(Some((1.0, None)), Some(&zero), "minecraft:wind_charge").is_none());
    let spec = chunkwake_protocol::components::ItemTool {
        default_speed_bits: 2.0f32.to_bits(),
        damage_per_block: 2,
        creative: false,
        rules: vec![chunkwake_protocol::components::ItemToolRule {
            blocks: chunkwake_protocol::components::BlockSet::Tag(
                "minecraft:mineable/pickaxe".into(),
            ),
            speed_bits: Some(8.0f32.to_bits()),
            correct: Some(true),
        }],
    };
    let tool = resolved_tool(
        &spec,
        |tag| {
            (tag == "minecraft:mineable/pickaxe")
                .then(|| ["minecraft:stone".into()].into_iter().collect())
        },
        |_| None,
    );
    assert_eq!(tool.speed("minecraft:stone"), 8.0);
    assert!(tool.correct_for_drops("minecraft:stone"));
    assert_eq!(tool.speed("minecraft:dirt"), 2.0);
    assert!(!tool.correct_for_drops("minecraft:dirt"));
    assert_eq!(tool.damage_per_block, 2);
}
