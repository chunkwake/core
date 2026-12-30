//! Настройки клиента, правила и служебные пакеты.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Редактор правил.
    pub(super) fn on_set_game_rule(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `handleSetGameRule`: права 2, список (ключ, значение).
        let n = r.var_int()?;
        if self.op_level(uuid) >= 2 && (0..=256).contains(&n) {
            for _ in 0..n {
                // Правило приходит номером из реестра `game_rule`.
                let rule = r.var_int()?;
                let text = r.string(64)?.to_owned();
                let Some(name) = usize::try_from(rule)
                    .ok()
                    .and_then(|i| self.survival.game_rules.get(i))
                else {
                    continue;
                };
                let name = name.strip_prefix("minecraft:").unwrap_or(name);
                let Some(current) = self.vars.rule(name) else {
                    continue;
                };
                let Some(value) = current.parse_like(&text) else {
                    continue;
                };
                let shown = value.render();
                if let Some(old) = self.vars.set_rule(name, value) {
                    if old.render() != shown {
                        self.on_gamerule_changed(name);
                    }
                    // `broadcastGameRuleChangeToOperators`.
                    let message = serde_json::json!({
                        "translate": "commands.gamerule.set",
                        "with": [{"text": name}, {"text": shown}],
                    })
                    .to_string();
                    let packet = text::system_chat_json(ids.system_chat, &message, false);
                    let players: Vec<Uuid> = self
                        .hub
                        .players
                        .lock()
                        .unwrap()
                        .values()
                        .filter(|p| self.op_level(p.entry.uuid) >= 2)
                        .map(|p| p.entry.uuid)
                        .collect();
                    for player in players {
                        self.send_to(player, packet.clone());
                    }
                }
            }
        }
        Ok(Flow::Done)
    }

    /// Вкладка достижений.
    pub(super) async fn on_seen_advancements(
        &self,
        conn: &mut Connection,
        me: &Online,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `handleSeenAdvancements`: только OPENED_TAB;
        // сервер подтверждает вкладку (корень с display).
        let action = r.var_int()?;
        if action == 0
            && let Ok(tab) = r.string(32767)
        {
            let key = tab.strip_prefix("minecraft:").unwrap_or(tab);
            if let Some(index) = self.advancement_index(key) {
                let new_tab = self
                    .survival
                    .advancements
                    .get(index)
                    .filter(|def| def.parent.is_none() && def.display.is_some())
                    .map(|def| format!("minecraft:{}", def.id));
                let changed = {
                    let mut selected = self.selected_tab.lock().unwrap();
                    let old = selected.get(&uuid).cloned();
                    if old == new_tab {
                        false
                    } else {
                        match &new_tab {
                            Some(tab) => {
                                selected.insert(uuid, tab.clone());
                            }
                            None => {
                                selected.remove(&uuid);
                            }
                        }
                        true
                    }
                };
                if changed {
                    conn.send(&play::select_advancements_tab(
                        ids.select_advancements_tab,
                        new_tab.as_deref(),
                    ))
                    .await?;
                }
            }
        }
        Ok(Flow::Done)
    }

    /// Смена сложности.
    pub(super) fn on_change_difficulty(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        // `handleChangeDifficulty`: права 2; при включённой
        // блокировке `MinecraftServer.setDifficulty` ничего не меняет.
        let level = r.u8()?;
        if self.op_level(uuid) >= 2 {
            self.set_difficulty(level, false);
        }
        Ok(Flow::Done)
    }

    /// Блокировка сложности.
    pub(super) fn on_lock_difficulty(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        // `handleLockDifficulty`: тоже уровень прав 2.
        let locked = r.bool()?;
        if self.op_level(uuid) >= 2 {
            self.set_difficulty_locked(locked);
        }
        Ok(Flow::Done)
    }

    /// Смена режима игры.
    pub(super) async fn on_change_game_mode(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        // GameType.STREAM_CODEC читает VarInt.
        let requested = r.var_int()?;
        let mode =
            match game_mode_change(requested, self.op_level(uuid), sess.login.spawn.game_mode) {
                GameModeChange::Denied(mode) => {
                    tracing::warn!(
                        "{} tried to change game mode to {} without required permissions",
                        me.entry.name,
                        GAME_MODES[mode as usize]
                    );
                    return Ok(Flow::Done);
                }
                GameModeChange::Unchanged => return Ok(Flow::Done),
                GameModeChange::Change(mode) => mode,
            };
        if mode == 3 {
            self.wake_player(uuid);
        }
        sess.login.spawn.game_mode = mode;
        state.game_mode = Some(mode);
        sess.survival = matches!(mode, 0 | 2);
        if let Some((feet, _, _)) = self.player_at(uuid) {
            state.vitals.reset_fall(feet);
        }
        self.set_game_mode(conn, uuid, mode, true).await?;
        sess.flying = self.abilities(uuid).flying;
        self.refresh_glide(
            conn,
            me,
            state,
            sess.sneaking,
            sess.flying,
            &mut sess.gliding,
        )
        .await?;
        self.send_health(conn, &state.vitals).await?;
        Ok(Flow::Done)
    }

    /// Канал плагинов.
    pub(super) fn on_custom_payload(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        let channel = r.string(32767)?.to_owned();
        let data = r.remaining();
        if data.len() <= crate::payload::MAX_SERVERBOUND && crate::payload::valid_channel(&channel)
        {
            self.plugin_message(uuid, &channel, data);
        }
        Ok(Flow::Done)
    }

    /// Ответ на набор ресурсов.
    pub(super) fn on_resource_pack(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        let pack = r.uuid()?;
        let action = r.var_int()?;
        // `ServerCommonPacketListenerImpl.handleResourcePackResponse`:
        // статус хранит Java (`PlayerImpl`), событие — плагинам.
        if let Some(hooks) = self.hooks() {
            let _ = hooks.event(Event::ResourcePack, uuid, format!("{pack} {action}"));
        }
        Ok(Flow::Done)
    }

    /// Настройки клиента.
    pub(super) async fn on_client_information(
        &self,
        conn: &mut Connection,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        self.client_options_event(uuid, r.remaining());
        if let Ok(language) = Reader::new(r.remaining()).string(16)
            && let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid)
        {
            language.clone_into(&mut p.locale);
        }
        let info = chunkwake_protocol::configuration::read_client_information(r)?;
        self.client_information(uuid, me.entity_id, &info);
        let want = self.player_view(uuid, info.view_distance);
        if want != sess.r_view && !sess.forced_view {
            sess.r_view = want;
            self.view_radius.fetch_max(sess.r_view, Ordering::Relaxed);
            self.stream_resize(conn, &mut sess.stream, sess.r_view)
                .await?;
            sess.out.clear();
            self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
            if !sess.out.is_empty() {
                conn.send_frames(&sess.out).await?;
            }
        }
        Ok(Flow::Done)
    }

    /// Действие по клику из текста или диалога.
    pub(super) fn on_custom_click_action(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        let action = r.string(32767)?.to_owned();
        self.custom_click_action(uuid, &action);
        Ok(Flow::Done)
    }

    /// Подписки отладки.
    pub(super) fn on_debug_subscription_request(&self, r: &mut Reader<'_>) -> Handled {
        // `RegistryFriendlyByteBuf`: набор из не более 32 id
        // подписок (`ByteBufCodecs.collection(..., 32)`).
        let count = r.var_int()?;
        if !(0..=32).contains(&count) {
            return Err(chunkwake_protocol::ProtocolError::BadLength(count).into());
        }
        for _ in 0..count {
            let _ = r.var_int()?;
        }
        Ok(Flow::Done)
    }

    /// Ответ на запрос cookie.
    pub(super) async fn on_cookie_response(
        &self,
        conn: &mut Connection,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let ids = &self.ids;
        let (key, value) = chunkwake_protocol::play::read_cookie_response(r)?;
        if let Some(at) = sess.cookies_asked.iter().position(|k| *k == key) {
            sess.cookies_asked.swap_remove(at);
            self.sync_player_event(Event::CookieResponse, me.entry.uuid, || {
                let hex = value.map_or_else(
                    || "-".to_owned(),
                    |v| v.iter().map(|b| format!("{b:02x}")).collect(),
                );
                format!("{key} {hex}")
            });
            return Ok(Flow::Pass);
        }
        // `handleCookieResponse`: запросов cookie сервер не
        // слал — как ваниль, рвём соединение.
        conn.send(&text::disconnect_json(
            ids.disconnect,
            r#"{"translate":"multiplayer.disconnect.unexpected_query_response"}"#,
        ))
        .await?;
        conn.flush().await?;
        Ok(Flow::Close)
    }

    /// Ответ на keep-alive.
    pub(super) fn on_keep_alive(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        if sess.pending.is_some_and(|(p, _)| p == r.i64().unwrap_or(0)) {
            // RTT — основа показателя пинга в `/top`.
            if let Some((_, sent)) = sess.pending {
                self.set_ping(uuid, sent.elapsed().as_secs_f32() * 1000.0);
            }
            sess.pending = None;
        }
        Ok(Flow::Pass)
    }
}
