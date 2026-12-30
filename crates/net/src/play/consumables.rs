//! Еда, питьё и их эффекты.

use super::*;

/// Звук и анимация по описанию предмета: `drink` — напиток без еды.
fn default_consume_sound(name: &str, drink: bool) -> (&'static str, bool) {
    if name == "minecraft:honey_bottle" {
        ("minecraft:item.honey_bottle.drink", true)
    } else if drink {
        ("minecraft:entity.generic.drink", true)
    } else {
        ("minecraft:entity.generic.eat", false)
    }
}

/// `Consumable.shouldEmitParticlesAndSounds`: после 21.875 % срока каждые 4 тика.
fn chews(total: i32, left: i32) -> bool {
    left > 0 && total - left > (total as f32 * 0.21875) as i32 && left % 4 == 0
}

/// `RandomSource.triangle`.
fn triangle(mean: f32, spread: f32) -> f32 {
    mean + spread * (rand::random::<f32>() - rand::random::<f32>())
}

#[own_unit]
impl PlayPlan {
    /// Рука с тем, что расходуют, но не едой: питьё или любой предмет с
    /// компонентом `minecraft:consumable` (`Item.use`). Слот, предмет,
    /// компоненты, секунды. Наблюдатель не пьёт.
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
        let info = self.survival.items.get(stack.item as usize)?;
        // У еды свои правила: сытый игрок её не начнёт.
        if effective_food(info.food, stack.extra).is_some() {
            return None;
        }
        let seconds = consume_seconds(info.drink.map(|d| d.seconds), stack.extra)?;
        Some((slot, stack.item, stack.extra, seconds))
    }

    /// Как звучит еда или питьё: звук, питьё ли это и сколько тиков длится.
    /// Компонент стопки важнее описания предмета.
    fn consuming(&self, item: i32, extra: u32) -> (Option<String>, bool, i32) {
        let own = chunkwake_protocol::components::get(extra)
            .consumable
            .as_ref()
            .map(|c| (c.sound.clone(), c.animation == 2, c.seconds()));
        let (sound, drink, seconds) = own.unwrap_or_else(|| {
            let info = self.survival.items.get(item as usize);
            let (sound, drink) = default_consume_sound(
                self.item_name(item),
                info.is_some_and(|i| i.drink.is_some()),
            );
            let seconds = info
                .and_then(|i| i.food.map(|f| f.seconds).or(i.drink.map(|d| d.seconds)))
                .unwrap_or(1.6);
            (Some(sound.to_owned()), drink, seconds)
        });
        (sound, drink, (seconds * 20.0) as i32)
    }

    /// `Consumable.emitParticlesAndSounds`: сам игрок слышит себя от своего
    /// клиента (`Player.playSound`), сервер шлёт звук остальным.
    pub(super) fn consume_sound(&self, uuid: Uuid, item: i32, extra: u32) {
        let (Some(sound), drink, _) = self.consuming(item, extra) else {
            return;
        };
        let (volume, pitch) = if drink {
            (0.5, crate::sounds::pitch_09())
        } else {
            let volume = if rand::random::<bool>() { 0.5 } else { 1.0 };
            (volume, triangle(1.0, 0.2))
        };
        self.player_sound_to_others(uuid, &sound, volume, pitch);
    }

    /// `ItemStack.onUseTick` за прошедшие тики: жуёт или пьёт. `chewed` —
    /// сколько тиков оставалось в прошлый раз.
    pub(super) fn consume_tick(
        &self,
        uuid: Uuid,
        item: i32,
        extra: u32,
        left: std::time::Duration,
        chewed: &mut i32,
    ) {
        let left = (left.as_millis() as i32 + 49) / 50;
        let last = std::mem::replace(chewed, left);
        // Больше прежнего — начали заново.
        let from = if left > last { left + 1 } else { last };
        let (_, _, total) = self.consuming(item, extra);
        if (left..from).any(|t| chews(total, t)) {
            self.consume_sound(uuid, item, extra);
        }
    }

    /// `FoodProperties.onConsume`: ещё раз звук еды и отрыжка — остальным.
    pub(super) fn eaten_sounds(&self, uuid: Uuid, item: i32, extra: u32) {
        if let (Some(sound), ..) = self.consuming(item, extra) {
            self.player_sound_to_others(uuid, &sound, 1.0, triangle(1.0, 0.4));
        }
        self.player_sound_to_others(
            uuid,
            "minecraft:entity.player.burp",
            0.5,
            crate::sounds::pitch_09(),
        );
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
            let drinks = self.consuming(stack.item, stack.extra).1;
            let event = if drinks {
                "minecraft:drink"
            } else {
                "minecraft:eat"
            };
            self.emit_vibration_from(feet, event, me.entry.uuid);
        }
        self.consume_sound(me.entry.uuid, stack.item, stack.extra);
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
        let name = self.item_name(stack.item).to_owned();
        self.advancement_trigger(me.entry.uuid, "minecraft:consume_item", Some(&name));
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
                    if let Some(sound) = effect.sound
                        && let Some((feet, _, _)) = self.player_at(me.entry.uuid)
                    {
                        let at = block_centre(feet);
                        self.play_sound(None, sound, crate::sounds::PLAYERS, at, 1.0, 1.0);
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
                    if let Some(sound) = effect.sound.as_deref()
                        && let Some((feet, _, _)) = self.player_at(me.entry.uuid)
                    {
                        let at = block_centre(feet);
                        self.play_sound(None, sound, crate::sounds::PLAYERS, at, 1.0, 1.0);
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

/// Сколько секунд расходуют стопку: компонент важнее описания предмета, снятый
/// компонент (`!minecraft:consumable`) его отменяет. `None` — не расходуют.
fn consume_seconds(base: Option<f32>, extra: u32) -> Option<f32> {
    let stored = chunkwake_protocol::components::get(extra);
    let own = stored.consumable.as_ref().map(|c| c.seconds());
    let taken = || stored.removed.iter().any(|n| n == "minecraft:consumable");
    own.or(base.filter(|_| !taken()))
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

/// `Item.use`: расходуется всё, на чём висит `minecraft:consumable`.
#[cfg(test)]
#[test]
fn a_component_makes_any_item_consumable() {
    use chunkwake_protocol::components::{Consumable, Extra, intern};
    let own = intern(Extra {
        consumable: Some(Consumable {
            seconds_bits: 3600f32.to_bits(),
            ..Consumable::vanilla_default()
        }),
        ..Extra::default()
    });
    let taken = intern(Extra {
        removed: vec!["minecraft:consumable".into()],
        ..Extra::default()
    });
    assert_eq!(consume_seconds(None, 0), None);
    assert_eq!(consume_seconds(None, own), Some(3600.0));
    assert_eq!(consume_seconds(Some(1.6), own), Some(3600.0));
    assert_eq!(consume_seconds(Some(1.6), 0), Some(1.6));
    assert_eq!(consume_seconds(Some(1.6), taken), None);
}

/// `Consumable.shouldEmitParticlesAndSounds`: каждый четвёртый тик после
/// 21.875 % срока.
#[cfg(test)]
#[test]
fn food_is_chewed_every_fourth_tick_like_vanilla() {
    let when = |total: i32| -> Vec<i32> {
        (0..=total)
            .rev()
            .filter(|&left| chews(total, left))
            .collect()
    };
    assert_eq!(when(32), [24, 20, 16, 12, 8, 4]);
    assert_eq!(when(16), [12, 8, 4]);
}

/// Звук и анимация без своего компонента — как в отчёте ванили.
#[cfg(test)]
#[test]
fn default_consume_sounds_match_the_vanilla_report() {
    let Some(root) = std::env::var_os("CHUNKWAKE_DATA") else {
        return;
    };
    let dir = std::path::Path::new(&root).join("reports/minecraft/components/item");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let Some(food) = report["components"].get("minecraft:consumable") else {
            continue;
        };
        let name = format!("minecraft:{}", path.file_stem().unwrap().to_string_lossy());
        let drink = food["animation"] == "drink";
        let sound = food["sound"]
            .as_str()
            .unwrap_or("minecraft:entity.generic.eat");
        assert_eq!(
            default_consume_sound(&name, drink),
            (sound, drink),
            "{name}"
        );
        seen += 1;
    }
    assert!(seen > 40, "{seen}");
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
