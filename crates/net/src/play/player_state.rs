//! Атрибуты, эффекты и режим игрока.

use super::*;

/// `ClientboundUpdateMobEffectPacket.FLAG_BLEND`: новый эффект проявляется
/// плавно; обновлённый и показанный заново — сразу.
pub(super) const BLEND: u8 = 8;

/// Частицы эффектов с цветом, если он есть, и флаг «все скрытые».
pub(super) type EffectLook = (Vec<(i32, Option<i32>)>, bool);

#[own_unit]
impl PlayPlan {
    /// Смена режима (`ServerPlayer.setGameMode`): событие клиенту, способности,
    /// таб-лист всем, сообщение как у ванилы.
    pub(super) async fn set_game_mode(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        mode: u8,
        announce: bool,
    ) -> Result<(), NetError> {
        let ids = self.ids;
        conn.send(&play::game_event(
            ids.game_event,
            game_event::CHANGE_GAME_MODE,
            mode as f32,
        ))
        .await?;
        let old = self
            .hub
            .players
            .lock()
            .unwrap()
            .get_mut(&uuid)
            .map(|p| std::mem::replace(&mut p.entry.game_mode, mode as i32));
        // Без объявления — команда плагина: способности сменил `push_control`.
        if announce {
            self.set_mode_abilities(uuid, old.map_or(mode, |m| m as u8), mode);
        }
        conn.send(&self.abilities_packet(uuid, mode)).await?;
        // Длина руки зависит от режима.
        self.attribute_version.fetch_add(1, Ordering::Relaxed);
        self.hub.send(
            None,
            play::player_info_game_mode(ids.player_info_update, uuid, mode as i32),
        );
        if !announce {
            return Ok(());
        }
        let name = GAME_MODES[mode as usize];
        let msg = serde_json::json!({
            "translate": "commands.gamemode.success.self",
            "with": [{"translate": format!("gameMode.{name}")}],
        });
        conn.send(&text::system_chat_json(
            ids.system_chat,
            &msg.to_string(),
            false,
        ))
        .await
    }

    /// Скорость движения у клиента (эффекты Скорость/Замедление; клиент сам их не применяет).
    pub(super) async fn send_speed(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        v: &Vitals,
    ) -> Result<(), NetError> {
        let amp = |name: &str| {
            self.survival
                .effects
                .get(name)
                .and_then(|&id| v.effect(id))
                .map(|e| e.amplifier)
        };
        let mut mods = survival::speed_modifiers(
            v.sprinting,
            amp("minecraft:speed"),
            amp("minecraft:slowness"),
        );
        mods.extend(self.enchant_attribute_modifiers(uuid, "minecraft:movement_speed"));
        let mods = self.merge_attribute_modifiers(uuid, "minecraft:movement_speed", &mods);
        let base = self.attribute_base(
            uuid,
            "minecraft:movement_speed",
            survival::BASE_MOVEMENT_SPEED,
        );
        conn.send(&chunkwake_protocol::inventory::update_attribute(
            self.ids.update_attributes,
            entity,
            self.survival.attribute_speed,
            base,
            &mods,
        ))
        .await
    }

