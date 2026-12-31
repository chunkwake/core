//! Правый клик по блоку: предмет в руке.

use super::use_on::UseOn;
use super::*;

#[own_unit]
impl PlayPlan {
    /// Предметы, которые ставят сущность: кристалл, поводок, вагонетка, лодка; око и огниво.
    pub(super) async fn use_entity_item_on(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        on: &UseOn,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let u = &on.u;
        let clicked = &on.clicked;
        // `EndCrystalItem.useOn`: кристалл на обсидиан/бедрок.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && matches!(clicked.as_str(), "minecraft:obsidian" | "minecraft:bedrock")
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && self.block([u.pos[0], u.pos[1] + 1, u.pos[2]]) == Some(AIR)
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && self.item_name(held.item) == "minecraft:end_crystal"
            && !self.box_occupied(
                [u.pos[0], u.pos[1] + 1, u.pos[2]].map(f64::from),
                [u.pos[0] + 1, u.pos[1] + 3, u.pos[2] + 1].map(f64::from),
            )
        {
            let above = [u.pos[0], u.pos[1] + 1, u.pos[2]];
            if self.spawn_end_crystal(above).is_some() {
                if sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        // `LeadItem.useOn`: забор — привязать мобов игрока к узлу.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self
                .survival
                .block_tags
                .get("minecraft:fences")
                .is_some_and(|t| t.contains(clicked.as_str()))
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && self.item_name(held.item) == "minecraft:lead"
            && self.leash_to_fence(uuid, me.entity_id, u.pos)
        {
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        if clicked == "minecraft:end_portal_frame"
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && self.item_name(held.item) == "minecraft:ender_eye"
            && self.insert_ender_eye(u.pos)
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(slot);
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `MinecartItem.useOn`: вагонетка на рельс.
        if clicked.ends_with("rail")
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && self.place_minecart(held, u.pos)
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(slot);
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        if clicked == "minecraft:tnt"
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !self.spawn_blocked(uuid, u.pos)
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(mut held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
        {
            let item = self.item_name(held.item);
            if (item == "minecraft:flint_and_steel" || item == "minecraft:fire_charge")
                && self.prime_tnt(
                    u.pos,
                    crate::tnt::FUSE,
                    "PLAYER",
                    Some(uuid.as_u128()),
                    None,
                )
            {
                self.wake_near(u.pos);
                if sess.login.spawn.game_mode != 1 {
                    if item == "minecraft:fire_charge" {
                        state.inv.consume_at(slot);
                    } else if self.wear_player(uuid, &mut held, 1) {
                        self.award_stat(uuid, "minecraft:broken", self.item_name(held.item), 1);
                        state.inv.slots[slot] = None;
                        self.break_in_hand(me.entity_id, u.hand != 0);
                    } else {
                        state.inv.slots[slot] = Some(held);
                    }
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(mut held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && matches!(
                self.item_name(held.item),
                "minecraft:flint_and_steel" | "minecraft:fire_charge"
            )
            && let Some(d) = play::direction_offset(u.face)
        {
            let target = [u.pos[0] + d[0], u.pos[1] + d[1], u.pos[2] + d[2]];
            let lights = self
                .block(u.pos)
                .is_some_and(|s| block_use::can_light(&self.survival.placement, s));
            let place = if lights { u.pos } else { target };
            if !self.spawn_blocked(uuid, place)
                && !self.ignite_cancelled(
                    place,
                    if self.item_name(held.item) == "minecraft:fire_charge" {
                        "FIREBALL"
                    } else {
                        "FLINT_AND_STEEL"
                    },
                    None,
                    Some(uuid),
                )
                && self.ignite_at(place, 0)
            {
                let (sound, source, pitch) = match self.item_name(held.item) {
                    // `FireChargeItem.playSound`.
                    "minecraft:fire_charge" => (
                        "minecraft:item.firecharge.use",
                        crate::sounds::BLOCKS,
                        (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0,
                    ),
                    // `FlintAndSteelItem.playSound`.
                    _ => (
                        "minecraft:item.flintandsteel.use",
                        crate::sounds::PLAYERS,
                        rand::random::<f32>() * 0.4 + 0.8,
                    ),
                };
                let at = place.map(|c| f64::from(c) + 0.5);
                self.play_sound(None, sound, source, at, 1.0, pitch);
                if sess.login.spawn.game_mode != 1 {
                    if self.item_name(held.item) == "minecraft:fire_charge" {
                        state.inv.consume_at(slot);
                    } else if self.wear_player(uuid, &mut held, 1) {
                        self.award_stat(uuid, "minecraft:broken", self.item_name(held.item), 1);
                        state.inv.slots[slot] = None;
                        self.break_in_hand(me.entity_id, u.hand != 0);
                    } else {
                        state.inv.slots[slot] = Some(held);
                    }
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Действия предмета по блоку.
    pub(super) async fn use_item_on_block(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        on: &UseOn,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let u = &on.u;
        let hand_slot = Self::hand_index(&state.inv, u.hand);
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && let Some(stack) = state.inv.slots[i]
            && self.item_name(stack.item) == "minecraft:bone_meal"
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(stack, u.pos))
            && !self.spawn_blocked(uuid, u.pos)
            && self.player_at(uuid).is_some_and(|(feet, _, _)| {
                block_reach(
                    eye_of(feet),
                    u.pos,
                    self.block_interaction_range(uuid) + 1.0,
                )
            })
            && let Some(grown) = self.use_bone_meal(uuid, u.pos, u.face as usize)
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.hub.send(
                None,
                play::level_event(ids.level_event, 1505, grown, 15, false),
            );
            if let Some((feet, _, _)) = self.player_at(uuid) {
                self.emit_vibration_from(feet, "minecraft:item_interact_finish", uuid);
            }
            // `BoneMealItem.useOn`: рост клиент не предсказывает, подводный — да.
            if grown == u.pos {
                self.server_swing(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            } else {
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `FireworkRocketItem.useOn`: ракета стартует с места щелчка; на
        // элитрах работает `use`.
        if let Some(i) = hand_slot
            .filter(|_| !state.vitals.dead && !sess.gliding && sess.login.spawn.game_mode != 3)
            && let Some(stack) = state.inv.slots[i]
            && self.item_name(stack.item) == "minecraft:firework_rocket"
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(stack, u.pos))
            && !self.spawn_blocked(uuid, u.pos)
            && self.player_at(uuid).is_some_and(|(feet, _, _)| {
                block_reach(
                    eye_of(feet),
                    u.pos,
                    self.block_interaction_range(uuid) + 1.0,
                )
            })
        {
            let step = crate::placement::step((u.face as usize).min(5));
            let at = std::array::from_fn(|a| {
                f64::from(u.pos[a]) + f64::from(u.cursor[a]) + f64::from(step[a]) * 0.15
            });
            let mut rocket = self.new_rocket(stack, at);
            rocket.owner = Some(uuid);
            rocket.left_owner = false;
            self.launch(self.survival.firework_entity_type, rocket);
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `CampfireBlock.useItemOn`: `#douses_campfires` гасит горящий
        // костёр раньше `useOn` предмета; шифт с предметом блок пропускает.
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
            && let Some(mut held) = state.inv.slots[i]
            && self
                .survival
                .item_tags
                .get("minecraft:douses_campfires")
                .is_some_and(|t| t.contains(self.item_name(held.item)))
            && !self.spawn_blocked(uuid, u.pos)
            && self.player_at(uuid).is_some_and(|(feet, _, _)| {
                block_reach(
                    eye_of(feet),
                    u.pos,
                    self.block_interaction_range(uuid) + 1.0,
                )
            })
            && self.douse_campfire(Some(uuid), u.pos, false)
        {
            if sess.login.spawn.game_mode != 1 {
                if self.wear_player(uuid, &mut held, 1) {
                    self.award_stat(uuid, "minecraft:broken", self.item_name(held.item), 1);
                    state.inv.slots[i] = None;
                    self.break_in_hand(me.entity_id, u.hand != 0);
                } else {
                    state.inv.slots[i] = Some(held);
                }
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `BlockTransformer.transformBlock` (топор, мотыга, лопата) и
        // `HoneycombItem.useOn`: стадия предмета — после действий
        // самого блока (дверь, сундук открываются раньше). Наблюдатель
        // не строит; приключение — только с `can_place_on`.
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && let Some(mut held) = state.inv.slots[i]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && !self.spawn_blocked(uuid, u.pos)
            && self.player_at(uuid).is_some_and(|(feet, _, _)| {
                block_reach(
                    eye_of(feet),
                    u.pos,
                    self.block_interaction_range(uuid) + 1.0,
                )
            })
            && let Some((consume, damage)) = {
                let blocking = u.hand == 0
                    && !sess.sneaking
                    && state.inv.slots[survival::OFFHAND]
                        .is_some_and(|o| self.item_name(o.item) == "minecraft:shield");
                self.item_transform(uuid, held, blocking, u.pos, u.face as u8)
            }
        {
            if sess.login.spawn.game_mode != 1 {
                if self.max_stack(held.item) > 1 {
                    if consume {
                        state.inv.consume_at(i);
                    }
                } else {
                    let mut broke = false;
                    for _ in 0..damage {
                        if self.wear_player(uuid, &mut held, 1) {
                            self.award_stat(uuid, "minecraft:broken", self.item_name(held.item), 1);
                            broke = true;
                            break;
                        }
                    }
                    if broke {
                        state.inv.slots[i] = None;
                        self.break_in_hand(me.entity_id, u.hand != 0);
                    } else {
                        state.inv.slots[i] = Some(held);
                    }
                }
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `ArmorStandItem.useOn`: стойка на блок.
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && let Some(s) = state.inv.slots[i]
            && self.item_name(s.item) == "minecraft:armor_stand"
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && self.place_armor_stand(
                uuid,
                u.pos,
                u.face,
                sess.login.spawn.game_mode == 2 && !self.adventure_can_place(s, u.pos),
            )
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `CushionItem.useOn`: подушка на верх блока. Приключение, защита
        // спавна и граница мира смотрят на блок, по которому кликнули.
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && let Some(s) = state.inv.slots[i]
            && self.item_name(s.item).ends_with("_cushion")
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(s, u.pos))
            && !self.item_use_blocked(uuid, s.item, s.extra)
            && !self.spawn_blocked(uuid, u.pos)
            && {
                let now = self.game_time.load(Ordering::Relaxed);
                self.border_at(now).contains_block(now, u.pos)
            }
            && let Some((feet, yaw, _)) = self.player_at(uuid)
            && {
                let pose = if sess.sneaking {
                    poses::POSE_CROUCHING
                } else {
                    poses::POSE_STANDING
                };
                let eye = [feet[0], feet[1] + poses::pose_size(pose).2, feet[2]];
                self.place_cushion(uuid, s, u, eye, yaw)
            }
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `PaintingItem.useOn`: картина на стену.
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && let Some(s) = state.inv.slots[i]
            && self.item_name(s.item) == "minecraft:painting"
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && self.place_painting(
                uuid,
                u.pos,
                u.face,
                sess.login.spawn.game_mode == 2 && !self.adventure_can_place(s, u.pos),
            )
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        // `ItemFrameItem.useOn`: рамка на грань блока.
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3)
            && let Some(s) = state.inv.slots[i]
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && self.place_item_frame(
                uuid,
                self.item_name(s.item),
                s.extra,
                u.pos,
                u.face,
                sess.login.spawn.game_mode == 2 && !self.adventure_can_place(s, u.pos),
            )
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        if let Some(i) = hand_slot.filter(|_| !state.vitals.dead)
            && let Some(s) = state.inv.slots[i]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(s, u.pos))
            && self.use_spawn_egg(s, u.pos, u.face, uuid)
        {
            if sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(i);
                self.send_slots(conn, &mut state.inv, &[i]).await?;
            }
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Блок не ставился: лук, питьё, надевание из руки.
    pub(super) async fn use_after_block(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        on: &UseOn,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let u = &on.u;
        if !on.placed {
            match self
                .use_ranged(
                    conn,
                    uuid,
                    me.entity_id,
                    &mut state.inv,
                    u.hand,
                    sess.login.spawn.game_mode,
                )
                .await?
            {
                RangedUse::Draw(slot) => {
                    sess.eating = None;
                    sess.drinking = None;
                    sess.drawing = Some((slot, sess.game_ticks));
                }
                RangedUse::Done => {
                    sess.eating = None;
                    sess.drinking = None;
                    sess.drawing = None;
                }
                RangedUse::Ignore => {}
            }
        }
        if !on.placed
            && sess.drawing.is_none()
            && let Some((slot, item, extra, seconds)) = self.drink_use(
                &state.inv,
                u.hand,
                state.vitals.dead,
                sess.login.spawn.game_mode,
            )
            && !self.item_use_blocked(uuid, item, extra)
        {
            sess.eating = None;
            sess.drinking = Some((
                slot,
                item,
                extra,
                Instant::now() + Duration::from_secs_f32(seconds),
            ));
        } else if !on.placed
            && sess.drawing.is_none()
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
        {
            let mainhand = state.inv.held_slot();
            let attempt = self.equip_from_hand(
                uuid,
                &mut state.inv,
                slot,
                mainhand,
                sess.login.spawn.game_mode == 1,
            );
            if let EquipAttempt::Cancelled(slots) = &attempt {
                self.send_slots(conn, &mut state.inv, slots).await?;
            }
            if let EquipAttempt::Done {
                sound,
                network,
                dest,
                slots,
                full,
                dropped,
            } = attempt
            {
                sess.eating = None;
                sess.drinking = None;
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
                        self.ids.set_equipment,
                        me.entity_id,
                        &[(network, state.inv.slots[dest])],
                    ),
                );
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                if full {
                    self.send_inventory(conn, &mut state.inv).await?;
                } else {
                    self.send_slots(conn, &mut state.inv, &slots).await?;
                }
            }
        }
        conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
            .await?;
        Ok(Flow::Done)
    }
}
