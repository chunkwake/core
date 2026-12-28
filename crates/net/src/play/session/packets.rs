//! Разбор пакетов клиента.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Пакет клиента: общие проверки, затем обработчик по ID.
    pub(super) async fn on_packet(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        packet: Result<Vec<u8>, NetError>,
    ) -> Handled {
        let ids = &self.ids;
        let uuid = me.entry.uuid;
        let packet = match packet {
            Ok(packet) => packet,
            Err(NetError::Via(reason)) => {
                // Via-кик должен дойти до клиента пакетом play
                // disconnect, а не просто закрытием сокета.
                let json = serde_json::json!({"text": reason}).to_string();
                let _ = conn
                    .send(&text::disconnect_json(ids.disconnect, &json))
                    .await;
                let _ = conn.flush().await;
                return Err(NetError::Via(reason));
            }
            Err(error) => return Err(error),
        };
        self.count_bytes_in(packet.len() as u64);
        if !sess.packet_rate.allow(Instant::now()) {
            tracing::warn!("{} was kicked due to packet spam", me.entry.name);
            let _ = conn
                .send(&text::disconnect_json(
                    ids.disconnect,
                    r#"{"translate":"disconnect.exceeded_packet_rate","color":"red"}"#,
                ))
                .await;
            let _ = conn.flush().await;
            return Ok(Flow::Close);
        }
        let r = &mut Reader::new(&packet);
        let id = r.var_int()?;
        // `ServerGamePacketListenerImpl.hasClientLoaded`: пока клиент
        // не загрузил мир (вход, респаун, экран смерти), движение,
        // атака, предметы, взаимодействие и команды игрока
        // игнорируются.
        if ids.load_gated.contains(&id) && !self.client_loaded(uuid) {
            return Ok(Flow::Done);
        }
        if matches!(id, x if x == ids.sb_player_action
    || x == ids.sb_use_item_on || x == ids.sb_use_item
    || x == ids.sb_attack || x == ids.sb_interact
    || x == ids.sb_set_carried_item || x == ids.sb_player_input
    || x == ids.sb_chat_command || x == ids.sb_chat_command_signed
    || x == ids.sb_container_click)
        {
            self.wake_player(uuid);
        }
        if ids.active(id) || (ids.moves(id) && idle::moved_from(&packet, me.pos)) {
            sess.last_action.store(self.idle_now(), Ordering::Relaxed);
        }
        let (has_pos, has_rot) = if id == ids.sb_move_pos {
            (true, false)
        } else if id == ids.sb_move_pos_rot {
            (true, true)
        } else if id == ids.sb_move_rot {
            (false, true)
        } else {
            (false, false)
        };
        if id == ids.sb_accept_teleportation && r.var_int()? == sess.teleport_id {
            sess.acked_teleport = sess.teleport_id;
        }
        // `StatusOnly`: только флаги (на земле, упёрся в стену). Без него
        // стоящий игрок не «приземлялся» и не получал урон от падения.
        let moved = has_pos || has_rot || id == ids.sb_move_status;
        // Телепорт отправлен, но не подтверждён, или ещё ждёт в очереди сессии
        // (место игрока уже новое): клиент ходит от прежней точки.
        if moved && (sess.acked_teleport != sess.teleport_id || self.shift_pending(uuid)) {
            return Ok(Flow::Done);
        }
        if moved {
            return self
                .on_move(conn, me, state, sess, r, has_pos, has_rot)
                .await;
        }
        self.dispatch(conn, me, state, sess, r, id).await
    }

    /// Обработчик пакета по его ID. Остальные пакеты (подтверждения) не требуют ответа.
    async fn dispatch(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
        id: i32,
    ) -> Handled {
        let ids = &self.ids;
        if id == ids.sb_set_carried_item {
            return self.on_set_carried_item(conn, me, state, sess, r).await;
        }
        if id == ids.sb_set_beacon {
            return self.on_set_beacon(conn, me, state, sess, r).await;
        }
        if id == ids.sb_ping_request {
            // `ClientboundPongResponsePacket` тем же временем.
            let payload = r.i64()?;
            conn.send(&play::pong_response(ids.pong_response, payload))
                .await?;
            return Ok(Flow::Done);
        }
        if id == ids.sb_set_game_rule {
            return self.on_set_game_rule(me, r);
        }
        if id == ids.sb_seen_advancements {
            return self.on_seen_advancements(conn, me, r).await;
        }
        if id == ids.sb_change_difficulty {
            return self.on_change_difficulty(me, r);
        }
        if id == ids.sb_lock_difficulty {
            return self.on_lock_difficulty(me, r);
        }
        if id == ids.sb_change_game_mode {
            return self.on_change_game_mode(conn, me, state, sess, r).await;
        }
        if id == ids.sb_pick_item_from_block {
            return self.on_pick_item_from_block(conn, me, state, sess, r).await;
        }
        if id == ids.sb_pick_item_from_entity {
            return self
                .on_pick_item_from_entity(conn, me, state, sess, r)
                .await;
        }
        if id == ids.sb_teleport_to_entity {
            return self.on_teleport_to_entity(me, state, sess, r);
        }
        if id == ids.sb_block_entity_tag_query {
            return self.on_block_entity_tag_query(conn, me, r).await;
        }
        if id == ids.sb_entity_tag_query {
            return self.on_entity_tag_query(conn, me, r).await;
        }
        if id == ids.sb_set_creative_mode_slot {
            return self
                .on_set_creative_mode_slot(conn, me, state, sess, r)
                .await;
        }
        if id == ids.sb_place_recipe {
            return self.on_place_recipe(conn, me, state, sess, r).await;
        }
        if id == ids.sb_recipe_book_change_settings {
            return self.on_recipe_book_change_settings(me, r);
        }
        if id == ids.sb_recipe_book_seen_recipe {
            return self.on_recipe_book_seen_recipe(me, r);
        }
        if id == ids.sb_select_trade {
            return self.on_select_trade(conn, me, state, sess, r).await;
        }
        if id == ids.sb_container_click {
            return self.on_container_click(conn, me, state, sess, r).await;
        }
        if id == ids.sb_custom_payload {
            return self.on_custom_payload(me, r);
        }
        if id == ids.sb_chunk_batch_received {
            sess.stream.sender.received(r.f32()?);
            return Ok(Flow::Done);
        }
        if id == ids.sb_resource_pack {
            return self.on_resource_pack(me, r);
        }
        if id == ids.sb_client_information {
            return self.on_client_information(conn, me, sess, r).await;
        }
        if id == ids.sb_punch {
            return self.on_punch(me, state, sess);
        }
        if id == ids.sb_attack {
            return self.on_attack(conn, me, state, sess, r).await;
        }
        if id == ids.sb_interact {
            return self.on_interact(conn, me, state, sess, r).await;
        }
        if id == ids.sb_player_input {
            return self.on_player_input(conn, me, state, sess, r).await;
        }
        if id == ids.sb_move_vehicle {
            return self.on_move_vehicle(conn, me, state, sess, r).await;
        }
        if id == ids.sb_paddle_boat {
            return self.on_paddle_boat(me, sess, r);
        }
        if id == ids.sb_container_slot_state_changed {
            return self.on_container_slot_state_changed(sess, r);
        }
        if id == ids.sb_sign_update {
            return self.on_sign_update(me, state, r).await;
        }
        if id == ids.sb_edit_book {
            return self.on_edit_book(conn, me, state, sess, r).await;
        }
        if id == ids.sb_rename_item {
            return self.on_rename_item(conn, me, state, sess, r).await;
        }
        if id == ids.sb_container_button_click {
            return self
                .on_container_button_click(conn, me, state, sess, r)
                .await;
        }
        if id == ids.sb_container_close {
            return self.on_container_close(conn, me, state, sess, r).await;
        }
        if id == ids.sb_spectator_action {
            return self.on_spectator_action(me, sess, r);
        }
        if id == ids.sb_set_command_block {
            return self.on_set_command_block(conn, me, state, sess, r).await;
        }
        if id == ids.sb_set_jigsaw_block {
            return self.on_set_jigsaw_block(me, sess, r);
        }
        if id == ids.sb_jigsaw_generate {
            return self.on_jigsaw_generate(me, sess, r);
        }
        if id == ids.sb_set_structure_block {
            return self.on_set_structure_block(me, sess, r);
        }
        if id == ids.sb_set_test_block {
            return self.on_set_test_block(me, sess, r);
        }
        if id == ids.sb_test_instance_block_action {
            return self.on_test_instance_block_action(me, sess, r);
        }
        if id == ids.sb_set_command_minecart {
            return self.on_set_command_minecart(conn, me, state, sess, r).await;
        }
        if id == ids.sb_custom_click_action {
            return self.on_custom_click_action(me, r);
        }
        if id == ids.sb_bundle_item_selected {
            return self.on_bundle_item_selected(me, state, sess, r);
        }
        if id == ids.sb_use_item {
            return self.on_use_item(conn, me, state, sess, r).await;
        }
        if id == ids.sb_player_abilities {
            return self.on_player_abilities(conn, me, state, sess, r).await;
        }
        if id == ids.sb_player_command {
            return self.on_player_command(conn, me, state, sess, r).await;
        }
        if id == ids.sb_player_loaded {
            return self.on_player_loaded(me, state);
        }
        if id == ids.sb_client_command {
            return self.on_client_command(conn, me, state, sess, r).await;
        }
        if id == ids.sb_player_action {
            return self.on_player_action(conn, me, state, sess, r).await;
        }
        if id == ids.sb_use_item_on {
            return self.on_use_item_on(conn, me, state, sess, r).await;
        }
        if id == ids.sb_chat_command || id == ids.sb_chat_command_signed {
            return self.on_chat_command(conn, me, state, sess, r).await;
        }
        if id == ids.sb_command_suggestion {
            return self.on_command_suggestion(conn, me, r).await;
        }
        if id == ids.sb_chat {
            return self.on_chat(conn, me, sess, r).await;
        }
        // `ServerCommonPacketListenerImpl.handlePong`: ответ на
        // `ping` сервера; сейчас сервер пингов не шлёт — читаем id.
        if id == ids.sb_pong {
            let _ = r.i32()?;
            return Ok(Flow::Done);
        }
        if id == ids.sb_chat_ack {
            // `LastSeenMessagesValidator.applyOffset`: подписанного
            // чата нет, но смещение подтверждения разбираем.
            let _ = r.var_int()?;
            return Ok(Flow::Done);
        }
        if id == ids.sb_chat_session_update {
            // Без валидатора ключей профиля (`Services`) ваниль
            // тоже игнорирует обновление сессии.
            return Ok(Flow::Done);
        }
        if id == ids.sb_client_tick_end {
            // `handleClientTickEnd`: сброс known movement; наш тик
            // движение игрока не накапливает.
            self.notify_event(Event::ClientTickEnd, me.entry.uuid, String::new);
            return Ok(Flow::Done);
        }
        if id == ids.sb_configuration_acknowledged {
            // Переход в configuration ядро не инициирует.
            return Ok(Flow::Done);
        }
        if id == ids.sb_debug_subscription_request {
            return self.on_debug_subscription_request(r);
        }
        if id == ids.sb_cookie_response {
            return self.on_cookie_response(conn, me, sess, r).await;
        }
        if id == ids.sb_keep_alive {
            return self.on_keep_alive(me, sess, r);
        }
        Ok(Flow::Pass)
    }
}
