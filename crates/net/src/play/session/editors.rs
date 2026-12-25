//! Редакторы блоков, таблички, книги.

use super::*;

#[own_unit]
impl PlayPlan {
    /// NBT блока для F3+I.
    pub(super) async fn on_block_entity_tag_query(
        &self,
        conn: &mut Connection,
        me: &Online,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `ServerboundBlockEntityTagQueryPacket`: F3+I, только
        // уровень прав 2. Нет блок-сущности — пустой ответ.
        let transaction = r.var_int()?;
        let pos = play::unpack_block_pos(r.i64()?);
        if self.op_level(uuid) >= 2 {
            let bytes = self
                .block_entity(pos)
                .map(|be| chunkwake_world::nbt::write_network(&be.nbt));
            conn.send(&play::tag_query(
                ids.tag_query,
                transaction,
                bytes.as_deref(),
            ))
            .await?;
        }
        Ok(Flow::Done)
    }

    /// NBT сущности для F3+I.
    pub(super) async fn on_entity_tag_query(
        &self,
        conn: &mut Connection,
        me: &Online,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `ServerboundEntityTagQueryPacket`: F3+I, только
        // уровень прав 2. Нет сущности — ответа нет.
        let transaction = r.var_int()?;
        let entity = r.var_int()?;
        if self.op_level(uuid) >= 2 {
            let target = crate::play::commands::access::entity_ref(entity, [0.0; 3], "");
            let mut nbt = self.entity_nbt(&target);
            if !nbt.is_empty() {
                // `Entity.saveWithoutId` не пишет `id`.
                nbt.remove("id");
                let bytes = chunkwake_world::nbt::write_network(&nbt);
                conn.send(&play::tag_query(ids.tag_query, transaction, Some(&bytes)))
                    .await?;
            }
        }
        Ok(Flow::Done)
    }

    /// Текст таблички.
    pub(super) async fn on_sign_update(
        &self,
        me: &Online,
        state: &mut PlayerState,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let u = play::read_sign_update(r)?;
        if !state.vitals.dead {
            self.sign_update(uuid, u).await;
        }
        Ok(Flow::Done)
    }

    /// Книга с пером.
    pub(super) async fn on_edit_book(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let e = play::read_edit_book(r)?;
        if let Some(slot) = self
            .edit_book(
                uuid,
                &me.entry.name,
                &mut state.inv,
                e,
                &mut sess.last_book_tick,
            )
            .await
        {
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
        }
        Ok(Flow::Done)
    }

    /// Редактор командного блока.
    pub(super) async fn on_set_command_block(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `ServerboundSetCommandBlockPacket`: позиция, строка
        // команды, режим (`SEQUENCE`/`AUTO`/`REDSTONE`) и байт
        // флагов `TrackOutput|Conditional|Automatic`.
        let pos = play::unpack_block_pos(r.i64()?);
        let command = r.string(32767)?.to_owned();
        let mode = r.var_int()?;
        let flags = r.u8()?;
        let track = flags & 1 != 0;
        let conditional = flags & 2 != 0;
        let automatic = flags & 4 != 0;
        if state.vitals.dead
            || !command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode)
        {
            let msg = serde_json::json!({"translate": "advMode.notAllowed"});
            conn.send(&text::system_chat_json(
                ids.system_chat,
                &msg.to_string(),
                false,
            ))
            .await?;
            return Ok(Flow::Done);
        }
        if self.apply_set_command_block(pos, &command, track, conditional, automatic, mode)
            && !command.is_empty()
        {
            let key = if self.vars.flag("command_blocks_work") {
                "advMode.setCommand.success"
            } else {
                "advMode.setCommand.disabled"
            };
            let msg = serde_json::json!({
                "translate": key,
                "with": [{"text": command}],
            });
            conn.send(&text::system_chat_json(
                ids.system_chat,
                &msg.to_string(),
                false,
            ))
            .await?;
        }
        Ok(Flow::Done)
    }

    /// Редактор блока-пазла.
    pub(super) fn on_set_jigsaw_block(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let update = play::read_set_jigsaw_block(r)?;
        if command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode) {
            self.apply_set_jigsaw_block(&update);
        }
        Ok(Flow::Done)
    }

    /// Сборка из блока-пазла.
    pub(super) fn on_jigsaw_generate(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let update = play::read_jigsaw_generate(r)?;
        if command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode) {
            self.apply_jigsaw_generate(&update);
        }
        Ok(Flow::Done)
    }

    /// Редактор структурного блока.
    pub(super) fn on_set_structure_block(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let update = play::read_set_structure_block(r)?;
        if command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode) {
            self.apply_set_structure_block(&update, uuid);
        }
        Ok(Flow::Done)
    }

    /// Редактор тестового блока.
    pub(super) fn on_set_test_block(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let update = play::read_set_test_block(r)?;
        if command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode) {
            self.apply_set_test_block(&update);
        }
        Ok(Flow::Done)
    }

    /// Действие блока теста.
    pub(super) fn on_test_instance_block_action(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let update = play::read_test_instance_block_action(r)?;
        if command_blocks::can_use_game_master_blocks(self, uuid, sess.login.spawn.game_mode) {
            self.apply_test_instance_block_action(&update, uuid);
        }
        Ok(Flow::Done)
    }

    /// Редактор командной вагонетки.
    pub(super) async fn on_set_command_minecart(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let entity = r.var_int()?;
        let command = r.string(32767)?.trim_start_matches('/').to_owned();
        let track = r.bool()?;
        if (self.op_level(uuid) >= 2 || sess.login.spawn.game_mode == 1)
            && !state.vitals.dead
            && let Some(packets) = self.set_command_minecart(entity, command, track)
        {
            for packet in packets {
                conn.send(&packet).await?;
            }
        }
        Ok(Flow::Done)
    }
}
