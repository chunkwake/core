//! Жизнь соединения: вход, цикл, выход, ограничение пакетов.

use super::*;

/// Paper `packet-limiter.all-packets`: средняя частота входящих пакетов за 7 с
/// не выше 500 в секунду, иначе кик `disconnect.exceeded_packet_rate`.
/// Считается по секундным корзинам: дёшево и без очереди меток времени.
#[derive(Default)]
pub(super) struct PacketRate {
    pub(super) buckets: [u32; PACKET_RATE_WINDOW],
    /// Секунда (от `start`) последней записи.
    pub(super) second: u64,
    pub(super) start: Option<Instant>,
}

pub(super) const PACKET_RATE_WINDOW: usize = 7;

pub(super) const PACKET_RATE_MAX: u32 = 500;

#[chunkwake_units::own_unit]
impl PacketRate {
    pub(super) fn allow(&mut self, now: Instant) -> bool {
        let start = *self.start.get_or_insert(now);
        let second = now.duration_since(start).as_secs();
        // Прошедшие секунды обнуляют свои корзины (не больше окна).
        let gap = second
            .saturating_sub(self.second)
            .min(PACKET_RATE_WINDOW as u64);
        for s in 1..=gap {
            self.buckets[((self.second + s) % PACKET_RATE_WINDOW as u64) as usize] = 0;
        }
        self.second = second;
        self.buckets[(second % PACKET_RATE_WINDOW as u64) as usize] += 1;
        let total: u32 = self.buckets.iter().sum();
        total <= PACKET_RATE_MAX * PACKET_RATE_WINDOW as u32
    }
}

