//! Урон игроку, щит, тотем, удар.

use super::*;

/// Прямой источник урона (`DamageSource.getDirectEntity`) по нашему `Cause`.
pub(super) fn damage_direct(cause: Cause) -> &'static str {
    match cause {
        Cause::Player(_) => "minecraft:player",
        Cause::Mob(kind) | Cause::MobExplosion(kind) => kind,
        // `#minecraft:arrows` (стрелы и трезубец).
        Cause::MobArrow(_) | Cause::Arrow => "minecraft:arrow",
        other => other.damage_type(),
    }
}

/// `Player.getDeathSound`.
pub(super) const PLAYER_DEATH: &str = "minecraft:entity.player.death";

/// `Player.getHurtSound`: поле `effects` вида урона (`DamageEffects`).
pub(super) fn hurt_sound(cause: Cause) -> &'static str {
    match cause.damage_type() {
        "minecraft:campfire"
        | "minecraft:fireball"
        | "minecraft:unattributed_fireball"
        | "minecraft:hot_floor"
        | "minecraft:in_fire"
        | "minecraft:lava"
        | "minecraft:on_fire"
        | "minecraft:sulfur_cube_hot" => "minecraft:entity.player.hurt_on_fire",
        "minecraft:drown" => "minecraft:entity.player.hurt_drown",
        "minecraft:freeze" => "minecraft:entity.player.hurt_freeze",
        "minecraft:sweet_berry_bush" => "minecraft:entity.player.hurt_sweet_berry_bush",
        _ => "minecraft:entity.player.hurt",
    }
}

/// Состояние бьющего игрока, которое держит его сессия.
#[derive(Clone, Copy)]
pub(super) struct AttackPose {
    pub(super) mode: u8,
    pub(super) riding: bool,
    pub(super) gliding: bool,
    pub(super) sneaking: bool,
    pub(super) burning: bool,
    /// `Player.attack` плагина: дальность не проверяется.
    pub(super) far: bool,
}

#[own_unit]
impl PlayPlan {
    /// Урон игроку: здоровье, анимация у всех, при смерти — сообщение и падение.
    /// `LivingEntity.getItemBlockingWith`: предмет в руке всё ещё тот, щит
    /// поднят (`blockDelayTicks`), и в нём есть `blocks_attacks`.
    pub(super) fn blocking_with(
        &self,
        v: &Vitals,
        inv: &Inventory,
    ) -> Option<(usize, Stack, chunkwake_data::world::BlocksAttacksInfo)> {
        let (slot, item, started) = v.block_use?;
        if v.blocking_disabled() {
            return None;
        }
        let stack = inv.slots[slot]?;
        if stack.item != item {
            return None;
        }
        let info = self.survival.items.get(item as usize)?.blocks?;
        let elapsed = started.elapsed().as_millis() / 50;
        (elapsed >= info.block_delay_ticks.max(0) as u128).then_some((slot, stack, info))
    }

    /// Угол между взглядом игрока и горизонтальным направлением на источник.
    pub(super) fn shield_angle(&self, uuid: Uuid, origin: [f64; 3]) -> f64 {
        let Some((feet, yaw, _)) = self.player_at(uuid) else {
            return std::f64::consts::PI;
        };
        let (dx, dz) = (origin[0] - feet[0], origin[2] - feet[2]);
        let len = (dx * dx + dz * dz).sqrt();
        if len < 1e-6 {
            return std::f64::consts::PI;
        }
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        // `calculateViewVector(0, yHeadRot)` = (-sin, 0, cos).
        ((-sin * dx + cos * dz) / len).clamp(-1.0, 1.0).acos()
    }

