//! Использование предмета в воздухе.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `ServerGamePacketListenerImpl.handleUseItem`.
    pub(super) async fn on_use_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let hand = r.var_int()?;
        let sequence = r.var_int()?;
        if !(0..=1).contains(&hand) {
            return Ok(Flow::Done);
        }
        // `handleUseItem`: взгляд из пакета (`absSnapRotationTo`),
        // луч бутылки и ведра идёт уже по нему.
        if let (Ok(yaw), Ok(pitch)) = (r.f32(), r.f32())
            && yaw.is_finite()
            && pitch.is_finite()
            && let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid)
        {
            p.yaw = yaw;
            p.pitch = pitch.clamp(-90.0, 90.0);
        }
        let hand_name = if hand == 0 { "HAND" } else { "OFF_HAND" };
        if !state.vitals.dead
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
        {
            let name = self.item_name(held.item).to_owned();
            self.award_stat(uuid, "minecraft:used", &name, 1);
        }
        if !state.vitals.dead
            && self
                .cancelled(Event::Interact, uuid, || {
                    format!("RIGHT_CLICK_AIR ~ ~ ~ SELF {hand_name}")
                })
                .await
        {
            sess.eating = None;
            sess.drinking = None;
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        match self
            .use_held_item(conn, me, state, sess, hand, sequence)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_book(conn, me, state, sess, hand, sequence).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_bottle(conn, me, state, sess, hand, sequence)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_thrown_item(conn, me, state, sess, hand, sequence)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_ranged_item(conn, me, state, sess, hand, sequence)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        self.use_consumable(conn, me, state, sess, hand, sequence)
            .await
    }

    /// Предметы, которые держат: копьё, удочка, трезубец, труба, щит.
    pub(super) async fn use_held_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        hand: i32,
        sequence: i32,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `Item.use` для `KINETIC_WEAPON`: начать удержание и
        // проиграть `minecraft:item.spear.use`.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && let Some(kinetic) = self
                .survival
                .items
                .get(held.item as usize)
                .and_then(|i| i.kinetic)
        {
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            if sess.spear_use.is_none()
                && let Some((feet, _, _)) = self.player_at(uuid)
            {
                sess.spear_use = Some(SpearUse {
                    slot,
                    item: held.item,
                    started: Instant::now(),
                    last_pos: feet,
                    recent: HashMap::new(),
                });
                if let Some(s) = kinetic.sound {
                    self.play_sound(None, s, crate::sounds::PLAYERS, feet, 1.0, 1.0);
                }
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `FishingRodItem.use`: заброс или вытаскивание.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:fishing_rod"
        {
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            state.inv.slots[slot] = self.fishing_use(
                uuid,
                held,
                sess.login.spawn.game_mode == 1,
                slot == survival::OFFHAND,
            );
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `TridentItem.use`: копить заряд броска, не начиная щит/еду.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:trident"
        {
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            sess.trident_use
                .get_or_insert((slot, held.item, held.extra, sess.game_ticks));
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `SpyglassItem.use`: подзорная труба (`using_item`).
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:spyglass"
        {
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            sess.spyglass = Some(slot);
            sess.horn_ends = None;
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `InstrumentItem.use`: рог слышно на `range` блоков, сам игрок
        // проигрывает его у себя.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(mut held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:goat_horn"
        {
            // `ServerPlayerGameMode.useItem`: пока рог остывает, клик пуст.
            if !self.item_use_blocked(uuid, held.item, held.extra)
                && let Some(horn) = self.horn_of(held)
                && let Some((feet, _, _)) = self.player_at(uuid)
            {
                sess.eating = None;
                sess.drinking = None;
                sess.drawing = None;
                sess.spyglass = Some(slot);
                sess.horn_ends = Some(sess.game_ticks + u64::from(horn.ticks.max(1)));
                self.blow_horn(uuid, me.entity_id, feet, &horn);
                if horn.wear > 0 {
                    let broke = self.wear_player(uuid, &mut held, horn.wear);
                    state.inv.slots[slot] = (!broke).then_some(held);
                    if broke {
                        self.break_in_hand(me.entity_id, hand != 0);
                    }
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.arm_cooldown(conn, uuid, held, horn.ticks as i32)
                    .await?;
                self.award_stat(uuid, "minecraft:used", "minecraft:goat_horn", 1);
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `Item.use` для `BLOCKS_ATTACKS`: поднять щит.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !state.vitals.blocking_disabled()
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self
                .survival
                .items
                .get(held.item as usize)
                .is_some_and(|i| i.blocks.is_some())
        {
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            if state.vitals.block_use.is_none() {
                state.vitals.start_blocking(slot, held.item);
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Книги.
    pub(super) async fn use_book(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        hand: i32,
        sequence: i32,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self
                .use_bucket(conn, uuid, &mut state.inv, hand, sess.survival)
                .await?
        {
            self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        } // `WrittenBookItem.use` → `openItemGui`: разрешить страницы
        // (`broadcastChanges`) и `open_book` клиенту.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == books::WRITTEN_BOOK
        {
            let (open, changed) = self.open_written_book(uuid, &me.entry.name, held);
            if let Some(s) = changed {
                state.inv.slots[slot] = Some(s);
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
            }
            if open {
                conn.send(&play::open_book(ids.open_book, hand)).await?;
            }
            self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Бутылка: дыхание дракона и вода.
    pub(super) async fn use_bottle(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        hand: i32,
        sequence: i32,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `BottleItem.use`: пустая бутылка из воды — бутылка воды
        // (`ItemUtils.createFilledResult`).
        // `BottleItem.use`: сначала флакон забирает дыхание
        // дракона из `AreaEffectCloud` с owner-драконом.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:glass_bottle"
            && self.bottle_dragon_breath(uuid)
            && let Some(breath) = self.item_id("minecraft:dragon_breath")
        {
            let (feet, _, _) = self.player_at(uuid).unwrap_or((me.pos, 0.0, 0.0));
            self.play_sound(
                None,
                "minecraft:item.bottle.fill_dragonbreath",
                crate::sounds::NEUTRAL,
                feet,
                1.0,
                1.0,
            );
            self.emit_vibration_from(feet, "minecraft:fluid_pickup", uuid);
            self.award_stat(uuid, "minecraft:used", "minecraft:glass_bottle", 1);
            let no_equipment = |_: &str| None;
            self.advancement_player_interacted_with_entity(
                uuid,
                "minecraft:area_effect_cloud",
                false,
                Some("minecraft:glass_bottle"),
                &state.inv.slots,
                state.inv.selected,
                &no_equipment,
            );
            let free = survival::Inventory::storage_order().find(|&i| state.inv.slots[i].is_none());
            if sess.login.spawn.game_mode == 1 {
                if !state
                    .inv
                    .slots
                    .iter()
                    .any(|s| s.is_some_and(|s| s.item == breath))
                    && let Some(i) = free
                {
                    state.inv.slots[i] = Some(Stack::new(breath, 1));
                }
            } else if held.count == 1 {
                state.inv.slots[slot] = Some(Stack::new(breath, 1));
            } else {
                state.inv.slots[slot] = Some(Stack {
                    count: held.count - 1,
                    ..held
                });
                if let Some(i) = free {
                    state.inv.slots[i] = Some(Stack::new(breath, 1));
                } else {
                    let (_, yaw, pitch) = self.player_at(uuid).unwrap_or((feet, 0.0, 0.0));
                    let vel = items::throw_velocity(yaw, pitch, rand::random());
                    self.drop_item(
                        items::throw_origin(feet),
                        vel,
                        Stack::new(breath, 1),
                        items::THROW_DELAY,
                    );
                }
            }
            self.send_inventory(conn, &mut state.inv).await?;
            self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:glass_bottle"
            && self.bottle_from_water(uuid, self.block_interaction_range(uuid) + 1.0)
            && let Some(water) = self.water_bottle()
        {
            // Бутылка воды не складывается: в свободный слот, иначе наземь.
            let free = survival::Inventory::storage_order().find(|&i| state.inv.slots[i].is_none());
            if sess.login.spawn.game_mode == 1 {
                if !state.inv.slots.contains(&Some(water))
                    && let Some(i) = free
                {
                    state.inv.slots[i] = Some(water);
                }
            } else if held.count == 1 {
                state.inv.slots[slot] = Some(water);
            } else {
                state.inv.slots[slot] = Some(Stack {
                    count: held.count - 1,
                    ..held
                });
                if let Some(i) = free {
                    state.inv.slots[i] = Some(water);
                } else {
                    let (feet, yaw, pitch) = self.player_at(uuid).unwrap_or((me.pos, 0.0, 0.0));
                    let vel = items::throw_velocity(yaw, pitch, rand::random());
                    self.drop_item(items::throw_origin(feet), vel, water, items::THROW_DELAY);
                }
            }
            // `ServerPlayerGameMode.useItem`: предмет в руке сменился -
            // `inventoryMenu.sendAllDataToRemote`.
            self.send_inventory(conn, &mut state.inv).await?;
            self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Предметы с собственным действием: удочка с грибом, броски, рога, карты.
    pub(super) async fn use_thrown_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        hand: i32,
        sequence: i32,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(stack) = state.inv.slots[slot]
        {
            let item = self.item_name(stack.item);
            // Пока группа остывает, правый клик ничего не делает.
            if self.item_use_blocked(uuid, stack.item, stack.extra) {
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            // `FoodOnAStickItem.use`: рывок свиньи или страйдера и износ,
            // при поломке — удочка.
            if let Some((steed, wear)) = crate::mobs::food_on_a_stick(item)
                && self.steer_boost(uuid, steed)
            {
                sess.eating = None;
                sess.drinking = None;
                sess.drawing = None;
                if sess.login.spawn.game_mode != 1 {
                    let mut worn = stack;
                    let broken = self.wear_player(uuid, &mut worn, wear);
                    state.inv.slots[slot] = if broken {
                        self.item_id("minecraft:fishing_rod")
                            .map(|id| Stack::new(id, 1))
                    } else {
                        Some(worn)
                    };
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            if item == "minecraft:ender_eye" {
                // Взгляд на рамку портала — это `useOn`, не бросок.
                let at_frame = self
                    .looked_block(uuid, 4.5)
                    .and_then(|p| self.block(p))
                    .is_some_and(|s| self.state_name(s) == "minecraft:end_portal_frame");
                if !at_frame && self.throw_ender_eye(uuid, stack) && sess.login.spawn.game_mode != 1
                {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                if !at_frame {
                    self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            if boats::is_boat_item(item) {
                let placed = self.place_boat(uuid, stack);
                if placed && sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                if placed {
                    self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            if item == "minecraft:map" {
                self.use_empty_map(
                    conn,
                    uuid,
                    &mut state.inv,
                    slot,
                    sess.login.spawn.game_mode == 1,
                )
                .await?;
                self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            // `FireworkRocketItem.use`: только в полёте на элитрах.
            if item == "minecraft:firework_rocket" && sess.gliding {
                let rocket = self.boost_rocket(uuid, stack);
                let mut consume = true;
                if let Some(rocket) = rocket
                    && self.event_listens(Event::PlayerElytraBoost)
                {
                    let which = if hand == 0 { "HAND" } else { "OFF_HAND" };
                    let token = self.event_entity(rocket);
                    match self
                        .sync_player_event(Event::PlayerElytraBoost, uuid, || {
                            format!("{which} {token}\n{}", self.slot_line(Some(stack)))
                        })
                        .as_deref()
                    {
                        Some("c") => {
                            self.sim().arrows.lock().unwrap().remove(&rocket);
                            self.remove_entity(rocket);
                            self.send_slots(conn, &mut state.inv, &[slot]).await?;
                            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                                .await?;
                            return Ok(Flow::Done);
                        }
                        Some("k") => {
                            consume = false;
                            self.send_slots(conn, &mut state.inv, &[slot]).await?;
                        }
                        _ => {}
                    }
                }
                if consume && sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            let thrown = match item {
                "minecraft:snowball" => Some((
                    self.survival.snowball_entity_type,
                    crate::arrows::ThrownKind::Snowball,
                    "minecraft:entity.snowball.throw",
                )),
                "minecraft:ice_ball" => Some((
                    self.ice_ball_type(),
                    crate::arrows::ThrownKind::IceBall,
                    "minecraft:entity.ice_ball.throw",
                )),
                "minecraft:egg" | "minecraft:blue_egg" | "minecraft:brown_egg" => Some((
                    self.survival.egg_entity_type,
                    crate::arrows::ThrownKind::Egg,
                    "minecraft:entity.egg.throw",
                )),
                "minecraft:ender_pearl" => Some((
                    self.survival.pearl_entity_type,
                    crate::arrows::ThrownKind::Pearl,
                    "minecraft:entity.ender_pearl.throw",
                )),
                "minecraft:splash_potion" => Some((
                    self.survival.potion_entity_type,
                    crate::arrows::ThrownKind::Potion,
                    "minecraft:entity.splash_potion.throw",
                )),
                "minecraft:lingering_potion" => Some((
                    self.survival.lingering_entity_type,
                    crate::arrows::ThrownKind::Lingering,
                    "minecraft:entity.lingering_potion.throw",
                )),
                "minecraft:experience_bottle" => self
                    .survival
                    .entity_types
                    .get("minecraft:experience_bottle")
                    .copied()
                    .map(|ty| {
                        (
                            ty,
                            crate::arrows::ThrownKind::Experience,
                            "minecraft:entity.experience_bottle.throw",
                        )
                    }),
                "minecraft:wind_charge" => self
                    .survival
                    .entity_types
                    .get("minecraft:wind_charge")
                    .copied()
                    .map(|ty| {
                        (
                            ty,
                            crate::arrows::ThrownKind::WindCharge,
                            "minecraft:entity.wind_charge.throw",
                        )
                    }),
                _ => None,
            };
            if let Some((ty, kind, sound)) = thrown
                && let Some((feet, yaw, pitch)) = self.player_at(uuid)
            {
                let mut origin = eye_of(feet);
                // `WindChargeItem.use`: заряд летит от самых глаз.
                if kind != crate::arrows::ThrownKind::WindCharge {
                    origin[1] -= f64::from(0.1f32);
                }
                // Бутылочка опыта и зелья летят вверх на 20° и слабее.
                let (speed, offset) = match kind {
                    crate::arrows::ThrownKind::Experience => (0.7, -20.0),
                    crate::arrows::ThrownKind::Potion | crate::arrows::ThrownKind::Lingering => {
                        (0.5, -20.0)
                    }
                    _ => (1.5, 0.0),
                };
                let mut vel = crate::arrows::shoot(
                    crate::arrows::aim_lifted(yaw as f64, pitch as f64, offset),
                    speed,
                    1.0,
                    rand::random(),
                );
                self.add_shooter_motion(uuid, &mut vel);
                let mut shot = crate::arrows::Arrow::flight(origin, vel, true);
                shot.thrown_kind = Some(kind);
                self.set_shot_item(&mut shot, stack);
                shot.owner = Some(uuid);
                shot.left_owner = false;
                // `ProjectileLaunchEvent`: отмена — ни снаряда, ни траты предмета.
                let id = self.hold_shot(shot);
                let spend = self.launch_event(uuid, id, stack);
                if spend.is_none() || !self.release_shot(id, ty) {
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                    conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                        .await?;
                    return Ok(Flow::Done);
                }
                // Источник звука у каждого предмета свой.
                let source = match kind {
                    crate::arrows::ThrownKind::Egg
                    | crate::arrows::ThrownKind::IceBall
                    | crate::arrows::ThrownKind::Potion => crate::sounds::PLAYERS,
                    _ => crate::sounds::NEUTRAL,
                };
                let throw = crate::sounds::pitch_throw();
                self.play_sound(None, sound, source, feet, 0.5, throw);
                if sess.login.spawn.game_mode != 1 && spend == Some(true) {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.arm_item_cooldown(conn, uuid, stack.item, stack.extra)
                    .await?;
                self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Лук, арбалет, книга знаний, мешок.
    pub(super) async fn use_ranged_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        hand: i32,
        sequence: i32,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        match self
            .use_ranged(
                conn,
                uuid,
                me.entity_id,
                &mut state.inv,
                hand,
                sess.login.spawn.game_mode,
            )
            .await?
        {
            RangedUse::Draw(slot) => {
                sess.eating = None;
                sess.drinking = None;
                sess.drawing = Some((slot, sess.game_ticks));
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            RangedUse::Done => {
                sess.eating = None;
                sess.drinking = None;
                sess.drawing = None;
                conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            RangedUse::Ignore => {}
        }
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:knowledge_book"
        {
            // `KnowledgeBookItem.use`: сначала `consume`, потом
            // разбор списка. Пустой или битый список рецептов
            // не открывает, но книга уже потрачена.
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            sess.bundle_use = None;
            let recipes = chunkwake_protocol::components::get(held.extra)
                .recipes
                .clone();
            if sess.login.spawn.game_mode != 1 {
                state.inv.slots[slot] = (held.count > 1).then_some(Stack {
                    count: held.count - 1,
                    ..held
                });
            }
            if !self.grant_knowledge_book(uuid, &recipes) && !recipes.is_empty() {
                tracing::warn!("Invalid recipe: {}", recipes.join(", "));
            }
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
            && let Some(held) = state.inv.slots[slot]
            && self.bundle_item(held.item)
        {
            sess.eating = None;
            sess.drinking = None;
            sess.drawing = None;
            sess.bundle_use = Some(bundles::Hold {
                slot,
                item: held.item,
                remaining: bundles::USE_TICKS,
                main_hand: hand == 0,
            });
            if let Some(hold) = sess.bundle_use.as_mut() {
                self.bundle_tick(conn, uuid, &mut state.inv, hold, false)
                    .await?;
            }
            if sess.bundle_use.is_some_and(|hold| hold.remaining <= 0) {
                sess.bundle_use = None;
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
                .await?;
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Еда, питьё и надевание из руки.
    pub(super) async fn use_consumable(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        hand: i32,
        sequence: i32,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `Player.canEat`: в креативе есть можно всегда, даже сытому.
        let mode = sess.login.spawn.game_mode;
        let food_slot =
            Self::hand_index(&state.inv, hand).filter(|_| mode != 3 && !state.vitals.dead);
        let held = food_slot.and_then(|i| state.inv.slots[i]);
        let food = held
            .and_then(|s| {
                effective_food(
                    self.survival
                        .items
                        .get(s.item as usize)
                        .and_then(|i| i.food),
                    s.extra,
                )
            })
            .filter(|f| mode == 1 || f.can_always_eat || state.vitals.food < survival::MAX_FOOD);
        let raw_food = held.and_then(|s| {
            effective_food(
                self.survival
                    .items
                    .get(s.item as usize)
                    .and_then(|i| i.food),
                s.extra,
            )
        });
        if let (Some(slot), Some(stack), Some(f)) = (food_slot, held, food) {
            sess.drinking = None;
            sess.eating = Some((
                slot,
                stack.item,
                stack.extra,
                f,
                Instant::now() + Duration::from_secs_f32(f.seconds),
            ));
        } else if let Some((slot, item, extra, seconds)) = self.drink_use(
            &state.inv,
            hand,
            state.vitals.dead,
            sess.login.spawn.game_mode,
        ) {
            sess.eating = None;
            sess.drinking = Some((
                slot,
                item,
                extra,
                Instant::now() + Duration::from_secs_f32(seconds),
            ));
        } else if raw_food.is_some() {
            // Еда есть, но съесть нельзя: `Consumable.startConsuming` — FAIL.
            sess.eating = None;
        } else if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, hand)
        {
            sess.eating = None;
            sess.drinking = None;
            let mainhand = state.inv.held_slot();
            match self.equip_from_hand(
                me.entry.uuid,
                &mut state.inv,
                slot,
                mainhand,
                sess.login.spawn.game_mode == 1,
            ) {
                EquipAttempt::Pass => {}
                EquipAttempt::Fail => {}
                EquipAttempt::Cancelled(slots) => {
                    self.send_slots(conn, &mut state.inv, &slots).await?;
                }
                EquipAttempt::Done {
                    sound,
                    network,
                    dest,
                    slots,
                    full,
                    dropped,
                } => {
                    sess.drawing = None;
                    if let Some(stack) = dropped
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, stack);
                    }
                    if let (Some(sound), Some((feet, _, _))) = (sound, self.player_at(uuid)) {
                        self.play_sound(None, &sound, crate::sounds::PLAYERS, feet, 1.0, 1.0);
                    }
                    self.hub.send(
                        Some(uuid),
                        play::set_equipment(
                            ids.set_equipment,
                            me.entity_id,
                            &[(network, state.inv.slots[dest])],
                        ),
                    );
                    self.reset_after_use(me.entity_id, uuid, hand, state, &mut sess.swing);
                    if full {
                        self.send_inventory(conn, &mut state.inv).await?;
                    } else {
                        self.send_slots(conn, &mut state.inv, &slots).await?;
                    }
                }
            }
        } else {
            sess.eating = None;
        }
        conn.send(&play::block_changed_ack(ids.block_changed_ack, sequence))
            .await?;
        Ok(Flow::Done)
    }
}
