//! Удар и действия с блоком.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Взмах рукой.
    pub(super) fn on_punch(
        &self,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Handled {
        let uuid = me.entry.uuid;
        if self.veto(Event::PlayerArmSwing, uuid, || "HAND".into()) {
            state.vitals.reset_attack();
            return Ok(Flow::Done);
        }
        let held = state.inv.slots[state.inv.held_slot()];
        self.punch(me.entity_id, uuid, held, &state.vitals, &mut sess.swing);
        // `handlePunch`: каждый взмах сбрасывает заряд удара.
        state.vitals.reset_attack();
        Ok(Flow::Done)
    }

    /// Удар по сущности.
    pub(super) async fn on_attack(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let target = self.struck_entity(r.var_int()?);
        if self.event_listens(Event::UseUnknownEntity) && self.event_entity(target) == "-" {
            self.notify_event(Event::UseUnknownEntity, uuid, || {
                format!("{target} 1 HAND -")
            });
            return Ok(Flow::Done);
        }
        if !state.vitals.dead
            && !(self.event_listens(Event::PrePlayerAttackEntity)
                && self.veto(Event::PrePlayerAttackEntity, uuid, || {
                    format!("{} 1", self.event_entity(target))
                }))
        {
            let how = AttackPose {
                mode: sess.login.spawn.game_mode,
                riding: sess.in_boat || sess.in_cart,
                gliding: sess.gliding,
                sneaking: sess.sneaking,
                burning: sess.burning_visual,
                far: false,
            };
            self.player_attacks(conn, me, state, target, how).await?;
        }
        Ok(Flow::Done)
    }

    /// `handlePlayerAction`: ломка, выброс, смена рук, отпускание предмета.
    pub(super) async fn on_player_action(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let a = play::read_player_action(r)?;
        if state.vitals.dead || a.face > 5 {
            return Ok(Flow::Done);
        }
        match a.action {
            play::START_DESTROY_BLOCK | play::ABORT_DESTROY_BLOCK | play::STOP_DESTROY_BLOCK => {
                // `handlePlayerAction` проверяет досягаемость до
                // `PlayerInteractEvent` и звука блока: иначе
                // клиент дёргал колокол и события с другого
                // конца загруженного мира.
                let mode = sess.login.spawn.game_mode;
                // `isWithinBlockInteractionRange(pos, 1.0)`.
                let reach = self.block_interaction_range(uuid) + 1.0;
                let in_reach = self
                    .player_at(uuid)
                    .is_some_and(|(p, _, _)| block_reach(eye_of(p), a.pos, reach));
                let block = self.block(a.pos).unwrap_or(AIR);
                let held = state.inv.held();
                if a.action == play::START_DESTROY_BLOCK && in_reach {
                    let face = FACES.get(a.face as usize).copied().unwrap_or("UP");
                    if self
                        .cancelled(Event::Interact, uuid, || {
                            format!(
                                "LEFT_CLICK_BLOCK {} {} {} {face} HAND",
                                a.pos[0], a.pos[1], a.pos[2]
                            )
                        })
                        .await
                    {
                        conn.send(&play::block_update(ids.block_update, a.pos, block as i32))
                            .await?;
                        conn.send(&play::block_changed_ack(ids.block_changed_ack, a.sequence))
                            .await?;
                        return Ok(Flow::Done);
                    }
                }
                // `handleBlockBreakAction`: креатив ломает сразу, наблюдатель
                // не ломает, приключение — только с `can_break`, выживание — по прогрессу.
                let mut resync = false;
                let protected = self.spawn_blocked(uuid, a.pos);
                if (!in_reach || protected) && a.action != play::ABORT_DESTROY_BLOCK {
                    resync = true;
                } else {
                    match a.action {
                        play::START_DESTROY_BLOCK if mode == 1 => {
                            if self.creative_can_break(held) {
                                self.break_block(conn, uuid, a.pos, None).await?;
                            } else {
                                resync = true;
                            }
                        }
                        _ if mode == 3 || (mode == 2 && !self.adventure_can_break(held, a.pos)) => {
                            resync = a.action != play::ABORT_DESTROY_BLOCK
                        }
                        play::START_DESTROY_BLOCK => {
                            // `RedStoneOreBlock.attack`: удар зажигает руду.
                            self.touch_redstone_ore(a.pos);
                            let block = self.block(a.pos).unwrap_or(AIR);
                            let mut p = self.destroy_progress(
                                uuid,
                                block,
                                &state.inv.slots,
                                state.inv.held_slot(),
                                &state.vitals,
                            );
                            // `BlockDamageEvent`: отмена — блок не копается, `setInstaBreak` ломает сразу.
                            if block != AIR && self.wants(Event::BlockDamage) {
                                let face = FACES.get(a.face as usize).copied().unwrap_or("UP");
                                let reply = self
                                    .plugin_event(Event::BlockDamage, uuid, || {
                                        format!(
                                            "{} {face} {}",
                                            world_events::xyz(a.pos),
                                            u8::from(p >= 1.0)
                                        )
                                    })
                                    .await;
                                match reply.as_deref() {
                                    Some("c") => {
                                        conn.send(&play::block_update(
                                            ids.block_update,
                                            a.pos,
                                            block as i32,
                                        ))
                                        .await?;
                                        conn.send(&play::block_changed_ack(
                                            ids.block_changed_ack,
                                            a.sequence,
                                        ))
                                        .await?;
                                        return Ok(Flow::Done);
                                    }
                                    Some("i") => p = 1.0,
                                    _ => {}
                                }
                            }
                            // `BlockState.attack`: в творческом и там, где ломать
                            // нельзя, до него не доходит.
                            // `NoteBlock.attack`: удар играет ноту, не меняя её;
                            // сломанный этим же ударом блок сыграть не успевает
                            // (`blockEvent` разбирают в конце тика).
                            if crate::redstone::is_note_block(self.state_name(block)) {
                                if p < 1.0 {
                                    self.play_note(a.pos);
                                }
                                self.award_stat(
                                    uuid,
                                    "minecraft:custom",
                                    "minecraft:play_noteblock",
                                    1,
                                );
                            }
                            // `DragonEggBlock.attack`: удар тоже переносит яйцо.
                            if self.state_name(block) == "minecraft:dragon_egg" {
                                self.teleport_egg(a.pos, block);
                            }
                            if block != AIR && p >= 1.0 {
                                self.mine(conn, uuid, a.pos, block, state).await?;
                            } else {
                                // Начатая ломка другого блока: клиенту — его настоящее состояние.
                                if let Some((old, _)) =
                                    sess.digging.filter(|(old, _)| *old != a.pos)
                                {
                                    let s = self.block(old).unwrap_or(AIR);
                                    conn.send(&play::block_update(ids.block_update, old, s as i32))
                                        .await?;
                                }
                                sess.digging = Some((a.pos, sess.game_ticks));
                                sess.dig_face = a.face;
                            }
                        }
                        play::STOP_DESTROY_BLOCK => match sess.digging {
                            Some((pos, start)) if pos == a.pos && block != AIR => {
                                let p = self.destroy_progress(
                                    uuid,
                                    block,
                                    &state.inv.slots,
                                    state.inv.held_slot(),
                                    &state.vitals,
                                );
                                if p * (sess.game_ticks - start + 1) as f32 >= 0.7 {
                                    sess.digging = None;
                                    self.mine(conn, uuid, a.pos, block, state).await?;
                                } else if sess.delayed.is_none() {
                                    // Клиент быстрее сервера: доломаем, когда хватит прогресса.
                                    sess.digging = None;
                                    sess.delayed = Some((pos, start));
                                }
                            }
                            Some(_) => resync = true,
                            None => {}
                        },
                        _ => {
                            if sess.digging.is_some_and(|(pos, _)| pos != a.pos) {
                                resync = true;
                            }
                            if let Some((pos, _)) = sess.digging.take() {
                                self.notify_event(Event::BlockDamageAbort, uuid, || {
                                    world_events::xyz(pos)
                                });
                            }
                        }
                    }
                }
                if resync {
                    let s = self.block(a.pos).unwrap_or(AIR);
                    conn.send(&play::block_update(ids.block_update, a.pos, s as i32))
                        .await?;
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, a.sequence))
                    .await?;
            }
            play::STAB if !state.vitals.dead => {
                // `handlePlayerAction` STAB: `PiercingWeapon.attack`.
                // Сам удар не зависит от заряда атаки, но взмах
                // (`swingAndResetAttackStrength`) сбрасывает его.
                if sess.login.spawn.game_mode != 3 {
                    let slot = state.inv.held_slot();
                    let hit = self.piercing_attack(
                        uuid,
                        &mut state.inv,
                        &mut state.vitals,
                        sess.login.spawn.game_mode == 1,
                    );
                    if hit {
                        self.send_slots(conn, &mut state.inv, &[slot]).await?;
                    }
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, a.sequence))
                    .await?;
            }
            play::DROP_ALL_ITEMS | play::DROP_ITEM if !state.vitals.dead => {
                let held = state.inv.held_slot();
                let all = a.action == play::DROP_ALL_ITEMS;
                if let (Some(s), Some((feet, yaw, pitch))) =
                    (state.inv.slots[held], self.player_at(uuid))
                {
                    let n = if all { s.count } else { 1 };
                    let name = self.item_name(s.item);
                    if !self
                        .cancelled(Event::Drop, uuid, || format!("{name} {n}"))
                        .await
                    {
                        state.inv.slots[held] = (s.count > n).then_some(Stack {
                            count: s.count - n,
                            ..s
                        });
                        self.throw(uuid, feet, yaw, pitch, Stack { count: n, ..s });
                        // `ServerPlayer.drop`: выброс сбрасывает заряд удара.
                        state.vitals.reset_attack();
                        sess.eating = None;
                        sess.drinking = None;
                        sess.bundle_use = None;
                    }
                }
                self.send_slots(conn, &mut state.inv, &[held]).await?;
            }
            play::RELEASE_USE_ITEM | play::CANCEL_USE_ITEM => {
                // `ServerPlayer.cancelUsingItem`: предмет опущен без
                // `releaseUsing` — лук не стреляет, трезубец не летит.
                let release = a.action == play::RELEASE_USE_ITEM;
                let used = sess
                    .drawing
                    .map(|(slot, _)| slot)
                    .or_else(|| sess.trident_use.map(|(slot, ..)| slot))
                    .or_else(|| sess.eating.map(|(slot, ..)| slot))
                    .or_else(|| sess.drinking.map(|(slot, ..)| slot))
                    .or_else(|| sess.spear_use.as_ref().map(|s| s.slot))
                    .or(sess.spyglass);
                if let Some(slot) = used {
                    let stack = state.inv.slots[slot];
                    let ticks = sess.watch.use_ticks;
                    self.notify_event(Event::PlayerStopUsingItem, uuid, || {
                        format!("{ticks}\n{}", self.slot_line(stack))
                    });
                }
                sess.spyglass = None;
                sess.brush_use = None;
                if let Some((slot, start)) = sess.drawing.take()
                    && release
                {
                    self.release_draw(
                        conn,
                        uuid,
                        me.entity_id,
                        &mut state.inv,
                        slot,
                        start,
                        sess.game_ticks,
                        sess.login.spawn.game_mode,
                    )
                    .await?;
                }
                if let Some((slot, item, _extra, start)) = sess.trident_use.take()
                    && release
                    && sess.game_ticks.saturating_sub(start) >= 10
                    && state.inv.slots[slot].is_some_and(|s| s.item == item)
                    && let Some(updated) = self.throw_trident(
                        uuid,
                        state.inv.slots[slot].unwrap(),
                        sess.login.spawn.game_mode == 1,
                    )
                {
                    // `startAutoSpinAttack(20, …)`: рывок Тягуна.
                    if state.inv.slots[slot].is_some_and(|s| {
                        chunkwake_protocol::components::stack_level(s.extra, "minecraft:riptide")
                            > 0
                    }) {
                        state.vitals.spin = 20;
                    }
                    state.inv.slots[slot] = updated;
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                    state.vitals.reset_attack();
                }
                if sess.spear_use.take().is_some() | state.vitals.stop_blocking() {
                    self.hub.send(
                        None,
                        play::entity_meta(
                            ids.set_entity_data,
                            me.entity_id,
                            &[(8, play::Meta::Byte(0))],
                        ),
                    );
                }
                sess.eating = None;
                sess.drinking = None;
                sess.bundle_use = None;
            }
            // `handlePlayerAction`: не у наблюдателя; `PlayerSwapHandItemsEvent`
            // (плагин меняет обе руки или отменяет), затем `stopUsingItem` —
            // иначе можно было доесть/дострелять уже другим предметом.
            play::SWAP_ITEM_WITH_OFFHAND if sess.login.spawn.game_mode != 3 => {
                let held = state.inv.held_slot();
                let (main, off) = (state.inv.slots[survival::OFFHAND], state.inv.slots[held]);
                if let Some((main, off)) = self.swap_hands_event(uuid, main, off).await {
                    state.inv.slots[held] = main;
                    state.inv.slots[survival::OFFHAND] = off;
                    let using = sess.eating.take().is_some()
                        | sess.drinking.take().is_some()
                        | sess.drawing.take().is_some()
                        | sess.trident_use.take().is_some()
                        | sess.spear_use.take().is_some()
                        | sess.bundle_use.take().is_some()
                        | state.vitals.stop_blocking();
                    sess.spyglass = None;
                    sess.brush_use = None;
                    if using {
                        self.hub.send(
                            None,
                            play::entity_meta(
                                ids.set_entity_data,
                                me.entity_id,
                                &[(8, play::Meta::Byte(0))],
                            ),
                        );
                    }
                }
                self.send_slots(conn, &mut state.inv, &[held, survival::OFFHAND])
                    .await?;
            }
            _ => {}
        }
        Ok(Flow::Done)
    }
}