    /// Эффекты `death_protection` этой стопки. Здоровье уже выставлено в 1.
    pub(super) async fn apply_totem_effects(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        effects: &[chunkwake_protocol::components::ConsumeFx],
    ) -> Result<(), NetError> {
        use chunkwake_protocol::components::ConsumeFx;
        for effect in effects {
            if effect.probability() < 1.0 && rand::random::<f32>() >= effect.probability() {
                continue;
            }
            match effect.kind {
                ConsumeFx::CLEAR => {
                    let old: Vec<i32> = v.effects.iter().map(|e| e.id).collect();
                    v.effects.clear();
                    for id in old {
                        conn.send(&chunkwake_protocol::inventory::remove_mob_effect(
                            self.ids.remove_mob_effect,
                            me.entity_id,
                            id,
                        ))
                        .await?;
                    }
                }
                ConsumeFx::APPLY => {
                    for spec in &effect.apply {
                        let status = survival::Effect::plain(
                            spec.effect,
                            spec.amplifier.clamp(0, 255) as u8,
                            spec.duration,
                        );
                        let fresh = v.effect(status.id).is_none();
                        if v.add_effect(status, false) {
                            if fresh && let Some(name) = self.effect_name(status.id) {
                                self.effect_added(me.entry.uuid, name);
                            }
                            if fresh && self.effect_name(status.id) == Some("minecraft:absorption")
                            {
                                v.add_absorption(status.amplifier);
                                self.send_absorption(conn, me, v).await?;
                            }
                            conn.send(&chunkwake_protocol::inventory::update_mob_effect(
                                self.ids.update_mob_effect,
                                me.entity_id,
                                status.id,
                                status.amplifier as i32,
                                status.duration,
                                status.flags() | (u8::from(fresh) * player_state::BLEND),
                            ))
                            .await?;
                        }
                    }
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
                            self.revoke_effects(conn, me, v, Some(id), false).await?;
                        }
                    }
                }
                ConsumeFx::SOUND => {
                    if let Some(sound) = effect.sound.as_deref() {
                        self.player_sound(me.entry.uuid, sound, 1.0, 1.0);
                    }
                }
                ConsumeFx::TELEPORT if self.chorus_teleport(me.entry.uuid, effect.diameter()) => {
                    v.clear_fall();
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// `checkTotemDeathProtection`: предмет в руке с защитой, здоровье 1, эффекты.
    /// Компонент стопки заменяет описание предмета.
    pub(super) async fn totem_save(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        inv: &mut Inventory,
    ) -> Result<bool, NetError> {
        let main = inv.held_slot();
        let mut found = None;
        for slot in [main, survival::OFFHAND] {
            let Some(stack) = inv.slots[slot] else {
                continue;
            };
            let stack_fx = chunkwake_protocol::components::get(stack.extra)
                .death_protection
                .clone();
            let defined = self
                .survival
                .items
                .get(stack.item as usize)
                .and_then(|i| i.death_protection);
            if stack_fx.is_none() && defined.is_none() {
                continue;
            }
            found = Some((slot, stack, stack_fx, defined));
            break;
        }
        let hand = found.as_ref().map(|f| {
            if f.0 == survival::OFFHAND {
                "OFF_HAND"
            } else {
                "HAND"
            }
        });
        let answer = self.sync_player_event(Event::EntityResurrect, me.entry.uuid, || {
            hand.unwrap_or("-").into()
        });
        if answer.as_deref() == Some("c") {
            return Ok(false);
        }
        let Some((slot, stack, stack_fx, defined)) = found else {
            // Плагин снял отмену: оживает без тотема.
            if answer.as_deref() == Some("a") {
                v.dead = false;
                v.health = 1.0;
                return Ok(true);
            }
            return Ok(false);
        };
        if stack.count > 1 {
            inv.slots[slot] = Some(Stack {
                count: stack.count - 1,
                ..stack
            });
        } else {
            inv.slots[slot] = None;
            self.break_in_hand(me.entity_id, slot == survival::OFFHAND);
        }
        self.send_slots(conn, inv, &[slot]).await?;
        self.advancement_used_totem(me.entry.uuid, self.item_name(stack.item));
        if let Some((feet, _, _)) = self.player_at(me.entry.uuid) {
            self.emit_vibration_from(feet, "minecraft:item_interact_finish", me.entry.uuid);
        }
        if let Some(effects) = stack_fx.as_deref() {
            v.dead = false;
            v.health = 1.0;
            self.apply_totem_effects(conn, me, v, effects).await?;
        } else if let Some(info) = defined {
            if info.clear_all {
                let old: Vec<i32> = v.effects.iter().map(|e| e.id).collect();
                v.effects.clear();
                for id in old {
                    conn.send(&chunkwake_protocol::inventory::remove_mob_effect(
                        self.ids.remove_mob_effect,
                        me.entity_id,
                        id,
                    ))
                    .await?;
                }
            }
            v.dead = false;
            v.health = 1.0;
            for e in info.effects {
                let Some(&id) = self.survival.effects.get(e.id) else {
                    continue;
                };
                let effect = survival::Effect::plain(id, e.amplifier, e.duration);
                let fresh = v.effect(effect.id).is_none();
                if v.add_effect(effect, false) {
                    if fresh && self.effect_name(effect.id) == Some("minecraft:absorption") {
                        v.add_absorption(effect.amplifier);
                        self.send_absorption(conn, me, v).await?;
                    }
                    conn.send(&chunkwake_protocol::inventory::update_mob_effect(
                        self.ids.update_mob_effect,
                        me.entity_id,
                        id,
                        effect.amplifier as i32,
                        effect.duration,
                        effect.flags() | (u8::from(fresh) * player_state::BLEND),
                    ))
                    .await?;
                }
            }
        }
        self.send_health(conn, v).await?;
        self.sync_effect_particles(conn, me, v).await?;
        // `EntityEvent.PROTECTED_FROM_DEATH`: клиент играет звук и частицы.
        self.hub.send(
            None,
            chunkwake_protocol::inventory::entity_event(self.ids.entity_event, me.entity_id, 35),
        );
        Ok(true)
    }

    /// `LivingEntity.applyItemBlocking`: вернуть заблокированный урон и
    /// износить щит.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_shield(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        inv: &mut Inventory,
        amount: f32,
        cause: Cause,
        origin: Option<[f64; 3]>,
        disable_seconds: f32,
        attacker: Option<u128>,
    ) -> Result<f32, NetError> {
        let Some((slot, _stack, info)) = self.blocking_with(v, inv) else {
            return Ok(0.0);
        };
        let kind = cause.damage_type();
        if info.bypasses(kind, &self.survival.damage_tags) {
            return Ok(0.0);
        }
        let angle = origin.map_or(std::f64::consts::PI, |o| {
            self.shield_angle(me.entry.uuid, o)
        });
        let blocked = info.resolve_blocked(amount, angle, kind, &self.survival.damage_tags);
        if blocked <= 0.0 {
            return Ok(0.0);
        }
        if let Some((feet, _, _)) = self.player_at(me.entry.uuid)
            && let Some(sound) = info.block_sound
        {
            self.play_sound(
                None,
                sound,
                crate::sounds::PLAYERS,
                feet,
                1.0,
                0.8 + rand::random::<f32>() * 0.4,
            );
        }
        let wear = info.item_damage(blocked);
        if wear > 0
            && let Some(mut held) = inv.slots[slot]
        {
            let mut broken = false;
            for _ in 0..wear {
                if self.wear_player(me.entry.uuid, &mut held, 1) {
                    self.award_stat(
                        me.entry.uuid,
                        "minecraft:broken",
                        self.item_name(held.item),
                        1,
                    );
                    broken = true;
                    break;
                }
            }
            if broken {
                inv.slots[slot] = None;
                self.break_in_hand(me.entity_id, slot == survival::OFFHAND);
            } else {
                inv.slots[slot] = Some(held);
            }
            self.send_slots(conn, inv, &[slot]).await?;
        }
        // `Player.blockUsingItem` → `BlocksAttacks.disable`: топор отключает
        // щит на `disable_blocking_for_seconds`, плюс звук поломки.
        if disable_seconds > 0.0 {
            let mut ticks = (disable_seconds * 20.0).round().max(0.0) as u64;
            if ticks > 0 {
                let reply = self.sync_player_event(Event::ShieldDisable, me.entry.uuid, || {
                    let by = attacker.map_or_else(|| "-".to_owned(), |u| self.token_of(u));
                    format!("{by} {ticks}")
                });
                match reply.as_deref().map(str::trim) {
                    Some("c") => return Ok(blocked),
                    Some(r) => ticks = r.parse().unwrap_or(ticks),
                    None => {}
                }
            }
            if ticks > 0 {
                v.stop_blocking();
                v.block_disabled_until =
                    Some(std::time::Instant::now() + Duration::from_millis(ticks * 50));
                if let Some((feet, _, _)) = self.player_at(me.entry.uuid)
                    && let Some(sound) = info.disable_sound
                {
                    self.play_sound(
                        None,
                        sound,
                        crate::sounds::PLAYERS,
                        feet,
                        0.8,
                        0.8 + rand::random::<f32>() * 0.4,
                    );
                }
                self.hub.send(
                    None,
                    play::entity_meta(
                        self.ids.set_entity_data,
                        me.entity_id,
                        &[(8, play::Meta::Byte(0))],
                    ),
                );
            }
        }
        if matches!(cause, Cause::Mob("minecraft:ravager")) {
            self.ravager_blocked_by_item(me.entry.uuid);
        }
        Ok(blocked)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn hurt(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        inv: &mut Inventory,
        xp: &mut crate::xp::Experience,
        amount: f32,
        cause: Cause,
    ) -> Result<(), NetError> {
        self.hurt_at(
            conn,
            me,
            v,
            inv,
            xp,
            amount,
            cause,
            None,
            0.0,
            0,
            survival::Blame::NONE,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn hurt_at(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &mut Vitals,
        inv: &mut Inventory,
        xp: &mut crate::xp::Experience,
        amount: f32,
        cause: Cause,
        origin: Option<[f64; 3]>,
        disable_shield: f32,
        breach: i32,
        blame: survival::Blame,
    ) -> Result<(), NetError> {
        // `ServerPlayer.isInvulnerableTo`: пока клиент не загрузился, урона нет.
        if !self.client_loaded(me.entry.uuid) {
            return Ok(());
        }
        // `Entity.isInvulnerableToBase`: флаг плагина не спасает только от
        // урона, обходящего неуязвимость (бездна и `/kill` идут мимо `hurt_at`).
        if v.immune {
            return Ok(());
        }
        // `LivingEntity.hurtServer`: огонь не ранит с Огнестойкостью.
        if cause.is_fire() && self.effect_amp(v, "minecraft:fire_resistance").is_some() {
            return Ok(());
        }
        self.wake_player(me.entry.uuid);
        let mut amount = amount.max(0.0);
        // `LivingEntity.hurt`: щит блокирует часть урона до брони и эффектов.
        let blocked = self
            .apply_shield(
                conn,
                me,
                v,
                inv,
                amount,
                cause,
                origin,
                disable_shield,
                blame.by,
            )
            .await?;
        if blocked > 0.0 {
            amount -= blocked;
            if amount <= 0.0 {
                v.mark_blocked_hit();
                // `LivingEntity.hurtServer`: `ENTITY_HURT_PLAYER` срабатывает и
                // при полностью заблокированном уроне (`blocked = true`).
                self.advancement_entity_hurt_player(
                    me.entry.uuid,
                    damage_direct(cause),
                    cause.damage_type(),
                    true,
                );
                return Ok(());
            }
        }
        // `LivingEntity.hurt`: 20 тиков неуязвимости, сильный удар добирает разницу.
        let full = amount;
        let Some(amount) = v.damage_cooldown(amount) else {
            return Ok(());
        };
        // Добор разницы не толкает (`tookFullDamage`).
        let whole = amount == full;
        let flight = blame.flight.filter(|_| whole);
        // Слагаемые урона (`EntityDamageEvent.DamageModifier`).
        let raw = amount + blocked;
        let hit = amount;
        // `LivingEntity.handleEntityDamage`: шлем, броня, Сопротивление, чары.
        let mut amount = amount;
        if cause.damages_helmet() && inv.slots[5].is_some() {
            amount *= 0.75;
        }
        let hatted = amount;
        if !cause.bypasses_armor() {
            let value =
                |name: &str| self.session_attribute(me.entry.uuid, name, inv, &v.effects) as f32;
            let (armor, toughness) = (value("minecraft:armor"), value("minecraft:armor_toughness"));
            // `EnchantmentHelper.modifyArmorEffectiveness`: Breach ослабляет
            // долю брони, а не сами очки (`CombatRules.getDamageAfterAbsorb`).
            amount = survival::after_armor_effective(
                amount,
                armor,
                toughness,
                survival::breach_effectiveness(breach),
            );
        }
        let armored = amount;
        amount = survival::resisted(
            amount,
            self.effect_amp(v, "minecraft:resistance"),
            cause.bypasses_resistance(),
        );
        let resisted = amount;
        // Чары брони (Защита, Невесомость…).
        let prot = if cause.bypasses_enchantments() {
            0.0
        } else {
            let ench =
                |i: usize| inv.slots[i].map(|s| chunkwake_protocol::components::get(s.extra));
            let armor = [
                ("head", ench(5)),
                ("chest", ench(6)),
                ("legs", ench(7)),
                ("feet", ench(8)),
            ];
            let eq: Vec<(&str, &[(i32, i32)])> = armor
                .iter()
                .filter_map(|(n, x)| x.as_ref().map(|x| (*n, x.enchantments.as_slice())))
                .collect();
            crate::enchanting::damage_protection(
                &self.survival.enchanting,
                &eq,
                cause.damage_type(),
            )
        };
        amount = crate::enchanting::after_protection(amount, prot);
        if let Some(reply) = self
            .plugin_event(Event::Damage, me.entry.uuid, || {
                let bukkit = match cause {
                    _ if blame.sweep => "ENTITY_SWEEP_ATTACK",
                    // `CraftEventFactory`: взрыв с виновником — от сущности.
                    Cause::Explosion if blame != survival::Blame::NONE => "ENTITY_EXPLOSION",
                    c => c.bukkit(),
                };
                format!(
                    "{bukkit} {} {raw} {} {} {} {} {} {} {}\n{}",
                    cause.damage_type(),
                    -blocked,
                    hatted - hit,
                    armored - hatted,
                    resisted - armored,
                    amount - resisted,
                    -v.absorption.min(amount),
                    u8::from(blame.crit),
                    self.blame_tokens(blame),
                )
            })
            .await
        {
            match reply.trim() {
                "c" => return Ok(()),
                r => {
                    if let Some(a) = r.strip_prefix("d ").and_then(|a| a.parse::<f32>().ok()) {
                        amount = a.max(0.0);
                    }
                }
            }
        }
        // `hurtHelmet` и `hurtArmor`: четверть удара до брони, не меньше единицы.
        let mut worn = Vec::new();
        if cause.damages_helmet() && self.wear_armor(me, inv, 5, hit, cause) {
            worn.push(5);
        }
        if !cause.bypasses_armor() {
            for slot in [8, 7, 6, 5] {
                if self.wear_armor(me, inv, slot, hatted, cause) {
                    worn.push(slot);
                }
            }
        }
        if let Some(by) = blame.by.filter(|_| !blame.quiet)
            && crate::mobs::is_strike(cause.damage_type())
        {
            let direct =
                blame.direct.is_none() && matches!(cause, Cause::Player(_) | Cause::Mob(_));
            worn.extend(self.struck_player(me, inv, by, direct));
        }
        if !worn.is_empty() {
            self.send_slots(conn, inv, &worn).await?;
        }
        if let Some(flight) = flight {
            self.projectile_push(me, blame, flight);
        }
        if amount <= 0.0 {
            // `KNOCKS_BACK_PLAYERS_EVEN_WITH_ZERO_DAMAGE`: снежок виден как удар.
            if flight.is_some() {
                self.player_cry(me.entry.uuid, hurt_sound(cause));
                self.hub.send(
                    None,
                    self.damage_packet(
                        me.entity_id,
                        cause.damage_type(),
                        self.blamed_entity(blame),
                        blame.direct.map(|d| d.0),
                    ),
                );
            }
            return Ok(());
        }
        // `LivingEntity.actuallyHurt`: жёлтые сердца списываются раньше тела,
        // и полностью поглощённый удар не уменьшает здоровье.
        let incoming = amount;
        amount = v.absorb(amount);
        if amount < incoming {
            self.send_absorption(conn, me, v).await?;
        }
        if amount > 0.0 {
            self.award_stat(
                me.entry.uuid,
                "minecraft:custom",
                "minecraft:damage_taken",
                (amount * 10.0).round() as i32,
            );
        }
        let was_dead = v.dead;
        let died = amount > 0.0 && v.damage(amount);
        if !was_dead
            && let Some(at) =
                origin.or_else(|| self.player_at(me.entry.uuid).map(|(pos, _, _)| pos))
        {
            self.emit_vibration_from(at, "minecraft:entity_damage", me.entry.uuid);
        }
        let saved = died && self.totem_save(conn, me, v, inv).await?;
        self.advancement_entity_hurt_player(
            me.entry.uuid,
            damage_direct(cause),
            cause.damage_type(),
            blocked > 0.0,
        );
        self.send_health(conn, v).await?;
        // `hurtServer`: добор разницы в тике неуязвимости клиенту не показывают.
        if whole {
            self.hub.send(
                None,
                self.damage_packet(
                    me.entity_id,
                    cause.damage_type(),
                    self.blamed_entity(blame),
                    blame.direct.map(|d| d.0),
                ),
            );
            self.tilt_view(conn, me, cause, blocked > 0.0, origin, blame)
                .await?;
            if !saved {
                let cry = if died {
                    PLAYER_DEATH
                } else {
                    hurt_sound(cause)
                };
                self.player_cry(me.entry.uuid, cry);
            }
            if cause.damage_type() == "minecraft:thorns"
                && let Some((at, _, _)) = self.player_at(me.entry.uuid)
            {
                let thorns = "minecraft:enchant.thorns.hit";
                self.play_sound(None, thorns, crate::sounds::PLAYERS, at, 1.0, 1.0);
            }
        }
        if died && !saved {
            let fall = v.fallen;
            self.die(conn, me, inv, xp, cause, blame, fall).await?;
        }
        Ok(())
    }

    /// `LivingEntity.makeSound` у игрока: сам он слышит себя от своего клиента.
    pub(super) fn player_cry(&self, uuid: Uuid, sound: &str) {
        let Some((at, _, _)) = self.player_at(uuid) else {
            return;
        };
        let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
        self.play_sound(Some(uuid), sound, crate::sounds::PLAYERS, at, 1.0, pitch);
    }

    /// `ServerPlayer.indicateDamage`: камера кренится от удара.
    async fn tilt_view(
        &self,
        conn: &mut Connection,
        me: &Online,
        cause: Cause,
        blocked: bool,
        origin: Option<[f64; 3]>,
        blame: survival::Blame,
    ) -> Result<(), NetError> {
        if blocked || survival::no_knockback(cause.damage_type()) {
            return Ok(());
        }
        let (pos, yaw, _) = self
            .player_at(me.entry.uuid)
            .unwrap_or(([0.0; 3], 0.0, 0.0));
        let [x, z] = match (blame.flight, origin) {
            (Some(flight), _) => flight.dir.map(|v| -v),
            (None, Some(from)) => [from[0] - pos[0], from[2] - pos[2]],
            (None, None) => [0.0; 2],
        };
        let yaw = z.atan2(x).to_degrees() as f32 - yaw;
        conn.send(&play::hurt_animation(
            self.ids.hurt_animation,
            me.entity_id,
            yaw,
        ))
        .await
    }

    /// `LivingEntity.dealDefaultKnockback` от снаряда.
    fn projectile_push(&self, me: &Online, blame: survival::Blame, flight: survival::Flight) {
        let uuid = me.entry.uuid;
        let yields = 1.0 - self.player_attribute(uuid, "minecraft:knockback_resistance");
        let on_ground = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|p| p.on_ground);
        let Some(vel) = flight.push(yields, on_ground) else {
            return;
        };
        let vel = if self.wants(Event::EntityKnockback) {
            let by = blame.by.map_or_else(|| "-".into(), |u| self.token_of(u));
            let token = format!("P:{uuid}");
            self.knockback_event(&token, "ENTITY_ATTACK", &by, vel, [0.0; 3])
        } else {
            Some(vel)
        };
        if let Some(vel) = vel {
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, me.entity_id, vel),
            );
        }
    }

    /// `ServerPlayer.attack`: удар рукой по сущности — от клиента и от плагина.
    pub(super) async fn player_attacks(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        target: i32,
        how: AttackPose,
    ) -> Result<(), NetError> {
        let AttackPose {
            mode,
            riding,
            gliding,
            sneaking,
            burning,
            far,
        } = how;
        let uuid = me.entry.uuid;
        let creative = mode == 1;
        let held = state.inv.slots[state.inv.held_slot()];
        let mut hit = self.melee_hit(uuid, &state.inv, &state.vitals, riding, gliding);
        hit.far = far;
        // `causeExtraKnockback` гасит спринт и без полного
        // заряда, если у оружия есть отбрасывание.
        let knockback_level = held.map_or(0, |s| {
            chunkwake_protocol::components::stack_level(s.extra, "minecraft:knockback")
        });
        let stop_sprint = state.vitals.sprinting && (hit.scale > 0.9 || knockback_level > 0);
        // `Player.onAttack`: `PlayerAttackEntityCooldownResetEvent`; отмена сохраняет заряд.
        let mut keep_charge = None;
        if self.wants(Event::CooldownReset) {
            let entity = self.event_entity(target);
            if entity != "-" {
                let speed = self.session_attribute(
                    uuid,
                    "minecraft:attack_speed",
                    &state.inv,
                    &state.vitals.effects,
                ) as f32;
                let ticks = state.vitals.attack_ticks();
                let strength = (ticks as f32 * speed / 20.0).clamp(0.0, 1.0);
                if self
                    .plugin_event(Event::CooldownReset, uuid, || {
                        format!("{entity} {strength}")
                    })
                    .await
                    .is_some_and(|r| r == "c")
                {
                    keep_charge = Some(ticks);
                }
            }
        }
        let mut handled = false;
        if let Some(slot) = self.attack_player(
            uuid,
            target,
            &mut state.inv,
            &mut state.vitals,
            hit,
            creative,
        ) {
            handled = true;
            if state.inv.slots[slot].is_none() {
                self.break_in_hand(me.entity_id, false);
            }
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
        } else if self
            .attack_boat(uuid, target, held, creative, hit)
            .is_some()
            || self
                .attack_minecart(uuid, target, held, creative, hit)
                .is_some()
            || (mode != 3
                && (self.attack_attached(uuid, target).is_some()
                    || self.attack_item_frame(uuid, target, creative).is_some()
                    || self.attack_painting(uuid, target, creative).is_some()
                    || self.attack_armor_stand(uuid, target, creative).is_some()))
        {
            handled = true;
        } else if let Some(slot) = self
            .attack_mob(
                uuid,
                target,
                &mut state.inv,
                creative,
                &mut state.vitals,
                hit,
            )
            .await
        {
            handled = true;
            if state.inv.slots[slot].is_none() {
                self.break_in_hand(me.entity_id, false);
            }
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
        }
        if handled {
            state.vitals.reset_attack();
            if let Some(ticks) = keep_charge {
                state.vitals.set_attack_ticks(ticks);
            }
            if !creative {
                // `Player.causeFoodExhaustion(0.1)`.
                self.exhaust(uuid, &mut state.vitals, 0.1, "ATTACK");
            }
            if stop_sprint {
                state.vitals.sprinting = false;
                self.set_sprinting(uuid, false);
                self.send_pose(conn, me, player_flags(sneaking, false, gliding, burning))
                    .await?;
            }
        }
        Ok(())
    }

    /// Отображаемое имя сущности с этим UUID и стопка в её руке.
    pub(super) fn fighter(&self, uuid: u128) -> Option<(serde_json::Value, Option<Stack>)> {
        let id = Uuid::from_u128(uuid);
        let name = {
            let players = self.hub.players.lock().unwrap();
            players.get(&id).map(|p| p.entry.name.clone())
        };
        if let Some(name) = name {
            let held = self
                .live
                .lock()
                .unwrap()
                .get(&id)
                .and_then(|l| l.slots[36 + l.selected]);
            return Some((self.player_component(id, &name), held));
        }
        let sim = self.sim();
        let mobs = sim.mobs.lock().unwrap();
        let e = mobs.values().find(|e| e.mob.uuid == uuid)?;
        let name = match &e.mob.custom_name {
            Some(name) => serde_json::json!(name),
            None => {
                serde_json::json!({"translate": format!("entity.minecraft.{}", e.mob.species.short())})
            }
        };
        Some((name, e.mob.equipment[0]))
    }

    /// `CombatTracker.getDeathMessage`: падение с помощью врага, удар
    /// названным предметом и смерть «при попытке спастись от…».
    pub(super) fn death_message(
        &self,
        me: &Online,
        cause: Cause,
        blame: survival::Blame,
        fallen: f64,
    ) -> serde_json::Value {
        use serde_json::json;
        let victim = self.player_component(me.entry.uuid, &me.entry.name);
        let key = cause.death_key();
        if cause == Cause::BadRespawnPoint {
            return json!({
                "translate": key,
                "with": [victim, {"translate": "death.attack.badRespawnPoint.link"}]
            });
        }
        // `getMainHandItem` с `CUSTOM_NAME` попадает в сообщение.
        let named = |held: Option<Stack>| {
            held.filter(|s| {
                s.extra != 0
                    && chunkwake_protocol::components::get(s.extra)
                        .custom_name
                        .is_some()
            })
            .map(|s| {
                let name = chunkwake_protocol::components::get(s.extra)
                    .custom_name
                    .clone();
                let name = name.unwrap_or_default();
                let name = serde_json::from_str(&name).unwrap_or(json!(name));
                json!({"text": "[", "extra": [name, "]"]})
            })
        };
        let owner = blame.by.and_then(|by| self.fighter(by));
        if let Some((name, held)) = owner {
            return match named(held) {
                Some(item) => {
                    json!({"translate": format!("{key}.item"), "with": [victim, name, item]})
                }
                None => json!({"translate": key, "with": [victim, name]}),
            };
        }
        let direct = match (blame.direct, cause) {
            (Some((_, kind)), _) | (_, Cause::Mob(kind) | Cause::MobArrow(kind)) => Some(kind),
            (_, Cause::MobExplosion(kind)) => Some(kind),
            (_, Cause::Arrow) => Some("minecraft:arrow"),
            (_, Cause::Player(name) | Cause::Fireworks(Some(name))) => {
                let name = match self.player_uuid_by_name(name) {
                    Some(id) => self.player_component(id, name),
                    None => json!(name),
                };
                return json!({"translate": key, "with": [victim, name]});
            }
            _ => None,
        };
        if let Some(kind) = direct {
            let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
            return json!({
                "translate": key,
                "with": [victim, {"translate": format!("entity.minecraft.{kind}")}]
            });
        }
        // `LivingEntity.getKillCredit`: кто бил последние 100 тиков.
        let now = self.game_time.load(Ordering::Relaxed);
        let credit = self
            .live
            .lock()
            .unwrap()
            .get(&me.entry.uuid)
            .filter(|l| now - l.last_hurt_by_at <= 100)
            .and_then(|l| l.last_hurt_by);
        let credit = credit.and_then(|by| self.fighter(by));
        if matches!(cause, Cause::Fall) && fallen > 5.0 {
            return match credit {
                Some((name, held)) => match named(held) {
                    Some(item) => {
                        json!({"translate": "death.fell.assist.item", "with": [victim, name, item]})
                    }
                    None => json!({"translate": "death.fell.assist", "with": [victim, name]}),
                },
                None => json!({"translate": "death.fell.accident.generic", "with": [victim]}),
            };
        }
        match credit {
            Some((name, _)) => {
                json!({"translate": format!("{key}.player"), "with": [victim, name]})
            }
            None => json!({"translate": key, "with": [victim]}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Звук боли игрока совпадает с полем `effects` каждого вида урона.
    #[test]
    fn hurt_sounds_match_the_damage_types() {
        let Ok(root) = std::env::var("CHUNKWAKE_DATA") else {
            return;
        };
        let dir = std::path::Path::new(&root).join("data/minecraft/damage_type");
        let mut seen = 0;
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let kind: serde_json::Value = serde_json::from_str(&text).unwrap();
            let name = path.file_stem().unwrap().to_str().unwrap();
            let id: &'static str = Box::leak(format!("minecraft:{name}").into_boxed_str());
            let sound = match kind["effects"].as_str().unwrap_or("hurt") {
                "burning" => "hurt_on_fire",
                "drowning" => "hurt_drown",
                "freezing" => "hurt_freeze",
                "poking" => "hurt_sweet_berry_bush",
                _ => "hurt",
            };
            assert_eq!(
                hurt_sound(Cause::Typed(id)),
                format!("minecraft:entity.player.{sound}"),
                "{name}"
            );
            seen += 1;
        }
        assert!(seen > 40);
    }
}