/// `tryHandleChat` + `detectRateSpam`: недопустимый символ
/// (`StringUtil.isAllowedChatCharacter`: не `§`, не управляющий, не DEL) или
/// превышение `chatSpamThrottler` — причина кика (JSON), иначе `None`.
pub(super) fn chat_violation(line: &str, spam: &mut i32, op: bool) -> Option<&'static str> {
    if line
        .chars()
        .any(|c| c == '\u{a7}' || c < ' ' || c == '\u{7f}')
    {
        return Some(r#"{"translate":"multiplayer.disconnect.illegal_characters"}"#);
    }
    *spam += 20;
    (*spam >= 200 && !op).then_some(r#"{"translate":"disconnect.spam"}"#)
}

/// `ServerGamePacketListenerImpl.dropSpamThrottler`: `TickThrottler(20, 1480)`.
///
/// Клиент в креативе может прислать пачку пакетов с выбросом предметов;
/// без счётчика каждый пакет создавал сущность, которую сервер тикает и
/// рассылает. Ваниль разрешает всплеск и затем примерно один выброс в тик.
#[derive(Default)]
pub(super) struct CreativeDropThrottle {
    pub(super) count: i32,
    pub(super) tick: u64,
}

#[chunkwake_units::own_unit]
impl CreativeDropThrottle {
    pub(super) const INCREMENT: i32 = 20;
    pub(super) const THRESHOLD: i32 = 1480;

    pub(super) fn allow(&mut self, tick: u64) -> bool {
        let elapsed = tick.saturating_sub(self.tick).min(i32::MAX as u64) as i32;
        self.count = (self.count - elapsed).max(0);
        self.tick = tick;
        if self.count >= Self::THRESHOLD {
            return false;
        }
        self.count += Self::INCREMENT;
        true
    }
}

#[own_unit]
impl PlayPlan {
    /// Игрок перешёл в другой чанк: выгружаем ушедшие из радиуса, шлём новые.
    /// Сессия игрока: вход в таб-лист и мир, игра, выход с оповещением остальных.
    pub async fn run(&self, player: &LoggedIn, conn: &mut Connection) -> Result<(), NetError> {
        let mut player = player.clone();
        loop {
            self.play_session(&player, conn).await?;
            // `reenterConfiguration()`: вышли из мира, соединение живёт.
            if !self.reenter_configuration(&mut player, conn).await? {
                return Ok(());
            }
        }
    }

    async fn play_session(&self, player: &LoggedIn, conn: &mut Connection) -> Result<(), NetError> {
        let ids = self.ids;
        // Тот же профиль уже в игре — как `PlayerList.disconnectAllPlayersWithProfile`:
        // старую сессию выгоняем и ждём, пока она сохранится. Без этого две
        // сессии делили одно сохранение (дюп предметов), а первая вышедшая
        // стирала из списков вторую.
        const DUPLICATE_LOGIN: &str = r#"{"translate":"multiplayer.disconnect.duplicate_login"}"#;
        if !self.evict_session(player.uuid, DUPLICATE_LOGIN).await {
            conn.send(&text::disconnect_json(ids.disconnect, DUPLICATE_LOGIN))
                .await?;
            conn.flush().await?;
            return Ok(());
        }
        // Сохранённый игрок: позиция, инвентарь, здоровье. Погибший — заново на спавне.
        // Свежий снимок в памяти (вышел и зашёл до автосохранения) важнее файла.
        let pending = self.player_saves.lock().unwrap().get(&player.uuid).cloned();
        let loaded = pending.or_else(|| {
            self.players_source
                .get()
                .and_then(|s| s.load_player(player.uuid))
        });
        if let Some(at) = loaded.as_ref().and_then(|s| s.last_death.clone()) {
            self.last_deaths.lock().unwrap().insert(player.uuid, at);
        }
        if let Some(at) = loaded.as_ref().and_then(|s| s.raid_omen_position) {
            self.raid_omen_pos.lock().unwrap().insert(player.uuid, at);
        }
        let warned = loaded.as_ref().map(|s| s.warden_tracker);
        self.warden_trackers.lock().unwrap().insert(
            player.uuid,
            shrieker::WardenTracker::load(warned.unwrap_or_default()),
        );
        if loaded.as_ref().is_some_and(|s| s.seen_credits) {
            self.seen_credits.lock().unwrap().insert(player.uuid);
        }
        if let Some(c) = loaded.as_ref().and_then(|s| s.bukkit_values.clone()) {
            self.bukkit_values.lock().unwrap().insert(player.uuid, c);
        }
        self.load_shoulders(
            player.uuid,
            loaded
                .as_ref()
                .map(|s| s.shoulders.clone())
                .unwrap_or_default(),
        );
        self.load_attributes(
            player.uuid,
            loaded.as_ref().map_or(&[][..], |s| s.attributes.as_slice()),
        );
        match loaded.as_ref().and_then(|s| s.root_vehicle.clone()) {
            Some(c) => self.root_vehicles.lock().unwrap().insert(player.uuid, c),
            None => self.root_vehicles.lock().unwrap().remove(&player.uuid),
        };
        self.load_stats(
            player.uuid,
            loaded.as_ref().map(|s| s.stats.clone()).unwrap_or_default(),
        );
        self.load_advancement_progress(
            player.uuid,
            loaded
                .as_ref()
                .map(|s| s.advancements.clone())
                .unwrap_or_default(),
        );
        let (known, highlight, settings) = loaded
            .as_ref()
            .map(|s| {
                (
                    s.recipes.clone(),
                    s.recipes_highlight.clone(),
                    s.recipe_book_settings,
                )
            })
            .unwrap_or_default();
        self.load_recipe_book(player.uuid, known, highlight, settings);
        if let Some(save) = loaded.as_ref()
            && let Some(pos) = save.spawn
        {
            // Измерение, которого на сервере нет, — как у ванили
            // `getDimensionOrDefault`: точка остаётся, но ведёт на спавн мира.
            let dim = save
                .spawn_dimension
                .as_deref()
                .map_or(Some(Dimension::Overworld), Dimension::from_key);
            if let Some(dim) = dim {
                self.spawn_points.lock().unwrap().insert(
                    player.uuid,
                    Some(SpawnPoint {
                        dim,
                        pos,
                        angle: save.spawn_angle,
                        forced: save.spawn_forced,
                    }),
                );
            }
        }
        let dead_save = loaded.as_ref().is_some_and(|s| s.health <= 0.0);
        // Измерение сохранения, если оно есть на сервере; погибший — на спавне.
        let newcomer = loaded.is_none();
        let mut start_dim = loaded
            .as_ref()
            .filter(|s| s.health > 0.0)
            .and_then(|s| s.dimension.as_deref())
            .and_then(Dimension::from_key)
            .filter(|d| self.dims.contains_key(d))
            .unwrap_or(Dimension::Overworld);
        let save = loaded.filter(|s| s.health > 0.0 && s.pos.iter().all(|c| c.is_finite()));
        let (mut pos, mut yaw, mut pitch) = save.as_ref().map_or(
            (
                if dead_save {
                    self.respawn_position(player.uuid)
                } else {
                    self.spawn
                },
                0.0,
                0.0,
            ),
            |s| (s.pos, s.yaw, s.pitch),
        );
        if let Some((dim, at)) =
            self.initial_spawn_event(player.uuid, start_dim, pos, yaw, pitch, newcomer)
        {
            start_dim = dim;
            pos = [at[0], at[1], at[2]];
            (yaw, pitch) = (at[3] as f32, at[4] as f32);
        }
        let mut state = save.as_ref().map(PlayerState::restore).unwrap_or_default();
        if state.ender.len() < survival::ENDER_SLOTS {
            state.ender.resize(survival::ENDER_SLOTS, None);
        }
        self.open_ender(player.uuid, &state.ender);
        let game_mode = *state.game_mode.get_or_insert(self.login.spawn.game_mode);
        // Конструктор `ServerGamePacketListenerImpl` вызывает
        // `restartClientLoadTimerAfterRespawn`: на входе клиент тоже не
        // загружен, пока не придёт `player_loaded` или не истекут 60 тиков.
        self.set_client_loading(player.uuid, Some(CLIENT_LOADED_TIMEOUT));
        self.load_abilities(
            player.uuid,
            save.as_ref().and_then(|s| s.abilities),
            game_mode,
        );
        let me = Online {
            entry: PlayerEntry {
                uuid: player.uuid,
                name: player.name.clone(),
                properties: player.properties.clone(),
                game_mode: game_mode as i32,
                latency_ms: 0,
                show_hat: player.client.shows_hat(),
                display_name: None,
                list_order: 0,
            },
            entity_id: self.next_entity_id.fetch_add(1, Ordering::Relaxed),
            pos,
            known_from: pos,
            known_motion: [0.0; 3],
            yaw,
            pitch,
            base: play::quantize(pos),
            moves: 0,
            dirty: false,
            rotated: false,
            on_ground: true,
            plugin_flags: 0,
            shown: 0,
            pose: 0,
            gliding: false,
            burning: false,
            sleeping: None,
            sleep_timer: 0,
            model: [player.client.main_hand, player.client.skin_parts],
            view_distance: player.client.view_distance,
            text_filtering: player.client.text_filtering,
            locale: player.locale.clone(),
            brand: player.brand.clone(),
            gear: Default::default(),
            riding: false,
            collects: true,
            dimension: start_dim,
        };
        let uuid = me.entry.uuid;
        if start_dim != Dimension::Overworld {
            // Тик идёт в мире последнего вошедшего туда, как при переходе.
            self.active.store(start_dim.slot(), Ordering::Release);
        }
        // Подписка до вставки в список: ни одно событие после снимка не теряется.
        let rx = self.hub.tx.subscribe();
        let others: Vec<EntityRef> = {
            let mut players = self.hub.players.lock().unwrap();
            let others = players.values().map(Online::at).collect();
            players.insert(uuid, me.clone());
            others
        };
        self.announce_locator(uuid);
        // Игрок — работа для тика: без этого мир без плагинов и сущностей
        // оставался в простое, и не тикали ни порталы, ни огонь, ни мобы.
        self.mark_work();
        self.hub.send_entity(
            Some(uuid),
            play::player_info_add(ids.player_info_update, std::slice::from_ref(&me.entry)),
            Some(EntityEvent::Info(me.entity_id)),
        );
        // Спавн каждый получатель строит сам, если новичок в его зоне видимости.
        if self.hooks().is_none() {
            self.hub
                .send_entity(Some(uuid), Vec::new(), Some(EntityEvent::At(me.at())));
        }
        self.publish_live(uuid, &state, game_mode);
        // Канал команд — до `PlayerJoinEvent`: плагин может сразу слать
        // игроку сообщения канала (`minecraft:register`), они ждут в очереди.
        let (control_tx, controls) = tokio::sync::mpsc::unbounded_channel();
        self.controls.lock().unwrap().insert(uuid, control_tx);
        match self.hooks() {
            Some(h) => h.join(uuid, &me.entry.name),
            None => self.hub.send(
                None,
                play::system_chat(
                    ids.system_chat,
                    &format!("{} joined the game", me.entry.name),
                    false,
                ),
            ),
        }
        if !player.channels.is_empty() {
            let names = player.channels.join("\0");
            self.plugin_message(uuid, "minecraft:register", names.as_bytes());
        }

        if self.shutting_down.load(Ordering::Acquire) {
            let _ = self
                .controls
                .lock()
                .unwrap()
                .get(&uuid)
                .unwrap()
                .send(Control::Shutdown);
        }
        let result = SESSION_DIM
            .scope(
                std::cell::Cell::new(start_dim),
                self.session(conn, rx, controls, &me, &others, &mut state),
            )
            .await;
        self.forget_prepared(uuid);
        // Команда плагина могла снова уложить или открыть блок.
        self.release_viewer(uuid);
        self.wake_now(uuid);
        self.controls.lock().unwrap().remove(&uuid);
        self.idle.lock().unwrap().remove(&uuid);
        self.live.lock().unwrap().remove(&uuid);
        self.live_pending.lock().unwrap().remove(&uuid);
        // Соединение закрыто: таймеры и `lastHurt` больше не нужны. Без этого
        // умерший и вышедший игрок навсегда оставался в `client_loading`
        // (`i64::MAX` никогда не истекает).
        self.client_loading.lock().unwrap().remove(uuid);
        self.mob_hits.lock().unwrap().remove(&uuid);
        self.mob_strikes.lock().unwrap().remove(&uuid);
        // Срок кулдауна портала без игрока никого не ограничивает (в ванили
        // `portalCooldown` живёт в сущности игрока и не сохраняется).
        self.portal_cooldown.lock().unwrap().remove(&uuid);
        self.item_use_cooldown.lock().unwrap().remove(&uuid);
        self.using.lock().unwrap().remove(&uuid);
        // `PlayerList.remove`: лодка или вагонетка, где игрок единственный пассажир, уходит
        // с ним в `RootVehicle` и вернётся при входе.
        let quit_dim = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.dimension);
        if let Some(dim) = quit_dim
            && !state.vitals.dead
            && let Some(root) = with_dim(dim, || {
                self.stash_root_boat(uuid)
                    .or_else(|| self.stash_root_cart(uuid))
            })
        {
            self.root_vehicles.lock().unwrap().insert(uuid, root);
        }
        // Немедленно запрашиваем автосохранение, оставляя снимок до подтверждения записи.
        self.snapshot(uuid, &state);
        self.root_vehicles.lock().unwrap().remove(&uuid);
        self.shoulders.lock().unwrap().remove(&uuid);
        self.forget_prefs(uuid);
        if let Some(source) = self.players_source.get() {
            source.schedule_save();
        }

        // Вышел из лодки: она остаётся на месте пустой.
        let left_in = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.dimension);
        if let Some(dim) = left_in {
            with_dim(dim, || {
                self.leave_boat(uuid, 0.0);
                self.leave_minecart(uuid);
                self.leave_cushion(uuid);
                self.leave_loose(uuid);
            });
        }
        if let Some(dim) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|player| player.dimension)
        {
            self.silence_locator(uuid, dim);
        }
        self.hub.players.lock().unwrap().remove(&uuid);
        self.clear_trading_player(uuid);
        self.forget_stats(uuid);
        self.forget_advancements(uuid);
        self.forget_recipe_book(uuid);
        self.forget_ping(uuid);
        self.forget_board(uuid);
        self.hub.send_entity(
            None,
            play::remove_entities(ids.remove_entities, &[me.entity_id]),
            Some(EntityEvent::Gone(me.entity_id)),
        );
        self.hub.visibility.forget(uuid, me.entity_id);
        self.hub.send(
            None,
            play::player_info_remove(ids.player_info_remove, &[uuid]),
        );
        // С плагинами о выходе уже сказал `PlayerQuitEvent` (`farewell`).
        if self.hooks().is_none() {
            self.hub.send(
                None,
                play::system_chat(
                    ids.system_chat,
                    &format!("{} left the game", me.entry.name),
                    false,
                ),
            );
        }
        result
    }
}

#[cfg(test)]
mod creative_drop_tests {
    use super::CreativeDropThrottle;

    #[test]
    fn burst_then_one_per_tick() {
        let mut throttle = CreativeDropThrottle::default();
        for _ in 0..74 {
            assert!(throttle.allow(0));
        }
        assert!(!throttle.allow(0), "всплеск ограничен");
        // Каждый тик снимает один шаг; после всплеска — примерно один выброс
        // в тик, второй в том же тике снова ждёт.
        assert!(throttle.allow(1));
        assert!(!throttle.allow(1));
        assert!(throttle.allow(21));
    }
}