    /// Шлёт атрибуты снаряжения, чар и эффектов, если они изменились: клиент
    /// сам их не считает. Здесь же сервер берёт из атрибутов максимум здоровья.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn sync_attributes(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        state: &mut PlayerState,
        last: &mut std::collections::BTreeMap<String, Vec<(String, f64, i32)>>,
        gear: &mut [(i32, u32); 6],
        effects: &mut Vec<(i32, u8)>,
        seen: &mut u64,
    ) -> Result<(), NetError> {
        let inv = &state.inv;
        let piece = |i: usize| inv.slots[i].map(|s| (s.item, s.extra)).unwrap_or((-1, 0));
        let gear_now = [
            piece(inv.held_slot()),
            piece(survival::OFFHAND),
            piece(5),
            piece(6),
            piece(7),
            piece(8),
        ];
        let version = self.attribute_version.load(Ordering::Relaxed);
        let same_effects = effects.len() == state.vitals.effects.len()
            && effects
                .iter()
                .zip(&state.vitals.effects)
                .all(|(a, e)| *a == (e.id, e.amplifier));
        let soul = state.vitals.soul_speed;
        let same_soul = std::mem::replace(&mut state.vitals.soul_sent, soul) == soul;
        if gear_now == *gear && same_effects && same_soul && version == *seen {
            return Ok(());
        }
        if !same_effects {
            effects.clear();
            effects.extend(state.vitals.effects.iter().map(|e| (e.id, e.amplifier)));
        }
        *seen = version;
        *gear = gear_now;
        let mut now = self.equipment_modifiers(&inv.slots, inv.held_slot());
        for name in commands::attribute::EFFECT_ATTRIBUTES {
            let mods =
                commands::attribute::effect_modifiers(self, name, &state.vitals.effects, false);
            if !mods.is_empty() {
                now.entry(name.to_owned()).or_default().splice(0..0, mods);
            }
        }
        // `ServerPlayer.updatePlayerAttributes`: в креативе рука длиннее.
        if self.is_creative(uuid) {
            for (kind, id, amount) in [
                ("block", "minecraft:creative_mode_block_range", 0.5),
                ("entity", "minecraft:creative_mode_entity_range", 2.0),
            ] {
                now.entry(format!("minecraft:{kind}_interaction_range"))
                    .or_default()
                    .push((id.to_owned(), amount, 0));
            }
        }
        for name in ["minecraft:movement_speed", "minecraft:movement_efficiency"] {
            if let Some(m) = crate::enchanting::soul_speed_modifier(name, soul) {
                now.entry(name.to_owned()).or_default().push(m);
            }
        }
        // `LivingEntity.onAttributeUpdated`: здоровье не выше нового максимума.
        let max =
            self.session_attribute(uuid, "minecraft:max_health", inv, &state.vitals.effects) as f32;
        state.vitals.max_health = max;
        if let Some(live) = self.live.lock().unwrap().get_mut(&uuid) {
            live.extra.max_health = max;
        }
        if state.vitals.health > max {
            state.vitals.health = max;
            self.send_health(conn, &state.vitals).await?;
        }
        if let Some(scale) = state.vitals.health_scale {
            // Модификаторы максимума клиент с масштабом видеть не должен.
            now.remove("minecraft:max_health");
            self.send_max_health(conn, entity, f64::from(scale)).await?;
        }
        if now == *last {
            return Ok(());
        }
        let names: std::collections::BTreeSet<&String> = now.keys().chain(last.keys()).collect();
        for name in names {
            let mods = now.get(name).map_or(&[][..], Vec::as_slice);
            if last.get(name).map_or(&[][..], Vec::as_slice) == mods {
                continue;
            }
            let Some(&id) = self.survival.attributes.get(name.as_str()) else {
                continue;
            };
            let mut merged = mods.to_vec();
            merged.extend(self.live_motion_modifiers(uuid, name));
            let merged = self.merge_attribute_modifiers(uuid, name, &merged);
            let base = self.attribute_base(uuid, name, self.attribute_fallback(uuid, name));
            conn.send(&chunkwake_protocol::inventory::update_attribute(
                self.ids.update_attributes,
                entity,
                id,
                base,
                &merged,
            ))
            .await?;
        }
        *last = now;
        Ok(())
    }

    /// Меняет ли эффект скорость движения.
    pub(super) fn moves_speed(&self, id: i32) -> bool {
        ["minecraft:speed", "minecraft:slowness"]
            .iter()
            .any(|n| self.survival.effects.get(*n) == Some(&id))
    }

    pub(super) fn effect_amp(&self, v: &Vitals, name: &str) -> Option<u8> {
        self.survival
            .effects
            .get(name)
            .and_then(|&id| v.effect(id))
            .map(|e| e.amplifier)
    }

    pub(super) fn effect_kinds(&self) -> survival::EffectKinds {
        self.effect_kinds
    }

    /// `LivingEntity.updateSynchronizedMobEffectParticles`: частицы видимых
    /// эффектов и флаг «все скрытые» (`ambient`).
    pub(super) fn effect_particles(&self, effects: &[survival::Effect]) -> EffectLook {
        if effects.is_empty() {
            return (Vec::new(), false);
        }
        let mut list = Vec::new();
        let mut all_ambient = true;
        let kinds = self.particle_types.lock().unwrap();
        for effect in effects.iter().filter(|effect| effect.particles) {
            let Some(name) = self.effect_name(effect.id) else {
                continue;
            };
            let particle = if let Some(own) = survival::effect_own_particle(name) {
                kinds.get(own).map(|&kind| (kind, None))
            } else {
                kinds
                    .get("minecraft:entity_effect")
                    .zip(survival::effect_color(name))
                    .map(|(&kind, color)| {
                        let argb = survival::effect_particle_argb(color, effect.ambient);
                        (kind, Some(argb))
                    })
            };
            let Some(particle) = particle else { continue };
            list.push(particle);
            all_ambient &= effect.ambient;
        }
        (list, all_ambient)
    }

    /// `MobEffect.onEffectAdded`: у некоторых эффектов есть звук появления.
    pub(super) fn effect_added(&self, uuid: Uuid, name: &str) {
        if let Some(sound) = survival::effect_sound(name)
            && let Some((pos, _, _)) = self.player_at(uuid)
        {
            self.play_sound(None, sound, crate::sounds::PLAYERS, pos, 1.0, 1.0);
        }
    }

    /// `DATA_EFFECT_PARTICLES` (10) и `DATA_EFFECT_AMBIENCE_ID` (11) игрока.
    pub(super) async fn sync_effect_particles(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &Vitals,
    ) -> Result<(), NetError> {
        let (list, ambient) = self.effect_particles(&v.effects);
        let packet = play::entity_meta(
            self.ids.set_entity_data,
            me.entity_id,
            &[
                (10, play::Meta::Particles(list)),
                (11, play::Meta::Bool(ambient)),
            ],
        );
        conn.send(&packet).await?;
        self.hub.send(Some(me.entry.uuid), packet);
        Ok(())
    }

    /// Биты атрибутов, которые надо переслать: 1 скорость, 2 прыжок, 4 гравитация.
    pub(super) fn motion_mask(&self, id: i32) -> u8 {
        let mut m = 0;
        if self.moves_speed(id) {
            m |= 1;
        }
        if self.survival.effects.get("minecraft:jump_boost") == Some(&id) {
            m |= 2;
        }
        if self.survival.effects.get("minecraft:slow_falling") == Some(&id) {
            m |= 4;
        }
        m
    }

    pub(super) async fn sync_motion(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        v: &Vitals,
        mask: u8,
    ) -> Result<(), NetError> {
        if mask & 1 != 0 {
            self.send_speed(conn, uuid, entity, v).await?;
        }
        if mask & 2 != 0 {
            self.send_jump(conn, uuid, entity, v).await?;
        }
        if mask & 4 != 0 {
            self.send_gravity(conn, uuid, entity, v).await?;
        }
        Ok(())
    }

    pub(super) async fn send_jump(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        _v: &Vitals,
    ) -> Result<(), NetError> {
        let mods = self.merge_attribute_modifiers(uuid, "minecraft:jump_strength", &[]);
        let base = self.attribute_base(
            uuid,
            "minecraft:jump_strength",
            survival::BASE_JUMP_STRENGTH,
        );
        conn.send(&chunkwake_protocol::inventory::update_attribute(
            self.ids.update_attributes,
            entity,
            self.survival.attribute_jump,
            base,
            &mods,
        ))
        .await
    }

    pub(super) async fn send_gravity(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        v: &Vitals,
    ) -> Result<(), NetError> {
        let slow = self.effect_amp(v, "minecraft:slow_falling").is_some();
        let mods = survival::gravity_modifiers(slow);
        let mods = self.merge_attribute_modifiers(uuid, "minecraft:gravity", &mods);
        let base = self.attribute_base(uuid, "minecraft:gravity", survival::BASE_GRAVITY);
        conn.send(&chunkwake_protocol::inventory::update_attribute(
            self.ids.update_attributes,
            entity,
            self.survival.attribute_gravity,
            base,
            &mods,
        ))
        .await
    }

    /// Эффекты скорости, прыжка и гравитации из зеркала игрока.
    pub(super) fn live_motion_modifiers(&self, uuid: Uuid, name: &str) -> Vec<(String, f64, i32)> {
        if commands::attribute::EFFECT_ATTRIBUTES.contains(&name) {
            return Vec::new();
        }
        let (effects, sprinting) = match self.live.lock().unwrap().get(&uuid) {
            Some(p) => (p.effects.clone(), p.sprinting),
            None => return Vec::new(),
        };
        commands::attribute::effect_modifiers(self, name, &effects, sprinting)
    }

    /// Запасная база, если команда её не меняла: игрок, моб или ноль.
    pub(super) fn attribute_fallback(&self, uuid: Uuid, name: &str) -> f64 {
        if self.hub.players.lock().unwrap().contains_key(&uuid) {
            return match name {
                "minecraft:movement_speed" => survival::BASE_MOVEMENT_SPEED,
                "minecraft:jump_strength" => survival::BASE_JUMP_STRENGTH,
                "minecraft:gravity" => survival::BASE_GRAVITY,
                _ => commands::attribute::player_base(name),
            };
        }
        crate::enchanting::attribute_base(name)
    }

    /// Наложить эффект: для `/effect` сначала событие COMMAND.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn grant_effect(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        inv: &mut Inventory,
        xp: &mut crate::xp::Experience,
        takes_damage: bool,
        e: survival::Effect,
        force: bool,
        command: bool,
    ) -> Result<(), NetError> {
        if command && !survival::will_apply(&v.effects, e, force) {
            return Ok(());
        }
        if command {
            let old = v.effect(e.id).copied();
            let action = if old.is_some() { "CHANGED" } else { "ADDED" };
            let name = self.effect_name(e.id).unwrap_or_default();
            if self
                .potion_cancelled(
                    me.entry.uuid,
                    "COMMAND",
                    action,
                    name,
                    Some(&e),
                    old.as_ref(),
                )
                .await
            {
                return Ok(());
            }
        }
        let fresh = v.effect(e.id).is_none();
        if !v.add_effect(e, force) {
            return Ok(());
        }
        self.effects_changed(me.entry.uuid, v, None);
        let name = self.effect_name(e.id).unwrap_or_default();
        if fresh {
            self.effect_added(me.entry.uuid, name);
        }
        // `AbsorptionMobEffect.onEffectStarted`: жёлтые сердца выдаются
        // только при старте эффекта (`onEffectUpdated` их не добавляет).
        if fresh && name == "minecraft:absorption" {
            v.add_absorption(e.amplifier);
            self.send_absorption(conn, me, v).await?;
        }
        conn.send(&chunkwake_protocol::inventory::update_mob_effect(
            self.ids.update_mob_effect,
            me.entity_id,
            e.id,
            e.amplifier as i32,
            e.duration,
            e.flags() | (u8::from(fresh) * BLEND),
        ))
        .await?;
        self.sync_motion(conn, me.entry.uuid, me.entity_id, v, self.motion_mask(e.id))
            .await?;
        self.sync_effect_particles(conn, me, v).await?;
        match survival::instant_effect(name, e.amplifier) {
            survival::Instant::Heal(n) if !v.dead => {
                v.heal(self.regain_event(me.entry.uuid, n, "MAGIC"));
                self.send_health(conn, v).await?;
            }
            survival::Instant::Harm(n) if takes_damage && !v.dead => {
                self.hurt(conn, me, v, inv, xp, n, Cause::Magic).await?;
            }
            // `SaturationMobEffect` в Paper: тоже `FoodLevelChangeEvent`.
            survival::Instant::Eat(food, sat) if !v.dead => {
                let old = v.food;
                let Some(level) = self.food_event(me.entry.uuid, old + food, None).await else {
                    return Ok(());
                };
                v.eat(level - old, sat);
                self.send_health(conn, v).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Снять эффекты. `/effect clear` вызывает COMMAND (`CLEARED` или `REMOVED`).
    pub(super) async fn revoke_effects(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        id: Option<i32>,
        command: bool,
    ) -> Result<(), NetError> {
        let targets: Vec<survival::Effect> = v
            .effects
            .iter()
            .copied()
            .filter(|e| id.is_none_or(|w| w == e.id))
            .collect();
        if targets.is_empty() {
            return Ok(());
        }
        if command {
            let cancelled = if id.is_none() {
                self.potion_cancelled(me.entry.uuid, "COMMAND", "CLEARED", "", None, None)
                    .await
            } else {
                let e = targets[0];
                let name = self.effect_name(e.id).unwrap_or_default();
                self.potion_cancelled(me.entry.uuid, "COMMAND", "REMOVED", name, None, Some(&e))
                    .await
            };
            if cancelled {
                return Ok(());
            }
        }
        let mut motion = 0u8;
        for e in &targets {
            conn.send(&chunkwake_protocol::inventory::remove_mob_effect(
                self.ids.remove_mob_effect,
                me.entity_id,
                e.id,
            ))
            .await?;
            motion |= self.motion_mask(e.id);
        }
        v.effects.retain(|e| id.is_some_and(|w| w != e.id));
        self.sync_motion(conn, me.entry.uuid, me.entity_id, v, motion)
            .await?;
        self.sync_effect_particles(conn, me, v).await
    }

    pub(super) async fn send_xp(
        &self,
        conn: &mut Connection,
        xp: &crate::xp::Experience,
    ) -> Result<(), NetError> {
        conn.send(&chunkwake_protocol::inventory::set_experience(
            self.ids.set_experience,
            xp.progress,
            xp.level,
            xp.total,
        ))
        .await
    }
}
