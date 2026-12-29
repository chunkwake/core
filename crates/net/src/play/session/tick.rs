//! Тик игрока по фазам.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Тик игрока: порядок фаз — порядок ванили.
    pub(super) async fn on_tick(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        self.tick_window(conn, me, state, sess).await?;
        self.tick_use_item(conn, me, state, sess).await?;
        self.tick_gear(me, state, sess);
        self.recover_from_lag(conn, me, sess).await?;
        self.tick_view(conn, me, state, sess).await?;
        self.tick_environment(conn, me, state, sess).await?;
        self.tick_digging(conn, me, state, sess).await?;
        self.tick_pickup(conn, me, state, sess).await?;
        self.tick_consume(conn, me, state, sess).await?;
        self.tick_effects(conn, me, state, sess).await?;
        self.tick_food(conn, me, state, sess).await
    }

    /// `LivingEntity.detectEquipmentUpdates`: остальные видят, что у игрока в
    /// руках и на нём, и чем он пользуется.
    fn tick_gear(&self, me: &Online, state: &PlayerState, sess: &mut Session) {
        let slots = &state.inv.slots;
        let using = sess
            .spyglass
            .or_else(|| state.vitals.block_use.map(|(slot, _, _)| slot))
            .or_else(|| sess.drawing.map(|(slot, _)| slot))
            .or_else(|| sess.trident_use.map(|(slot, _, _, _)| slot))
            .or_else(|| sess.eating.map(|(slot, ..)| slot))
            .or_else(|| sess.drinking.map(|(slot, _, _, _)| slot))
            .or_else(|| sess.spear_use.as_ref().map(|s| s.slot))
            .or_else(|| sess.brush_use.as_ref().map(|b| b.slot))
            .or_else(|| sess.bundle_use.as_ref().map(|b| b.slot));
        let gear = Outfit {
            slots: [
                state.inv.held(),
                slots[8],
                slots[7],
                slots[6],
                slots[5],
                slots[survival::OFFHAND],
            ],
            // `stopUsingItem` снимает только «пользуется», рука остаётся.
            using: using.map_or(sess.gear.using & 2, |slot| {
                if slot == survival::OFFHAND { 3 } else { 1 }
            }) | if state.vitals.spin > 0 { 4 } else { 0 },
        };
        let riding = sess.in_boat || sess.in_cart || sess.in_horse.is_some();
        if let Some(p) = self.hub.players.lock().unwrap().get_mut(&me.entry.uuid) {
            p.riding = riding;
        }
        if gear == sess.gear {
            return;
        }
        for packet in self.gear_packets(me.entity_id, &sess.gear, &gear) {
            self.hub
                .send_about_except(Some(me.entry.uuid), me.entity_id, packet);
        }
        // Общие данные сущности приходят и самому игроку.
        if sess.gear.using != gear.using {
            self.send_to(
                me.entry.uuid,
                play::entity_meta(
                    self.ids.set_entity_data,
                    me.entity_id,
                    &[(8, play::Meta::Byte(gear.using))],
                ),
            );
        }
        sess.gear = gear;
        if let Some(p) = self.hub.players.lock().unwrap().get_mut(&me.entry.uuid) {
            p.gear = gear;
        }
    }

    /// Окно, спам чата и скорость: всё, что идёт раньше предметов.
    pub(super) async fn tick_window(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        sess.game_ticks += 1;
        self.end_cooldowns(uuid);
        // Рог гудит, пока не кончится его `use_duration`.
        if sess.horn_ends == Some(sess.game_ticks) {
            sess.horn_ends = None;
            sess.spyglass = None;
        }
        // Внешний сброс (брыкание дикой лошади): сервер уже снял
        // всадника, локальный флаг не должен разрешать управление.
        if let Some(hid) = sess.in_horse {
            let mounted = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .get(&hid)
                .is_some_and(|e| e.players().any(|r| r.0 == uuid));
            if !mounted {
                sess.in_horse = None;
            }
        }
        sess.chat_spam = (sess.chat_spam - 1).max(0);
        if let Some(mut hold) = sess.bundle_use.take() {
            let dead = state.vitals.dead || sess.login.spawn.game_mode == 3;
            self.bundle_tick(conn, uuid, &mut state.inv, &mut hold, dead)
                .await?;
            if hold.remaining > 0 {
                sess.bundle_use = Some(hold);
            }
        }
        // Затухание `deltaMovement` (трение воздуха 0.91 по горизонтали).
        sess.impulse2 *= 0.91 * 0.91;
        // `ServerPlayer.tick`: `containerMenu.stillValid(player)` каждый
        // тик — сломанный или оставшийся далеко контейнер закрывается,
        // иначе сундук можно было бы листать после жемчуга или телепорта.
        if sess.window.as_ref().is_some_and(|w| {
            state.vitals.dead || !self.window_valid(w) || !self.window_in_reach(w, uuid)
        }) {
            if let Some(w) = sess.window.as_ref() {
                conn.send(&chunkwake_protocol::inventory::container_close(
                    ids.container_close,
                    w.id,
                ))
                .await?;
            }
            self.close_with_event(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                uuid,
                if state.vitals.dead {
                    "DEATH"
                } else {
                    "CANT_USE"
                },
            )
            .await;
            self.send_inventory(conn, &mut state.inv).await?;
        }
        // Плагин мог изменить block entity через `Container.getInventory()`:
        // открытое окно догоняет ревизию, не дожидаясь клика.
        if let Some(w) = sess.window.as_mut().filter(|w| plugin_of(w.pos).is_some()) {
            let now = self.linked_player_items(w.pos);
            if now.as_ref().is_some_and(|now| *now != w.slots) {
                w.slots = now.unwrap_or_default();
                self.send_window(
                    conn,
                    &mut state.inv,
                    sess.window.as_ref(),
                    sess.window.as_ref().map_or(0, |w| w.id),
                )
                .await?;
            }
        }
        if let Some(w) = sess.window.as_mut() {
            let revision = self.container_revision(&w.positions());
            if revision > w.revision {
                w.slots = self.window_slots(w);
                w.revision = revision;
                self.send_window(conn, &mut state.inv, Some(&*w), w.id)
                    .await?;
            }
        }
        Ok(())
    }

    /// `ServerPlayer.updateUsingItem` и щётка.
    pub(super) async fn tick_use_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        state.vitals.tick_attack(state.inv.held().map(|s| s.item));
        // `ServerPlayer.updateUsingItem`: триггер каждый тик, пока
        // предмет используется: труба, лук/арбалет, еда, зелья,
        // трезубец, копьё.
        let using = sess
            .spyglass
            .or_else(|| state.vitals.block_use.map(|(slot, _, _)| slot))
            .or_else(|| sess.drawing.map(|(slot, _)| slot))
            .or_else(|| sess.trident_use.map(|(slot, _, _, _)| slot))
            .or_else(|| sess.eating.map(|(slot, ..)| slot))
            .or_else(|| sess.drinking.map(|(slot, _, _, _)| slot))
            .or_else(|| sess.spear_use.as_ref().map(|s| s.slot));
        if let Some(slot) = using {
            let name = state
                .inv
                .slots
                .get(slot)
                .copied()
                .flatten()
                .filter(|_| !state.vitals.dead)
                .map(|s| self.item_name(s.item));
            match name {
                Some(name) => {
                    let look = self.looking_at_entity(uuid);
                    self.advancement_using_item(
                        uuid,
                        name,
                        look,
                        &state.inv.slots,
                        state.inv.selected,
                    );
                }
                // Предмет исчез из слота: сбрасываем только трубу,
                // остальные машины состояний чистят себя сами.
                None if sess.spyglass == Some(slot) => sess.spyglass = None,
                None => {}
            }
        }
        if let Some((slot, start)) = sess.drawing
            && !state.vitals.dead
        {
            let held = sess.game_ticks.saturating_sub(start);
            let mode = sess.login.spawn.game_mode;
            self.pull_crossbow(conn, uuid, &mut state.inv, slot, held, mode)
                .await?;
        }
        if let Some(mut b) = sess.brush_use.take() {
            b.ticks += 1;
            let reach = self.block_interaction_range(uuid);
            let held = state.inv.slots.get(b.slot).copied().flatten();
            let still = !state.vitals.dead
                && held.is_some_and(|s| self.item_name(s.item) == "minecraft:brush")
                && self
                    .player_at(uuid)
                    .is_some_and(|(p, _, _)| block_reach(eye_of(p), b.pos, reach + 1.0))
                && self.block(b.pos).is_some_and(|s| {
                    matches!(
                        self.state_name(s),
                        "minecraft:suspicious_sand" | "minecraft:suspicious_gravel"
                    )
                });
            if still {
                if b.ticks % 10 == 5 {
                    let at = [
                        b.pos[0] as f64 + 0.5,
                        b.pos[1] as f64 + 0.5,
                        b.pos[2] as f64 + 0.5,
                    ];
                    match self.brush_hit(b.pos, b.hits) {
                        BrushHit::Miss => {}
                        BrushHit::Progress(state_id, hits, sound) => {
                            self.set_block(b.pos, state_id);
                            conn.send(&play::block_update(
                                ids.block_update,
                                b.pos,
                                state_id as i32,
                            ))
                            .await?;
                            self.play_sound(None, sound, crate::sounds::BLOCKS, at, 1.0, 1.0);
                            b.hits = hits;
                            sess.brush_use = Some(b);
                        }
                        BrushHit::Done(state_id, drops, sound) => {
                            conn.send(&play::block_update(
                                ids.block_update,
                                b.pos,
                                state_id as i32,
                            ))
                            .await?;
                            self.play_sound(None, sound, crate::sounds::BLOCKS, at, 1.0, 1.0);
                            for stack in drops {
                                let vel = items::pop_velocity(rand::random(), rand::random());
                                self.drop_item(at, vel, stack, items::BLOCK_DELAY);
                            }
                            if sess.login.spawn.game_mode != 1
                                && let Some(mut s) = state.inv.slots[b.slot]
                            {
                                state.inv.slots[b.slot] =
                                    (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                                self.send_slots(conn, &mut state.inv, &[b.slot]).await?;
                            }
                        }
                    }
                } else {
                    sess.brush_use = Some(b);
                }
            }
        }
        Ok(())
    }

    /// Статистика времени, слежение за сущностями и отправка чанков.
    pub(super) async fn tick_view(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        self.award_stat(uuid, "minecraft:custom", "minecraft:play_time", 1);
        self.award_stat(uuid, "minecraft:custom", "minecraft:total_world_time", 1);
        if sess.sneaking {
            self.award_stat(uuid, "minecraft:custom", "minecraft:sneak_time", 1);
        }
        if !state.vitals.dead {
            self.award_stat(uuid, "minecraft:custom", "minecraft:time_since_death", 1);
        }
        let sleeping = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|p| p.sleeping.is_some());
        if sleeping {
            if !sess.was_sleeping {
                self.reset_stat(uuid, "minecraft:custom", "minecraft:time_since_rest");
            }
        } else {
            self.award_stat(uuid, "minecraft:custom", "minecraft:time_since_rest", 1);
        }
        sess.was_sleeping = sleeping;
        // Слежение до отправки чанков, как в ванили (тик мира, затем
        // `send chunks`): сущность в только что пришедшем чанке
        // появится тиком позже.
        let at = self.player_at(uuid).map(|p| p.0).unwrap_or(me.pos);
        sess.stream.pos = at;
        // `ChunkMap.move`: седок сам позицию не шлёт, поэтому область чанков
        // идёт за транспортом здесь — и у водителя, и у пассажиров.
        if sess.in_boat || sess.in_cart || sess.in_horse.is_some() {
            let now = ((at[0].floor() as i32) >> 4, (at[2].floor() as i32) >> 4);
            if now != sess.center {
                self.stream_move(conn, &mut sess.stream, now).await?;
                sess.center = now;
            }
        }
        sess.out.clear();
        self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
        self.update_tracking(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
        if !sess.out.is_empty() {
            conn.send_frames(&sess.out).await?;
        }
        self.stream_tick(conn, &mut sess.stream).await?;
        self.tick_maps(conn, uuid, &state.inv).await?;
        Ok(())
    }

    /// `LivingEntity.baseTick`: блоки вокруг, воздух, огонь, холод и граница мира.
    pub(super) async fn tick_environment(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let feet = self.player_at(uuid).map(|p| p.0).unwrap_or(me.pos);
        // `Block.stepOn` (`applyEffectsFromBlocks`, блок `getOnPosLegacy`):
        // на земле хрупкий лёд трескается, а не крадучись — редстоун-руда
        // загорается.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .is_some_and(|p| p.on_ground)
        {
            let on = [
                feet[0].floor() as i32,
                (feet[1] - 0.2).floor() as i32,
                feet[2].floor() as i32,
            ];
            if !sess.sneaking {
                self.touch_redstone_ore(on);
            }
            self.step_brittle(on, Stepper::Player(uuid));
        }
        // Отменённые плагином клетки проба видит воздухом.
        let ignored = if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self.wants(crate::live::Event::EntityInsideBlock)
        {
            self.inside_block_events(&format!("P:{uuid}"), feet, 0.6, 1.8)
        } else {
            Vec::new()
        };
        let mut view = crate::environment::probe(feet, 0.6, 1.8, EYE_HEIGHT, |p| {
            if ignored.contains(&p) {
                0
            } else {
                self.environment_kind(self.block(p))
            }
        });
        state.vitals.tick_impulse();
        state.vitals.spin = state.vitals.spin.saturating_sub(1);
        let eye = self
            .update_pose(
                conn,
                me,
                PoseInput {
                    sneaking: sess.sneaking,
                    sprinting: state.vitals.sprinting,
                    gliding: sess.gliding,
                    burning: sess.burning_visual,
                    flying: sess.flying,
                    riding: sess.in_boat || sess.in_cart,
                    spinning: state.vitals.spin > 0,
                    fixed: sess.fixed_pose,
                    free: sess.login.spawn.game_mode == 3,
                    in_water: view.water,
                    under_water: view.submerged,
                },
            )
            .await?;
        if self
            .effect_amp(&state.vitals, "minecraft:water_breathing")
            .is_some()
            || self
                .effect_amp(&state.vitals, "minecraft:conduit_power")
                .is_some()
            || !sess.survival
        {
            view.submerged = false;
        } else if view.submerged
            && self
                .effect_amp(&state.vitals, "minecraft:breath_of_the_nautilus")
                .is_some()
        {
            view.hold_air = true;
        }
        if view.submerged {
            view.oxygen = self.session_attribute(
                uuid,
                "minecraft:oxygen_bonus",
                &state.inv,
                &state.vitals.effects,
            );
        }
        let moved = (0..3).any(|axis| (feet[axis] - sess.last_environment_pos[axis]).abs() > 0.003);
        if !state.vitals.dead && sess.login.spawn.game_mode != 3 {
            let step = Step {
                feet,
                moved: (feet[0] - sess.last_environment_pos[0])
                    .hypot(feet[2] - sess.last_environment_pos[2]),
                changed_block: feet.map(|v| v.floor())
                    != sess.last_environment_pos.map(|v: f64| v.floor()),
                flying: sess.flying || sess.gliding,
                tick: sess.game_ticks,
                creative: sess.login.spawn.game_mode == 1,
            };
            let worn = self.boots_step(uuid, &mut state.inv, &mut state.vitals, step);
            if worn {
                self.send_slots(conn, &mut state.inv, &[8]).await?;
            }
        }
        if feet[0] != sess.last_environment_pos[0] || feet[2] != sess.last_environment_pos[2] {
            self.snow_flurry(feet);
        }
        sess.last_environment_pos = feet;
        let leather = state.inv.slots[5..=8]
            .iter()
            .flatten()
            .any(|s| self.item_name(s.item).starts_with("minecraft:leather_"));
        view.freezing = self
            .effect_kinds()
            .freezing
            .is_some_and(|id| state.vitals.effect(id).is_some());
        let old_air = sess.environment.air;
        let old_frozen = sess.environment.frozen;
        let pulse = if state.vitals.dead {
            sess.environment = Default::default();
            Default::default()
        } else {
            // `Player.getFireImmuneTicks` — 20: секунда до поджога.
            sess.environment.ignition_delay = crate::environment::PLAYER_IGNITION;
            sess.environment.step(view, sess.game_ticks, leather)
        };
        // `Entity.tick` → `remainingFireTicks`: вода тушит, иначе тик тает.
        if state.vitals.fire_ticks > 0 {
            if view.submerged || sess.environment.burning > 0 {
                state.vitals.fire_ticks = 0;
            } else {
                state.vitals.fire_ticks -= 1;
            }
        }
        state.vitals.air = sess.environment.air;
        state.vitals.frozen = sess.environment.frozen;
        let burning_now = sess.environment.burning > 0 || state.vitals.fire_ticks > 0;
        if burning_now != sess.burning_visual {
            sess.burning_visual = burning_now;
            self.mark_burning(uuid, burning_now);
            self.send_pose(
                conn,
                me,
                player_flags(
                    sess.sneaking,
                    state.vitals.sprinting,
                    sess.gliding,
                    burning_now,
                ),
            )
            .await?;
        }
        sess.environment.air = self.air_event(uuid, old_air, sess.environment.air);
        if sess.environment.air != old_air {
            let packet = chunkwake_protocol::inventory::set_entity_air(
                ids.set_entity_data,
                me.entity_id,
                sess.environment.air,
            );
            conn.send(&packet).await?;
            self.hub.send(Some(uuid), packet);
        }
        if sess.environment.frozen != old_frozen {
            let packet = chunkwake_protocol::inventory::set_entity_frozen(
                ids.set_entity_data,
                me.entity_id,
                sess.environment.frozen as i32,
            );
            conn.send(&packet).await?;
            self.hub.send(Some(uuid), packet);
        }
        if sess.survival && !state.vitals.dead {
            let fire_damage = self.vars.flag("fire_damage");
            // `LivingEntity.baseTick`: спящий в стене не задыхается.
            let in_wall = view.walls
                && !sess.was_sleeping
                && crate::environment::in_wall(feet, 0.6, eye, |c| {
                    self.suffocating(self.block(c), c)
                });
            let hits = [
                (in_wall, 1.0, Cause::Typed("minecraft:in_wall")),
                (
                    pulse.drown && self.vars.flag("drowning_damage"),
                    2.0,
                    Cause::Drown,
                ),
                (pulse.burn && fire_damage, 1.0, Cause::Fire),
                (
                    state.vitals.fire_ticks > 0
                        && sess.environment.burning == 0
                        && state.vitals.fire_ticks.is_multiple_of(20)
                        && fire_damage,
                    1.0,
                    Cause::Fire,
                ),
                (pulse.cactus, 1.0, Cause::Cactus),
                (pulse.berries && moved, 1.0, Cause::Berry),
                (
                    pulse.magma
                        && fire_damage
                        && !sess.sneaking
                        && !state.inv.slots[8].is_some_and(|s| {
                            chunkwake_protocol::components::stack_level(
                                s.extra,
                                "minecraft:frost_walker",
                            ) > 0
                        }),
                    1.0,
                    Cause::Magma,
                ),
                (
                    pulse.campfire > 0.0 && fire_damage,
                    pulse.campfire,
                    Cause::Campfire,
                ),
                (
                    pulse.fire > 0.0 && fire_damage,
                    pulse.fire,
                    Cause::Typed("minecraft:in_fire"),
                ),
                (pulse.lava && fire_damage, 4.0, Cause::Lava),
                (
                    pulse.freeze > 0.0 && self.vars.flag("freeze_damage"),
                    pulse.freeze,
                    Cause::Freeze,
                ),
            ];
            if view.trigger
                && self.difficulty().id() > 0
                && let Some(&id) = self.survival.effects.get("minecraft:wither")
                && self.with_world(|w| self.in_wither_rose(w, feet, crate::mobs::PLAYER_SIZE))
            {
                self.push_control(
                    uuid,
                    Control::Effect {
                        effect: crate::survival::Effect::plain(id, 0, 40),
                        force: false,
                        command: false,
                    },
                );
            }
            for (hit, amount, cause) in hits {
                if hit && !state.vitals.dead {
                    self.hurt(
                        conn,
                        me,
                        &mut state.vitals,
                        &mut state.inv,
                        &mut state.xp,
                        amount,
                        cause,
                    )
                    .await?;
                }
            }
            // `LivingEntity.baseTick`: каждый тик, даже если игрок
            // стоит. Пакет движения приходит реже и урон бы пропускал.
            if !state.vitals.dead {
                let now = self.game_time.load(Ordering::Relaxed);
                let amount = self.border_at(now).outside_damage(now, feet[0], feet[2]);
                if amount > 0.0 {
                    self.hurt_at(
                        conn,
                        me,
                        &mut state.vitals,
                        &mut state.inv,
                        &mut state.xp,
                        amount,
                        Cause::OutsideBorder,
                        Some(feet),
                        0.0,
                        0,
                        survival::Blame::NONE,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }

    /// Атрибуты и ломка блока (`ServerPlayerGameMode.tick`).
    pub(super) async fn tick_digging(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        self.sync_attributes(
            conn,
            uuid,
            me.entity_id,
            state,
            &mut sess.ench_attrs,
            &mut sess.ench_gear,
            &mut sess.effects_seen,
            &mut sess.attribute_seen,
        )
        .await?;
        let now = sess.digging.or(sess.delayed).and_then(|(pos, start)| {
            let block = self.block(pos).unwrap_or(AIR);
            let p = self.destroy_progress(
                uuid,
                block,
                &state.inv.slots,
                state.inv.held_slot(),
                &state.vitals,
            );
            (block != AIR).then(|| {
                (
                    pos,
                    ((p * (sess.game_ticks - start) as f32) * 10.0).min(9.0) as i8,
                )
            })
        });
        if now != sess.crack {
            // `ServerLevel.destroyBlockProgress`: `BlockBreakProgressUpdateEvent`.
            if let Some((pos, stage)) = now.or(sess.crack.map(|(pos, _)| (pos, -1))) {
                self.notify_event(Event::BreakProgress, uuid, || {
                    let progress = f32::from(stage.clamp(0, 10)) / 10.0;
                    format!("{} {progress} P:{uuid}", world_events::xyz(pos))
                });
            }
            let packet = match (now, sess.crack) {
                (Some((pos, stage)), _) => {
                    play::block_destruction(ids.block_destruction, me.entity_id, pos, stage)
                }
                (None, Some((pos, _))) => {
                    play::block_destruction(ids.block_destruction, me.entity_id, pos, -1)
                }
                (None, None) => unreachable!(),
            };
            self.hub.send(Some(uuid), packet);
            sess.crack = now;
        }
        if sess.delayed.is_none()
            && let Some((pos, start)) = sess.digging
        {
            let block = self.block(pos).unwrap_or(AIR);
            let spent = sess.game_ticks - start;
            let p = self.destroy_progress(
                uuid,
                block,
                &state.inv.slots,
                state.inv.held_slot(),
                &state.vitals,
            ) * (spent + 1) as f32;
            if block == AIR {
                sess.digging = None;
            } else if (0.0..=1.0).contains(&p) {
                // Удары по блоку слышат и видят все, крошки летят с этой грани.
                let event = if spent.is_multiple_of(4) { 2020 } else { 2019 };
                let face = i32::from(sess.dig_face);
                let packet = play::level_event(ids.level_event, event, pos, face, false);
                self.hub.send(None, packet);
            }
        }
        if let Some((pos, start)) = sess.delayed {
            let block = self.block(pos).unwrap_or(AIR);
            if block == AIR {
                sess.delayed = None;
            } else {
                let p = self.destroy_progress(
                    uuid,
                    block,
                    &state.inv.slots,
                    state.inv.held_slot(),
                    &state.vitals,
                );
                if p * (sess.game_ticks - start + 1) as f32 >= 1.0 {
                    sess.delayed = None;
                    self.mine(conn, uuid, pos, block, state).await?;
                }
            }
        }
        // Снимок читают не только плагины: по нему идут достижения за предметы,
        // мобы и жители. Без плагинов он раньше ждал команды или окна.
        self.publish_live(uuid, state, sess.login.spawn.game_mode);
        Ok(())
    }

    /// Удержание предмета, снимок сохранения и подбор.
    pub(super) async fn tick_pickup(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let using = sess
            .drawing
            .map(|d| d.0)
            .or_else(|| sess.trident_use.map(|t| t.0))
            .or_else(|| sess.eating.as_ref().map(|e| e.0))
            .or_else(|| sess.drinking.as_ref().map(|d| d.0))
            .or_else(|| sess.spear_use.as_ref().map(|s| s.slot))
            .or_else(|| sess.bundle_use.as_ref().map(|b| b.slot))
            .or(sess.spyglass)
            .or_else(|| sess.brush_use.as_ref().map(|b| b.slot))
            .or_else(|| state.vitals.block_use.map(|b| b.0));
        self.watch_player(uuid, &mut sess.watch, state);
        let was_using = sess.watch.use_ticks > 0;
        sess.watch.use_ticks = if using.is_some() {
            sess.watch.use_ticks.saturating_add(1)
        } else {
            0
        };
        if using.is_some() || was_using {
            self.note_using(uuid, using, sess.watch.use_ticks);
        }
        // `LivingEntity.startUsingItem`/`stopUsingItem`; копья без вибраций
        // (`use_effects.interact_vibrations`).
        if sess.spear_use.is_some() {
            sess.watch.silent_use = true;
        }
        if using.is_some() != was_using {
            if !sess.watch.silent_use
                && let Some((feet, _, _)) = self.player_at(uuid)
            {
                let event = if was_using {
                    "minecraft:item_interact_finish"
                } else {
                    "minecraft:item_interact_start"
                };
                self.emit_vibration_from(feet, event, uuid);
            }
            if was_using {
                sess.watch.silent_use = false;
            }
        }
        if state.vitals.dead || !self.holds_rod(&state.inv) {
            self.stop_fishing(uuid);
        }
        if self.pull_ender(uuid, &mut state.ender)
            && let Some(w) = sess.window.as_mut().filter(|w| w.kind == Kind::EnderChest)
        {
            w.slots.clone_from(&state.ender);
            self.send_window(conn, &mut state.inv, Some(&*w), w.id)
                .await?;
        }
        sess.saved_ticks += 1;
        if sess.saved_ticks >= SNAPSHOT_TICKS {
            sess.saved_ticks = 0;
            self.snapshot(uuid, state);
        }
        // Режим текущий: со входа он устарел бы после `/gamemode`.
        let collects = {
            let mut players = self.hub.players.lock().unwrap();
            match players.get_mut(&uuid) {
                Some(p) => {
                    p.collects = !state.vitals.dead && p.entry.game_mode != 3;
                    p.collects
                }
                None => false,
            }
        };
        if collects && let Some((feet, _, _)) = self.player_at(uuid) {
            // Отменённые плагинами подборы (`EntityPickupItemEvent`).
            let mut vetoed = HashSet::new();
            if self.event_listens(Event::PlayerAttemptPickupItem) {
                for (id, s) in self.pickup_candidates(uuid, feet) {
                    let name = self.item_name(s.item);
                    if self.veto(Event::PlayerAttemptPickupItem, uuid, || {
                        format!("{name} {} 0", s.count)
                    }) {
                        vetoed.insert(id);
                    }
                }
            }
            if self.hooks().is_some_and(|h| h.listens(Event::Pickup)) {
                for (id, s) in self.pickup_candidates(uuid, feet) {
                    let name = self.item_name(s.item);
                    if self
                        .cancelled(Event::Pickup, uuid, || format!("{name} {} 0", s.count))
                        .await
                    {
                        vetoed.insert(id);
                    }
                }
            }
            if self.hooks().is_some_and(|h| h.listens(Event::PickupArrow)) {
                for (id, p) in self.arrow_candidates(feet) {
                    if self
                        .cancelled(Event::PickupArrow, uuid, || {
                            format!("{} {} {}", p[0], p[1], p[2])
                        })
                        .await
                    {
                        vetoed.insert(id);
                    }
                }
            }
            let changed = if state.vitals.no_pickup {
                Vec::new()
            } else {
                self.pickup(uuid, me.entity_id, feet, &mut state.inv, &vetoed)
            };
            if !changed.is_empty() {
                self.send_slots(conn, &mut state.inv, &changed).await?;
            }
            if sess.xp_delay > 0 {
                sess.xp_delay -= 1;
            } else if let Some(orb) = self.orb_near(feet)
                && self
                    .absorb_orb(conn, uuid, me.entity_id, state, orb)
                    .await?
            {
                let delay = crate::orbs::TAKE_DELAY;
                sess.xp_delay = self
                    .sync_player_event(Event::PlayerExpCooldownChange, uuid, || {
                        format!("{delay} PICKUP_ORB")
                    })
                    .and_then(|r| r.trim().parse().ok())
                    .unwrap_or(delay);
                state.vitals.xp_ready_at =
                    self.game_time.load(Ordering::Relaxed) + i64::from(sess.xp_delay);
            }
        }
        Ok(())
    }

    /// Конец еды и питья.
    pub(super) async fn tick_consume(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let now = Instant::now();
        // `ItemStack.onUseTick`: пока предмет в руке, остальные слышат, как едят.
        let used = sess
            .eating
            .map(|(slot, item, extra, _, done)| (slot, item, extra, done))
            .or(sess.drinking);
        match used {
            Some((slot, item, extra, done))
                if done > now
                    && !state.vitals.dead
                    && state.inv.slots[slot].is_some_and(|s| s.item == item)
                    && (slot == state.inv.held_slot() || slot == survival::OFFHAND) =>
            {
                self.consume_tick(uuid, item, extra, done - now, &mut sess.chewed);
            }
            Some(_) => {}
            None => sess.chewed = 0,
        }
        if let Some((slot, item, extra, done)) = sess.drinking
            && Instant::now() >= done
        {
            sess.drinking = None;
            let in_hand = slot == state.inv.held_slot() || slot == survival::OFFHAND;
            let same = state.inv.slots[slot].is_some_and(|s| s.item == item && s.extra == extra);
            if in_hand && same && !state.vitals.dead && sess.login.spawn.game_mode != 3 {
                self.finish_drink(conn, me, state, slot, sess.survival)
                    .await?;
            }
        }
        if sess.login.spawn.game_mode != 3
            && let Some((slot, item, extra, food, done)) = sess.eating
            && Instant::now() >= done
        {
            sess.eating = None;
            // Предмет мог смениться (клики): едим, только если та же стопка на месте.
            let same = state.inv.slots[slot].is_some_and(|s| s.item == item && s.extra == extra);
            let eaten = state.inv.slots[slot].map(|s| self.item_name(s.item).to_owned());
            let suspicious = state.inv.slots[slot]
                .map(|s| {
                    chunkwake_protocol::components::get(s.extra)
                        .suspicious
                        .clone()
                })
                .unwrap_or_default();
            let in_hand = slot == state.inv.held_slot() || slot == survival::OFFHAND;
            if same
                && in_hand
                && self
                    .consume_cancelled(uuid, state.inv.slots[slot], slot)
                    .await
            {
                // Paper: отмена — `stopUsingItem` и пересылка предмета и сытости.
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
                self.send_health(conn, &state.vitals).await?;
            } else if same
                && in_hand
                && let Some(stack) = state.inv.slots[slot]
            {
                // `FoodData.eat` в Paper: `FoodLevelChangeEvent` с едой; отмена —
                // ни еды, ни насыщения, иначе прибавка до выбранного уровня.
                let old = state.vitals.food;
                if let Some(level) = self
                    .food_event(uuid, old + food.nutrition, eaten.as_deref())
                    .await
                {
                    state.vitals.eat(level - old, food.saturation);
                }
                let remainder = chunkwake_protocol::components::get(stack.extra)
                    .use_remainder
                    .filter(|rest| rest.count > 0)
                    .or_else(|| (food.remainder >= 0).then(|| Stack::new(food.remainder, 1)));
                // `ItemStack.consume`: в креативе стопка не убывает.
                let remainder = remainder.filter(|_| sess.survival);
                if !sess.survival {
                } else if stack.count <= 1 {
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
                for e in suspicious {
                    let effect = survival::Effect::plain(
                        e.effect,
                        e.amplifier.clamp(0, 255) as u8,
                        e.duration,
                    );
                    let fresh = state.vitals.effect(effect.id).is_none();
                    if state.vitals.add_effect(effect, false) {
                        conn.send(&chunkwake_protocol::inventory::update_mob_effect(
                            self.ids.update_mob_effect,
                            me.entity_id,
                            effect.id,
                            effect.amplifier as i32,
                            effect.duration,
                            effect.flags() | (u8::from(fresh) * player_state::BLEND),
                        ))
                        .await?;
                    }
                }
                self.consume_sound(uuid, stack.item, stack.extra);
                self.eaten_sounds(uuid, stack.item, stack.extra);
                self.apply_consume(conn, me, state, stack.item, stack.extra, sess.survival)
                    .await?;
                self.arm_item_cooldown(conn, uuid, stack.item, stack.extra)
                    .await?;
                if remainder.is_some() {
                    self.send_inventory(conn, &mut state.inv).await?;
                } else {
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.send_health(conn, &state.vitals).await?;
                conn.send(&chunkwake_protocol::inventory::entity_event(
                    ids.entity_event,
                    me.entity_id,
                    chunkwake_protocol::inventory::ENTITY_EVENT_USE_ITEM_COMPLETE,
                ))
                .await?;
                if let Some((feet, _, _)) = self.player_at(uuid) {
                    self.emit_vibration_from(feet, "minecraft:eat", uuid);
                }
                if let Some(name) = eaten {
                    self.advancement_trigger(uuid, "minecraft:consume_item", Some(&name));
                }
            }
        }
        Ok(())
    }

    /// Копьё, щит, эффекты и элитры.
    pub(super) async fn tick_effects(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // Длительность тикает и в креативе. Урон от эффектов — только там, где игрок уязвим.
        // `ItemStack.onUseTick` → `KineticWeapon.damageEntities`:
        // урон копья по скорости, пока предмет удерживают.
        let mut stop_spear = false;
        if let Some(use_state) = sess.spear_use.as_mut() {
            let held_ok = state.inv.slots[use_state.slot].is_some_and(|s| s.item == use_state.item);
            if state.vitals.dead || !held_ok {
                stop_spear = true;
            } else if let Some((feet, yaw, pitch)) = self.player_at(uuid) {
                let ticks = (use_state.started.elapsed().as_millis() / 50) as i32;
                let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
                let speed = (0..3)
                    .map(|i| dir[i] * (feet[i] - use_state.last_pos[i]) * 20.0)
                    .sum::<f64>();
                use_state.last_pos = feet;
                self.kinetic_strike(
                    uuid,
                    me.entity_id,
                    &mut state.inv,
                    ticks,
                    speed,
                    sess.login.spawn.game_mode == 1,
                    &mut use_state.recent,
                );
            }
        }
        if stop_spear {
            sess.spear_use = None;
        }
        // Предмет щита сменился или игрок умер — `stopUsingItem`.
        if let Some((slot, item, _)) = state.vitals.block_use
            && (state.vitals.dead || state.inv.slots[slot].is_none_or(|s| s.item != item))
        {
            state.vitals.stop_blocking();
        }
        let (spent, omen) =
            self.player_omens(uuid, sess.login.spawn.game_mode == 3, &state.vitals.effects);
        if let Some(id) = spent {
            self.push_control(
                uuid,
                Control::ClearEffect {
                    id: Some(id),
                    command: false,
                },
            );
        }
        if let Some(effect) = omen {
            self.push_control(
                uuid,
                Control::Effect {
                    effect,
                    force: false,
                    command: false,
                },
            );
        }
        let mut pulsed = state.vitals.tick_effects(self.effect_kinds());
        self.player_effect_tick(uuid, &state.vitals.effects, &mut pulsed);
        let effects_changed = !pulsed.expired.is_empty();
        let mut motion = 0u8;
        for e in pulsed.expired {
            let name = self.effect_name(e.id).unwrap_or_default();
            if self
                .potion_cancelled(uuid, "EXPIRATION", "REMOVED", name, None, Some(&e))
                .await
            {
                state.vitals.effects.push(e);
            } else {
                conn.send(&chunkwake_protocol::inventory::remove_mob_effect(
                    ids.remove_mob_effect,
                    me.entity_id,
                    e.id,
                ))
                .await?;
                motion |= self.motion_mask(e.id);
            }
        }
        self.sync_motion(conn, uuid, me.entity_id, &state.vitals, motion)
            .await?;
        if effects_changed {
            self.sync_effect_particles(conn, me, &state.vitals).await?;
        }
        if !state.vitals.dead {
            if pulsed.heal > 0.0 {
                let heal = self.regain_event(uuid, pulsed.heal, "MAGIC_REGEN");
                state.vitals.heal(heal);
                self.send_health(conn, &state.vitals).await?;
            }
            if pulsed.exhaustion > 0.0 {
                self.exhaust(uuid, &mut state.vitals, pulsed.exhaustion, "HUNGER_EFFECT");
            }
            if sess.survival
                && pulsed.poison
                && let Some(d) = survival::poison_hit(state.vitals.health)
            {
                self.hurt(
                    conn,
                    me,
                    &mut state.vitals,
                    &mut state.inv,
                    &mut state.xp,
                    d,
                    Cause::Poison,
                )
                .await?;
            }
            if sess.survival && pulsed.wither && !state.vitals.dead {
                self.hurt(
                    conn,
                    me,
                    &mut state.vitals,
                    &mut state.inv,
                    &mut state.xp,
                    1.0,
                    Cause::Wither,
                )
                .await?;
            }
        }
        self.refresh_glide(
            conn,
            me,
            state,
            sess.sneaking,
            sess.flying,
            &mut sess.gliding,
        )
        .await?;
        // `updateFallFlying`: раз в 20 тиков полёта элитры теряют
        // единицу прочности (`hurtAndBreak`, с Прочностью — по шансу).
        if sess.gliding {
            sess.fall_fly_ticks += 1;
            if sess.survival
                && sess.fall_fly_ticks.is_multiple_of(20)
                && let Some(mut chest) = state.inv.slots[survival::CHEST]
            {
                let before = chest.damage;
                let broke = self.wear_player(uuid, &mut chest, 1);
                if broke {
                    self.award_stat(uuid, "minecraft:broken", self.item_name(chest.item), 1);
                }
                if chest.damage != before {
                    state.inv.slots[survival::CHEST] = Some(chest);
                    self.send_slots(conn, &mut state.inv, &[survival::CHEST])
                        .await?;
                }
            }
        } else {
            sess.fall_fly_ticks = 0;
        }
        Ok(())
    }

    /// `FoodData.tick`: голод и лечение.
    pub(super) async fn tick_food(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        if !sess.survival {
            return Ok(());
        }
        let health_before = state.vitals.health;
        let food_before = state.vitals.food;
        let mut t = state.vitals.tick(
            Difficulty::from_id(self.survival.difficulty.load(Ordering::Relaxed)),
            self.vars.flag("natural_health_regeneration"),
        );
        // `FoodData.tick` в Paper: голод от истощения — `FoodLevelChangeEvent`.
        if state.vitals.food < food_before {
            let level = self.food_event(uuid, state.vitals.food, None).await;
            let level = level.unwrap_or(food_before).clamp(0, survival::MAX_FOOD);
            if level != state.vitals.food {
                state.vitals.food = level;
                t.changed = true;
            }
        }
        self.regained(uuid, health_before, &mut state.vitals, "SATIATED");
        if let Some(d) = t.starve {
            self.hurt(
                conn,
                me,
                &mut state.vitals,
                &mut state.inv,
                &mut state.xp,
                d,
                Cause::Starve,
            )
            .await?;
        } else if t.changed {
            self.send_health(conn, &state.vitals).await?;
        }
        Ok(())
    }
}
