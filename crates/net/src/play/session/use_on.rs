//! Правый клик по блоку: сам блок.

use super::*;

/// Клик по блоку: что пришло от клиента и что под ним.
pub(super) struct UseOn {
    pub(super) u: play::UseItemOn,
    /// Блок, по которому кликнули, до любых действий.
    pub(super) clicked: String,
    /// Имена грани и руки, как в событиях Bukkit.
    pub(super) face: &'static str,
    pub(super) hand: &'static str,
    /// Блок поставлен: предмет больше ничего не делает.
    pub(super) placed: bool,
}

#[own_unit]
impl PlayPlan {
    /// `ServerGamePacketListenerImpl.handleUseItemOn`.
    pub(super) async fn on_use_item_on(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let u = play::read_use_item_on(r)?;
        // `handleUseItemOn`: битую грань и точку попадания дальше
        // блока не принимаем. Иначе клиент мог врать курсором
        // (направление установки) или слать взаимодействия
        // с блоками на другом конце карты.
        if !(0..=5).contains(&u.face)
            || !(0..=1).contains(&u.hand)
            || !u
                .cursor
                .iter()
                .all(|c| c.is_finite() && (-0.0001..=1.0001).contains(c))
        {
            return Ok(Flow::Done);
        }
        // Как `isWithinBlockInteractionRange(pos, 1.0)`: запас
        // на лаг клиента, но не на блок с другого конца мира.
        let reach = self.block_interaction_range(uuid) + 1.0;
        if !self
            .player_at(uuid)
            .is_some_and(|(p, _, _)| block_reach(eye_of(p), u.pos, reach))
        {
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        let face = FACES.get(u.face as usize).copied().unwrap_or("UP");
        let hand = if u.hand == 0 { "HAND" } else { "OFF_HAND" };
        if !state.vitals.dead
            && self
                .cancelled(Event::Interact, uuid, || {
                    format!(
                        "RIGHT_CLICK_BLOCK {} {} {} {face} {hand}",
                        u.pos[0], u.pos[1], u.pos[2]
                    )
                })
                .await
        {
            let held = state.inv.held_slot();
            self.send_slots(conn, &mut state.inv, &[held]).await?;
            if let Some(d) = play::direction_offset(u.face) {
                let t = [u.pos[0] + d[0], u.pos[1] + d[1], u.pos[2] + d[2]];
                let s = self.block(t).unwrap_or(AIR);
                conn.send(&play::block_update(ids.block_update, t, s as i32))
                    .await?;
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            return Ok(Flow::Done);
        }
        if !state.vitals.dead
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
        {
            let name = self.item_name(held.item).to_owned();
            self.award_stat(uuid, "minecraft:used", &name, 1);
        }
        // `BrushItem.useOn`: щётка запускает 200-тиковое
        // использование, если смотрит на brushable-блок.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
            && self.item_name(held.item) == "minecraft:brush"
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && let Some(block) = self.block(u.pos)
        {
            let name = self.state_name(block);
            if matches!(
                name,
                "minecraft:suspicious_sand" | "minecraft:suspicious_gravel"
            ) {
                let hits = self
                    .block_entity(u.pos)
                    .and_then(|be| be.nbt.get("chunkwake:brush_hits").and_then(Tag::as_i64))
                    .unwrap_or(0)
                    .clamp(0, 10) as u8;
                sess.brush_use = Some(BrushUse {
                    slot,
                    pos: u.pos,
                    ticks: 0,
                    hits,
                });
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        let clicked = self.state_name(self.block(u.pos).unwrap_or(AIR)).to_owned();
        let mut on = UseOn {
            u,
            clicked,
            face,
            hand,
            placed: false,
        };
        let on = &mut on;
        match self.use_on_bed(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_campfire(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_editor(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_pot(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_cauldron(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_lodestone(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_own_action(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_on_chiseled_shelf(conn, me, state, sess, on)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_shelf(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_entity_item_on(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_on_ore_or_jukebox(conn, me, state, sess, on)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_on_anchor_or_hive(conn, me, state, sess, on)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_on_soil_or_banner(conn, me, state, sess, on)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self
            .use_on_sign_or_lectern(conn, me, state, sess, on)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_vault(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_on_window(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.use_item_on_block(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.place_held_block(conn, me, state, sess, on).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        self.use_after_block(conn, me, state, sess, on).await
    }

    /// Кровать: сон, точка возрождения, взрыв.
    pub(super) async fn use_on_bed(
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
        // Еда на костёр — до обхода окна: присед с едой тоже кладёт её.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some((head, foot)) = self.bed_pair(u.pos)
        {
            // `bed_rule` Ада и Края: `destroy_on_use` — взрыв.
            if self.active_dim().environment() != DynamicEnvironment::Normal {
                // `PlayerBedFailEnterEvent` с `EXPLOSION`: взрыв можно отменить.
                match self.bed_fail(uuid, head, "EXPLOSION", true, "") {
                    None => {}
                    Some((explode, msg)) => {
                        if explode {
                            self.explode_bed(head, foot);
                        }
                        if let Some(msg) = msg {
                            conn.send(&text::system_chat_json(ids.system_chat, &msg, true))
                                .await?;
                        }
                    }
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
            let (feet, look_yaw, look_pitch) =
                self.player_at(uuid).unwrap_or((me.pos, me.yaw, me.pitch));
            let occupied = self
                .sleepers
                .lock()
                .unwrap()
                .values()
                .any(|&bed| bed == head);
            if !occupied {
                self.set_bed_occupied(head, false);
            }
            // `BedBlock.useWithoutItem` → `ServerPlayer.startSleepInBed`:
            // занятость, дальность (3/2/3 до любой половины), препятствие
            // над кроватью, точка возрождения, ночь или гроза, монстры
            // 8×5×8 (не в творческом). Причина отказа — в строке действий.
            let problem = if occupied {
                Some(("OTHER_PROBLEM", "block.minecraft.bed.occupied"))
            } else if !bed_in_range(feet, head) && !bed_in_range(feet, foot) {
                Some(("TOO_FAR_AWAY", "block.minecraft.bed.too_far_away"))
            } else if [head, foot].iter().any(|p| {
                self.block([p[0], p[1] + 1, p[2]])
                    .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID))
            }) {
                Some(("OBSTRUCTED", "block.minecraft.bed.obstructed"))
            } else {
                None
            };
            if problem.is_none()
                && let Some((pos, yaw, forced, notify)) =
                    self.set_spawn_event(uuid, "BED", head, look_yaw, false, true)
            {
                let point = SpawnPoint {
                    dim: self.active_dim(),
                    pos,
                    angle: [yaw, look_pitch],
                    forced,
                };
                let old = self.spawn_points.lock().unwrap().insert(uuid, Some(point));
                // `setRespawnPosition(.., true)`: сообщение только о новой точке.
                if notify
                    && !old
                        .flatten()
                        .is_some_and(|o| o.dim == point.dim && o.pos == point.pos)
                {
                    let msg = serde_json::json!({"translate": "block.minecraft.set_spawn"});
                    conn.send(&text::system_chat_json(
                        ids.system_chat,
                        &msg.to_string(),
                        false,
                    ))
                    .await?;
                }
            }
            let day = self.day_time();
            let weather = self.weather();
            let problem = problem
                .or_else(|| {
                    (!(12_541..23_458).contains(&day.rem_euclid(24_000))
                        && !(weather.rain && weather.thunder))
                        .then_some(("NOT_POSSIBLE_NOW", "block.minecraft.bed.no_sleep"))
                })
                .or_else(|| {
                    (sess.login.spawn.game_mode != 1 && self.monster_prevents_rest(uuid, head))
                        .then_some(("NOT_SAFE", "block.minecraft.bed.not_safe"))
                });
            // `PlayerBedEnterEvent`: отмена, или `ALLOW` — спать вопреки ванили.
            let reply = self
                .plugin_event(Event::BedEnter, uuid, || {
                    format!(
                        "{} {} {} {}",
                        head[0],
                        head[1],
                        head[2],
                        problem.map_or("OK", |p| p.0)
                    )
                })
                .await;
            let (allowed, problem) = match reply.as_deref().map(str::trim) {
                Some("c") => (false, None),
                Some("a") if !occupied => (true, None),
                Some("d") => (false, problem.or(Some(("OTHER_PROBLEM", "")))),
                _ => (problem.is_none(), problem),
            };
            // `PlayerBedFailEnterEvent`: отмена убирает сообщение, плагин может взорвать кровать.
            let failed = problem.or_else(|| (!allowed).then_some(("OTHER_PROBLEM", "")));
            if let Some((reason, msg)) = failed {
                let msg = if msg.is_empty() {
                    String::new()
                } else {
                    serde_json::json!({"translate": msg}).to_string()
                };
                if let Some((explode, msg)) = self.bed_fail(uuid, head, reason, false, &msg) {
                    if explode {
                        self.explode_bed(head, foot);
                    }
                    if let Some(msg) = msg {
                        conn.send(&text::system_chat_json(ids.system_chat, &msg, true))
                            .await?;
                    }
                }
            }
            if allowed && self.sleep_player(uuid, head) {
                let (_, yaw, pitch) = self.player_at(uuid).unwrap_or((me.pos, me.yaw, me.pitch));
                let bed_pos = [
                    head[0] as f64 + 0.5,
                    head[1] as f64 + 0.5625,
                    head[2] as f64 + 0.5,
                ];
                sess.teleport_id += 1;
                sess.center = self
                    .teleport(
                        conn,
                        uuid,
                        bed_pos,
                        yaw,
                        pitch,
                        sess.teleport_id,
                        &mut sess.stream,
                    )
                    .await?;
                state.vitals.reset_fall(bed_pos);
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            self.server_swing(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// `PlayerBedFailEnterEvent`: взрывать ли и какое сообщение; `None` — отменено.
    /// Без слушателей — как просили.
    fn bed_fail(
        &self,
        uuid: Uuid,
        head: [i32; 3],
        reason: &str,
        explode: bool,
        message: &str,
    ) -> Option<(bool, Option<String>)> {
        let unchanged = || (explode, (!message.is_empty()).then(|| message.to_owned()));
        let reply = self.sync_player_event(Event::BedFail, uuid, || {
            let message = if message.is_empty() { "-" } else { message };
            format!(
                "{reason} {} {}\n{message}",
                world_events::xyz(head),
                u8::from(explode)
            )
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => match r.split_once('\n') {
                Some((e, m)) => Some((e == "1", (m != "-").then(|| m.to_owned()))),
                None => Some(unchanged()),
            },
            None => Some(unchanged()),
        }
    }

    /// Еда на костёр.
    pub(super) async fn use_on_campfire(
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
        if !state.vitals.dead && sess.login.spawn.game_mode != 3 {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            if let Some(held) = state.inv.slots[slot]
                && self
                    .feed_campfire(uuid, u.pos, held, sess.login.spawn.game_mode == 1)
                    .await
            {
                if sess.login.spawn.game_mode != 1 {
                    state.inv.slots[slot] = (held.count > 1).then_some(Stack {
                        count: held.count - 1,
                        ..held
                    });
                }
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
                self.award_stat(
                    uuid,
                    "minecraft:custom",
                    "minecraft:interact_with_campfire",
                    1,
                );
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.server_swing(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Командные и служебные блоки.
    pub(super) async fn use_on_editor(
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
        // `CommandBlock.useWithoutItem`: редактор открывает
        // gamemaster из творческого режима; предмет-блок в руке
        // ванила ставит раньше, чем доходит до блока.
        if !state.vitals.dead
            && (command_blocks::is_command_block(clicked)
                || block_editors::is_editor_block(clicked))
            && command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode)
        {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            let holding_block = state.inv.slots[slot]
                .and_then(|s| self.item_blocks.get(s.item as usize).copied().flatten())
                .is_some();
            let open = if command_blocks::is_command_block(clicked) {
                self.command_block_open_packet(u.pos)
            } else {
                self.editor_open_packet(u.pos)
            };
            if !holding_block && let Some(packet) = open {
                conn.send(&packet).await?;
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Декоративный горшок.
    pub(super) async fn use_on_pot(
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
        // `DecoratedPotBlock.useItemOn`/`useWithoutItem`: один слот;
        // вставка только совместимого предмета, забрать рукой в 26.3
        // нельзя (только воронкой/поломкой), на отказ — fail-звук.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && clicked == "minecraft:decorated_pot"
        {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            let held = state.inv.slots[slot];
            let mut inserted = false;
            if let Some(held) = held {
                let existing = self.container_items(u.pos).first().copied().flatten();
                let max = self.max_stack(held.item).max(1);
                let allowed = match existing {
                    None => true,
                    Some(cur) => cur.same_kind(&held) && cur.count < max,
                };
                if allowed {
                    let next = match existing {
                        Some(mut cur) => {
                            cur.count = (cur.count + 1).min(max);
                            cur
                        }
                        None => Stack { count: 1, ..held },
                    };
                    if sess.login.spawn.game_mode != 1 {
                        state.inv.consume_at(slot);
                    }
                    self.save_container(u.pos, &[Some(next)]);
                    let fill = next.count as f32 / max as f32;
                    self.pot_wobble(u.pos, true);
                    self.block_sound(
                        None,
                        "minecraft:block.decorated_pot.insert",
                        u.pos,
                        1.0,
                        0.7 + 0.5 * fill,
                    );
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                    inserted = true;
                }
            }
            if !inserted {
                self.pot_wobble(u.pos, false);
                self.block_sound(
                    None,
                    "minecraft:block.decorated_pot.insert_fail",
                    u.pos,
                    1.0,
                    1.0,
                );
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Блоки с собственным кликом.
    pub(super) async fn use_on_own_action(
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
        // Ягоды, компостер, горшок, торт, свечи, колокол и прочие
        // блоки с собственным кликом. Шифт с предметом их обходит.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
            && !self.spawn_blocked(uuid, u.pos)
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
        {
            let click = block_use::Click {
                uuid,
                entity_id: me.entity_id,
                mode: sess.login.spawn.game_mode as i32,
                at: u,
                slot,
            };
            if self.use_block(conn, &click, state).await? {
                // Клиент мог предсказать действие, которое плагин отменил.
                let now = self.block(u.pos).unwrap_or(AIR);
                conn.send(&play::block_update(ids.block_update, u.pos, now as i32))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Резная книжная полка.
    pub(super) async fn use_on_chiseled_shelf(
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
        let face = on.face;
        // `ChiseledBookShelfBlock.useItemOn`/`useWithoutItem`:
        // слот по месту удара; книга в пустой слот, из занятого —
        // забрать в инвентарь (или выбросить, если не влезла).
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && clicked == "minecraft:chiseled_bookshelf"
        {
            let facing = self
                .block(u.pos)
                .and_then(|s| self.survival.placement.prop(s, "facing"))
                .unwrap_or("")
                .to_owned();
            let hit_face = face.to_ascii_lowercase();
            if let Some(shelf_slot) = chiseled_shelf_slot(&hit_face, &facing, u.cursor) {
                let inv_slot = if u.hand == 0 {
                    state.inv.held_slot()
                } else {
                    survival::OFFHAND
                };
                let held = state.inv.slots[inv_slot];
                let mut slots = self.container_items(u.pos);
                let occupied = slots.get(shelf_slot).is_some_and(|s| s.is_some());
                let is_book = held.is_some_and(|h| {
                    self.survival
                        .item_tags
                        .get("minecraft:bookshelf_books")
                        .is_some_and(|t| t.contains(self.item_name(h.item)))
                });
                if occupied {
                    let book = slots.get_mut(shelf_slot).and_then(|s| s.take());
                    self.save_container(u.pos, &slots);
                    if let Some(book) = book {
                        let enchanted = self.item_name(book.item) == "minecraft:enchanted_book";
                        self.block_sound(
                            None,
                            if enchanted {
                                "minecraft:block.chiseled_bookshelf.pickup.enchanted"
                            } else {
                                "minecraft:block.chiseled_bookshelf.pickup"
                            },
                            u.pos,
                            1.0,
                            1.0,
                        );
                        if let Some(left) = state.inv.add_stack(book, self.max_stack(book.item))
                            && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                        {
                            self.throw(uuid, feet, yaw, pitch, left);
                        }
                        self.send_inventory(conn, &mut state.inv).await?;
                    }
                } else if let Some(held) = held
                    && is_book
                {
                    let next = Stack { count: 1, ..held };
                    if sess.login.spawn.game_mode != 1 {
                        state.inv.consume_at(inv_slot);
                    }
                    if let Some(dst) = slots.get_mut(shelf_slot) {
                        *dst = Some(next);
                    }
                    self.save_container(u.pos, &slots);
                    let enchanted = self.item_name(held.item) == "minecraft:enchanted_book";
                    self.block_sound(
                        None,
                        if enchanted {
                            "minecraft:block.chiseled_bookshelf.insert.enchanted"
                        } else {
                            "minecraft:block.chiseled_bookshelf.insert"
                        },
                        u.pos,
                        1.0,
                        1.0,
                    );
                    self.send_slots(conn, &mut state.inv, &[inv_slot]).await?;
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Полка.
    pub(super) async fn use_on_shelf(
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
        let face = on.face;
        // `ShelfBlock.useItemOn`: обычная полка меняет стак в выбранном
        // слоте, включённая (`powered`) — всю цепочку с концом быстрой
        // панели; грань и слот через `getHitSlot`.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && u.hand == 0
            && clicked.ends_with("_shelf")
        {
            let facing = self
                .block(u.pos)
                .and_then(|s| self.survival.placement.prop(s, "facing"))
                .unwrap_or("")
                .to_owned();
            let hit_face = face.to_ascii_lowercase();
            if let Some(shelf_slot) = shelf_slot(&hit_face, &facing, u.cursor) {
                let powered = self
                    .block(u.pos)
                    .is_some_and(|s| self.survival.placement.prop(s, "powered") == Some("true"));
                let sound = if powered {
                    self.swap_shelves(u.pos, &mut state.inv.slots)
                        .then_some("minecraft:block.shelf.multi_swap")
                } else {
                    let mut slots = self.container_items(u.pos);
                    let hotbar = state.inv.held_slot();
                    let held = state.inv.slots[hotbar];
                    let removed = slots.get(shelf_slot).copied().flatten();
                    slots[shelf_slot] = held;
                    if removed.is_some() {
                        state.inv.slots[hotbar] = removed;
                    } else if sess.login.spawn.game_mode != 1 {
                        state.inv.slots[hotbar] = None;
                    }
                    let sound = match (removed.is_some(), held.is_some()) {
                        (true, false) => "minecraft:block.shelf.take_item",
                        (true, true) => "minecraft:block.shelf.single_swap",
                        (false, true) => "minecraft:block.shelf.place_item",
                        (false, false) => return Ok(Flow::Pass),
                    };
                    self.save_container(u.pos, &slots);
                    let center = u.pos.map(|v| f64::from(v) + 0.5);
                    self.emit_vibration(center, "minecraft:item_interact_finish");
                    Some(sound)
                };
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                // `CONSUME`: включённой полке нечего менять — рукой не машут.
                if let Some(sound) = sound {
                    self.block_sound(None, sound, u.pos, 1.0, 1.0);
                    self.send_inventory(conn, &mut state.inv).await?;
                    self.server_swing(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                }
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Редстоун-руда и проигрыватель.
    pub(super) async fn use_on_ore_or_jukebox(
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
        // `RedStoneOreBlock.useItemOn`: клик зажигает руду; с блоком
        // в руке дальше ставится блок, иначе на этом всё (`SUCCESS`).
        if minerals::is_redstone_ore(clicked)
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
        {
            self.touch_redstone_ore(u.pos);
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            let places = state.inv.slots[slot].is_some_and(|s| {
                self.item_blocks
                    .get(s.item as usize)
                    .copied()
                    .flatten()
                    .is_some()
            });
            if !places {
                // Эхо кликнутой клетки и соседней по грани, как `handleUseItemOn`.
                let now = self.block(u.pos).unwrap_or(AIR);
                conn.send(&play::block_update(ids.block_update, u.pos, now as i32))
                    .await?;
                if let Some(d) = play::direction_offset(u.face) {
                    let side = [u.pos[0] + d[0], u.pos[1] + d[1], u.pos[2] + d[2]];
                    let there = self.block(side).unwrap_or(AIR);
                    conn.send(&play::block_update(ids.block_update, side, there as i32))
                        .await?;
                }
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
        }
        // `JukeboxBlock.useItemOn`/`useWithoutItem`: пластинка
        // в пустой, из занятого — наружу. Шифт с предметом в
        // руке блок не трогает.
        if clicked == "minecraft:jukebox"
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
        {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            if let Some(spent) = self.use_jukebox(u.pos, u.hand, state.inv.slots[slot]) {
                if spent {
                    self.award_stat(uuid, "minecraft:custom", "minecraft:play_record", 1);
                }
                if spent && sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                let now = self.block(u.pos).unwrap_or(AIR);
                conn.send(&play::block_update(ids.block_update, u.pos, now as i32))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Якорь возрождения и улей.
    pub(super) async fn use_on_anchor_or_hive(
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
        // `RespawnAnchorBlock.useItemOn` (светокамень) и
        // `BeehiveBlock.useItemOn` (ножницы, бутылка): действие
        // блока раньше предмета; шифт с предметом блок не трогает.
        if (clicked == "minecraft:respawn_anchor" || self.full_hive(u.pos).is_some())
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(mut held) = state.inv.slots[slot]
        {
            let creative = sess.login.spawn.game_mode == 1;
            let feet = self.player_at(uuid).map_or(me.pos, |p| p.0);
            let done = match self.item_name(held.item) {
                // `ItemStack.consume`: в творческом светокамень цел.
                "minecraft:glowstone" if self.charge_anchor(u.pos) => {
                    if !creative {
                        state.inv.consume_at(slot);
                    }
                    true
                }
                "minecraft:shears" if self.shear_hive(u.pos, feet, Some(uuid)) => {
                    if !creative {
                        if self.wear_player(uuid, &mut held, 1) {
                            self.award_stat(uuid, "minecraft:broken", self.item_name(held.item), 1);
                            state.inv.slots[slot] = None;
                            self.break_in_hand(me.entity_id, u.hand != 0);
                        } else {
                            state.inv.slots[slot] = Some(held);
                        }
                    }
                    true
                }
                // `shrink(1)` без оглядки на творческий режим.
                "minecraft:glass_bottle" if self.bottle_hive(u.pos, Some((uuid, feet))) => {
                    self.advancement_item_used_on_block(
                        uuid,
                        "minecraft:glass_bottle",
                        clicked,
                        u.pos,
                    );
                    if let Some(honey) = self.item_id("minecraft:honey_bottle") {
                        if held.count == 1 {
                            state.inv.slots[slot] = Some(Stack::new(honey, 1));
                        } else {
                            state.inv.slots[slot] = Some(Stack {
                                count: held.count - 1,
                                ..held
                            });
                            let (changed, left) = state.inv.add(honey, 1, self.max_stack(honey));
                            self.send_slots(conn, &mut state.inv, &changed).await?;
                            if left > 0 {
                                let (_, yaw, pitch) =
                                    self.player_at(uuid).unwrap_or((feet, 0.0, 0.0));
                                let vel = items::throw_velocity(yaw, pitch, rand::random());
                                self.drop_item(
                                    items::throw_origin(feet),
                                    vel,
                                    Stack::new(honey, 1),
                                    items::THROW_DELAY,
                                );
                            }
                        }
                    }
                    self.emit_vibration_from(feet, "minecraft:fluid_pickup", uuid);
                    true
                }
                _ => false,
            };
            if done {
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        // `RespawnAnchorBlock.useWithoutItem`: только основная
        // рука и не когда светокамень во второй зарядит якорь.
        if clicked == "minecraft:respawn_anchor"
            && u.hand == 0
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
            && !(state.inv.slots[survival::OFFHAND]
                .is_some_and(|s| self.item_name(s.item) == "minecraft:glowstone")
                && self.anchor_charge(u.pos).is_some_and(|(_, c)| c < 4))
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
        {
            let used = self.use_anchor(uuid, u.pos);
            if !matches!(used, respawn::AnchorUse::Pass) {
                if matches!(used, respawn::AnchorUse::Set) {
                    let msg = serde_json::json!({"translate": "block.minecraft.set_spawn"});
                    conn.send(&text::system_chat_json(
                        ids.system_chat,
                        &msg.to_string(),
                        false,
                    ))
                    .await?;
                }
                // `handleUseItemOn`: блок клика заново клиенту.
                if !matches!(used, respawn::AnchorUse::Exploded) {
                    let now = self.block(u.pos).unwrap_or(AIR);
                    conn.send(&play::block_update(ids.block_update, u.pos, now as i32))
                        .await?;
                }
                self.server_swing(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Бутылка воды по земле, карта по знамени.
    pub(super) async fn use_on_soil_or_banner(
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
        // `PotionItem.useOn`: бутылка воды по земле сверху или
        // сбоку — грязь, в руке остаётся пустая бутылка.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && u.face != 0
            && !self.spawn_blocked(uuid, u.pos)
            && self.player_at(uuid).is_some_and(|(p, _, _)| {
                block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
            })
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
            && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(held, u.pos))
            && self.is_water_bottle(held)
            && self.soak_to_mud(u.pos, u.pos, true)
        {
            // `ItemUtils.createFilledResult`: в творческом бутылка
            // воды остаётся, пустая добавляется, если её нет.
            if let Some(bottle) = self.item_id("minecraft:glass_bottle") {
                if sess.login.spawn.game_mode != 1 {
                    if held.count == 1 {
                        state.inv.slots[slot] = Some(Stack::new(bottle, 1));
                    } else {
                        state.inv.slots[slot] = Some(Stack {
                            count: held.count - 1,
                            ..held
                        });
                        let (changed, _) = state.inv.add(bottle, 1, self.max_stack(bottle));
                        self.send_slots(conn, &mut state.inv, &changed).await?;
                    }
                } else if !state
                    .inv
                    .slots
                    .iter()
                    .any(|s| s.is_some_and(|s| s.item == bottle))
                {
                    let (changed, _) = state.inv.add(bottle, 1, self.max_stack(bottle));
                    self.send_slots(conn, &mut state.inv, &changed).await?;
                }
            }
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            return Ok(Flow::Done);
        }
        // `MapItem.useOn` по знамени: метка на карте (у знамени
        // своего действия нет, шифт не мешает).
        if banners::banner_color(clicked).is_some()
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
        {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            if let Some(map) = state.inv.slots[slot]
                && self.item_name(map.item) == "minecraft:filled_map"
                && (sess.login.spawn.game_mode != 2 || self.adventure_can_place(map, u.pos))
            {
                // Отказ (`FAIL`) клиенту не отличим: только подтверждение.
                self.use_map_on_banner(map, u.pos);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Табличка, кафедра, цветочный горшок.
    pub(super) async fn use_on_sign_or_lectern(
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
        // `SignBlock.useItemOn`/`useWithoutItem`: краситель, чернила,
        // соты, редактор. Шифт с предметом — мимо, к установке.
        if signs::sign_entity(clicked).is_some()
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && !(sess.sneaking
                && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some()))
        {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            let held = state.inv.slots[slot];
            match self
                .use_sign(
                    uuid,
                    u.pos,
                    held,
                    u.hand == 0,
                    sess.login.spawn.game_mode != 2,
                )
                .await
            {
                signs::SignUse::Applied => {
                    // `ServerPlayerGameMode.useItemOn`:
                    // `ITEM_USED_ON_BLOCK` после успешного
                    // применения (воск, краситель, чернила).
                    self.advancement_item_used_on_block(
                        uuid,
                        state.inv.slots[slot].map_or("minecraft:air", |s| self.item_name(s.item)),
                        clicked,
                        u.pos,
                    );
                    if sess.login.spawn.game_mode != 1 {
                        state.inv.consume_at(slot);
                    }
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                    self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                    conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                        .await?;
                    return Ok(Flow::Done);
                }
                signs::SignUse::Handled => {
                    self.server_swing(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                    conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                        .await?;
                    return Ok(Flow::Done);
                }
                signs::SignUse::Pass => {}
            }
        }
        // `LecternBlock.useItemOn`: книга в руке кладётся на
        // лектор, рука опустошается на один предмет.
        if crate::redstone::is_lectern(clicked)
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
        {
            let slot = if u.hand == 0 {
                state.inv.held_slot()
            } else {
                survival::OFFHAND
            };
            if let Some(held) = state.inv.slots[slot]
                && let Some(book) = self.lectern_insert_event(uuid, u.pos, held)
                && self.lectern_place_book(u.pos, book)
            {
                if sess.login.spawn.game_mode != 1 {
                    state.inv.slots[slot] = (held.count > 1).then_some(Stack {
                        count: held.count - 1,
                        ..held
                    });
                }
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
                let now = self.block(u.pos).unwrap_or(AIR);
                conn.send(&play::block_update(ids.block_update, u.pos, now as i32))
                    .await?;
            }
        }
        // `FlowerPotBlock.useItemOn`: цветок в пустой горшок.
        if clicked == "minecraft:flower_pot"
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, u.hand)
            && let Some(held) = state.inv.slots[slot]
        {
            let short = self
                .item_name(held.item)
                .trim_start_matches("minecraft:")
                .to_owned();
            let potted = format!("minecraft:potted_{short}");
            let state_id = self
                .survival
                .block_defaults
                .get(&format!("{potted}[]"))
                .or_else(|| self.survival.block_defaults.get(&potted))
                .copied();
            if let Some(state_id) = state_id {
                self.set_block(u.pos, state_id);
                // `FlowerPotBlock.useItemOn`: событие есть, звука нет.
                self.emit_vibration_from(
                    u.pos.map(|v| f64::from(v) + 0.5),
                    "minecraft:block_change",
                    uuid,
                );
                if sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.award_stat(uuid, "minecraft:custom", "minecraft:pot_flower", 1);
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_update(
                    ids.block_update,
                    u.pos,
                    state_id as i32,
                ))
                .await?;
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        Ok(Flow::Pass)
    }

    /// Рычаги, двери и окна.
    pub(super) async fn use_on_window(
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
        let kind = self.block_window(clicked, u.pos);
        // `useItemOn`: шифт с предметом в руке — не открывать, а ставить.
        let bypass = sess.sneaking
            && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some());
        if !state.vitals.dead && sess.login.spawn.game_mode != 3 && !bypass && u.hand == 0 {
            let yaw = self.player_at(uuid).map_or(0.0, |p| p.1);
            if self.use_switch(conn, uuid, u.pos).await?
                || self.toggle_block(conn, uuid, u.pos, yaw).await?
            {
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                return Ok(Flow::Done);
            }
        }
        if let Some(kind) =
            kind.filter(|_| !state.vitals.dead && sess.login.spawn.game_mode != 3 && !bypass)
        {
            // `BaseContainerBlockEntity.createMenu`: запертый
            // контейнер не открывается и не разыгрывает добычу.
            if self.refused_by_lock(uuid, u.pos, clicked, state) {
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
            // Крышке некуда подняться: клик съеден, окна нет.
            if self.lid_blocked(u.pos, clicked) {
                conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                    .await?;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                return Ok(Flow::Done);
            }
            // `RandomizableContainerBlockEntity.unpackLootTable`:
            // при первом открытии контейнер получает добычу.
            let mut opened = vec![u.pos];
            if let Some(second) = self.chest_partner(u.pos) {
                opened.push(second.0);
            }
            for pos in opened {
                self.unpack_container_loot(uuid, pos);
            }
            // `ServerPlayer.openMenu` сперва закрывает прежнее окно.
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
                "OPEN_NEW",
            )
            .await;
            sess.next_window = sess.next_window % 100 + 1;
            // Двойной сундук: первая половина — та, что `type=right` (`CompoundContainer`).
            let pair = self.chest_partner(u.pos);
            let (kind, pos, second) = match (kind, pair) {
                (Kind::Chest(_), Some((partner, clicked_right))) => {
                    if clicked_right {
                        (Kind::Chest(54), u.pos, Some(partner))
                    } else {
                        (Kind::Chest(54), partner, Some(u.pos))
                    }
                }
                _ => (kind, u.pos, None),
            };
            let (mut menu, title) = self.window_menu(kind, clicked);
            let playlist = self.chest_over_jukebox(kind, pos);
            if playlist {
                menu = self.survival.menu_jukebox;
            }
            let mut w = Window {
                id: sess.next_window,
                kind,
                pos,
                second,
                slots: Vec::new(),
                data: [0, 0, 0, i32::from(playlist)],
                enchant: [i32::MIN; 10],
                offer: None,
                stone_selection: None,
                loom_selection: None,
                anvil_name: None,
                anvil_cost: 0,
                anvil_materials: 0,
                anvil_only_renaming: false,
                crafter: [i32::MIN; 10],
                merchant: None,
                revision: 0,
                forced: false,
            };
            if kind == Kind::EnderChest {
                if state.ender.len() < survival::ENDER_SLOTS {
                    state.ender.resize(survival::ENDER_SLOTS, None);
                }
                w.slots = state.ender.clone();
            } else {
                w.slots = self.window_slots(&w);
            }
            let title = serde_json::json!({"translate": title});
            let mut title = title;
            if !self.inventory_open_allowed(uuid, &mut w, &mut title).await {
                return Ok(Flow::Done);
            }
            conn.send(&chunkwake_protocol::inventory::open_screen(
                ids.open_screen,
                w.id,
                menu,
                &title,
            ))
            .await?;
            self.send_window(conn, &mut state.inv, Some(&w), w.id)
                .await?;
            let open_stat = match clicked.as_str() {
                "minecraft:ender_chest" => Some("minecraft:open_enderchest"),
                "minecraft:barrel" => Some("minecraft:open_barrel"),
                "minecraft:chest" => Some("minecraft:open_chest"),
                "minecraft:trapped_chest" => Some("minecraft:trigger_trapped_chest"),
                "minecraft:crafting_table" => Some("minecraft:interact_with_crafting_table"),
                "minecraft:furnace" => Some("minecraft:interact_with_furnace"),
                "minecraft:blast_furnace" => Some("minecraft:interact_with_blast_furnace"),
                "minecraft:smoker" => Some("minecraft:interact_with_smoker"),
                "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil" => {
                    Some("minecraft:interact_with_anvil")
                }
                "minecraft:grindstone" => Some("minecraft:interact_with_grindstone"),
                "minecraft:stonecutter" => Some("minecraft:interact_with_stonecutter"),
                "minecraft:loom" => Some("minecraft:interact_with_loom"),
                "minecraft:cartography_table" => Some("minecraft:interact_with_cartography_table"),
                "minecraft:lectern" => Some("minecraft:interact_with_lectern"),
                "minecraft:brewing_stand" => Some("minecraft:interact_with_brewingstand"),
                "minecraft:beacon" => Some("minecraft:interact_with_beacon"),
                "minecraft:smithing_table" => Some("minecraft:interact_with_smithing_table"),
                "minecraft:hopper" => Some("minecraft:inspect_hopper"),
                "minecraft:dispenser" => Some("minecraft:inspect_dispenser"),
                "minecraft:dropper" => Some("minecraft:inspect_dropper"),
                n if is_copper_chest(n) => Some("minecraft:open_chest"),
                n if n.ends_with("shulker_box") => Some("minecraft:open_shulker_box"),
                _ => None,
            };
            if let Some(stat) = open_stat {
                self.award_stat(uuid, "minecraft:custom", stat, 1);
                // Сундук, бочка, эндер-сундук и шалкер: пиглины видят вора.
                if stat.starts_with("minecraft:open_") || stat == "minecraft:trigger_trapped_chest"
                {
                    self.anger_piglins(uuid, true);
                }
            }
            self.send_window_data(conn, &mut w, state.xp.seed, uuid)
                .await?;
            sess.window = Some(w);
            if matches!(kind, Kind::Chest(_) | Kind::EnderChest) {
                let positions = sess
                    .window
                    .as_ref()
                    .map(Window::positions)
                    .unwrap_or_default();
                for (pos, n) in self.container_viewers(uuid, &positions, true) {
                    self.show_container(pos, n, true);
                }
            }
            conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                .await?;
            self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }
}
