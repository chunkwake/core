//! Сессия игрока: вход, цикл событий и состояние между ними.
//!
//! Обработчики разложены по файлам `session/`; каждый — отдельная `async fn`,
//! чтобы правка одного не пересобирала остальные.

use super::*;

mod attack;
mod chat;
mod control;
mod editors;
mod interact;
mod movement;
mod packets;
mod place;
mod settings;
mod tick;
mod use_item;
mod use_on;
mod use_on_cauldron;
mod use_on_item;
mod use_on_vault;
mod window;

/// Что делать циклу сессии после обработчика.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Flow {
    /// Обработчик не взял событие: очередь следующего.
    Pass,
    /// Событие обработано.
    Done,
    /// Соединение закрыть без ошибки.
    Close,
}

pub(super) type Handled = Result<Flow, NetError>;

/// Вместо номера снаряда в `Control::AfterShot`: ранил удар, а не снаряд.
pub(super) const MELEE: i32 = i32::MIN;

/// Состояние сессии между пакетами и тиками. Живёт в задаче игрока, без замков.
pub(super) struct Session {
    pub(super) login: Login,
    /// `ChunkMap.getPlayerViewDistance`: запрос клиента в пределах 2..обзор сервера.
    pub(super) r_view: i32,
    /// `Player.setViewDistance`: настройка клиента больше не меняет радиус.
    pub(super) forced_view: bool,
    pub(super) center: (i32, i32),
    pub(super) stream: stream::ChunkStream,
    pub(super) visible: FastSet<i32>,
    pub(super) out: Vec<u8>,
    /// Keep-alive: шлём раз в 15 с, ответ ждём не дольше 30 с.
    /// `/setidletimeout`: минуты без действий игрока. Ноль — без таймаута.
    pub(super) last_action: Arc<AtomicU64>,
    /// Paper `lastBookTick`: с момента входа.
    pub(super) last_book_tick: u64,
    /// Выживание: инвентарь, здоровье. Креатив (1) и наблюдатель (3) урона не получают.
    pub(super) survival: bool,
    pub(super) saved_ticks: u32,
    /// `takeXpDelay`: сферы — не чаще раза в 2 тика.
    pub(super) xp_delay: u32,
    pub(super) last_void: Option<Instant>,
    pub(super) teleport_id: i32,
    /// `awaitingTeleport`: последний подтверждённый клиентом телепорт. Пока
    /// он не догнал `teleport_id`, движения клиента — из старой точки
    /// (а после портала — из старого мира) и отбрасываются, как у ванили.
    pub(super) acked_teleport: i32,
    /// Paper `lastPosX/Y/Z`, `lastYaw/Pitch`: место последнего `PlayerMoveEvent`.
    pub(super) event_pose: movement::EventPose,
    /// `player.getDeltaMovement().lengthSqr()` для проверки «moved too
    /// quickly»: квадрат скорости, которую задал сервер (взрыв, заряд
    /// ветра), с затуханием по тикам. Своё движение клиента сюда не входит.
    pub(super) impulse2: f64,
    /// `chatSpamThrottler` (`TickThrottler(20, 200)`): +20 за сообщение или
    /// команду, −1 за тик; на 200 не-оператора выкидывает `disconnect.spam`.
    pub(super) chat_spam: i32,
    pub(super) packet_rate: PacketRate,
    /// Измерение, в котором клиент сейчас (последний `respawn`).
    pub(super) client_dim: Dimension,
    /// Поедание: слот, id предмета, компоненты, еда и момент окончания.
    pub(super) eating: Option<(usize, i32, u32, chunkwake_data::world::Food, Instant)>,
    /// Сколько тиков оставалось есть или пить в прошлый тик.
    pub(super) chewed: i32,
    /// Снаряд, который ранил последним ударом (`Control::AfterShot`).
    pub(super) wounded_by: Option<i32>,
    pub(super) drawing: Option<(usize, u64)>,
    /// `SpyglassItem`: подзорная труба используется (для `using_item`).
    pub(super) spyglass: Option<usize>,
    /// Тик, на котором рог в [`Self::spyglass`] доиграет.
    pub(super) horn_ends: Option<u64>,
    /// `BrushItem`: щётка и текущий brushable-блок.
    pub(super) brush_use: Option<BrushUse>,
    /// Питьё зелья: слот, предмет, компоненты и момент окончания.
    pub(super) drinking: Option<(usize, i32, u32, Instant)>,
    /// `Entity.setPose(pose, true)` плагина.
    pub(super) fixed_pose: Option<u8>,
    /// Ключи cookie, которые плагин запросил и клиент ещё не ответил.
    pub(super) cookies_asked: Vec<String>,
    /// `BundleItem`: удержание выбрасывает стопки из мешка.
    pub(super) bundle_use: Option<bundles::Hold>,
    /// Копьё в режиме удержания (`KineticWeapon`).
    pub(super) spear_use: Option<SpearUse>,
    /// Трезубец: заряд броска (`TridentItem.releaseUsing`, порог 10 тиков).
    pub(super) trident_use: Option<(usize, i32, u32, u64)>,
    /// Открытое окно (сундук, верстак) и счётчик номеров окон.
    pub(super) window: Option<Window>,
    pub(super) next_window: i32,
    /// Шифт из `player_input` (`isSecondaryUseActive`).
    pub(super) sneaking: bool,
    pub(super) jumping: bool,
    pub(super) was_sleeping: bool,
    pub(super) watch: player_events::Watch,
    /// Полёт на элитрах. Клиент включает его сам и гасит только по метаданным.
    pub(super) gliding: bool,
    /// `LivingEntity.swingState` игрока и момент последнего пересчёта его тиков.
    pub(super) swing: (crate::swing::SwingState, Instant),
    /// Сидит в лодке: клиент шлёт `move_vehicle` вместо своей позиции.
    pub(super) in_boat: bool,
    /// Верхом на мобе: id лошади; позицию задаёт `move_vehicle`.
    pub(super) in_horse: Option<i32>,
    /// Сидит в вагонетке или на подушке: место задаёт сервер, клиент шлёт
    /// только поворот и клавиши.
    pub(super) in_cart: bool,
    /// `fallFlyTicks`: тики текущего полёта на элитрах.
    pub(super) fall_fly_ticks: u32,
    /// Креатив/наблюдатель: клиент шлёт `player_abilities`, пока бит включён элитры нельзя.
    pub(super) flying: bool,
    pub(super) pending: Option<(i64, Instant)>,
    /// Атрибуты от чар снаряжения, последние отправленные клиенту,
    /// и шесть слотов (предмет, extra), по которым карта не пересчитывается.
    pub(super) ench_attrs: std::collections::BTreeMap<String, Vec<(String, f64, i32)>>,
    pub(super) ench_gear: [(i32, u32); 6],
    pub(super) attribute_seen: u64,
    pub(super) effects_seen: Vec<(i32, u8)>,
    /// Ломка (`ServerPlayerGameMode`): тики сессии, текущий блок и отложенная
    /// ломка (клиент закончил раньше, чем позволяет прогресс).
    pub(super) game_ticks: u64,
    pub(super) creative_drops: CreativeDropThrottle,
    pub(super) environment: crate::environment::State,
    pub(super) burning_visual: bool,
    pub(super) last_environment_pos: [f64; 3],
    /// Пройденный путь: когда звучит следующий шаг.
    pub(super) stride: crate::mobs::steps::Stride,
    /// Снаряжение, которое уже видят остальные.
    pub(super) gear: Outfit,
    /// Рассылки потеряны; повторить вид можно с тика `resync_after`.
    pub(super) lagged: bool,
    pub(super) resync_after: u64,
    pub(super) digging: Option<([i32; 3], u64)>,
    /// Грань, по которой бьют (`destroyDirection`).
    pub(super) dig_face: u8,
    pub(super) delayed: Option<([i32; 3], u64)>,
    /// Трещины, которые видят другие игроки (`destroyBlockProgress`).
    pub(super) crack: Option<([i32; 3], i8)>,
}

#[own_unit]
impl Session {
    /// Сервер сам разогнал игрока на `v`: проверка «moved too quickly» учтёт это.
    pub(super) fn allow_impulse(&mut self, v: [f64; 3]) {
        let speed = self.impulse2.sqrt() + (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        self.impulse2 = speed * speed;
    }
}

#[own_unit]
impl PlayPlan {
    /// Вход в мир: от `login` до инвентаря и эффектов — и начальное состояние сессии.
    async fn open_session(
        &self,
        conn: &mut Connection,
        me: &Online,
        others: &[EntityRef],
        state: &mut PlayerState,
    ) -> Result<Session, NetError> {
        let ids = self.ids;
        let uuid = me.entry.uuid;
        let mut login = self.login.clone();
        // Три правила вшиты в `login` и больше этим пакетом не едут.
        login.reduced_debug_info = self.rule_flag("reduced_debug_info");
        login.show_death_screen = !self.rule_flag("immediate_respawn");
        login.limited_crafting = self.rule_flag("limited_crafting");
        // Вход сразу в измерение сохранения.
        login.spawn = self.dimension_spawn(uuid, self.active_dim(), &login);
        login.entity_id = me.entity_id;
        login.spawn.game_mode = state.game_mode.unwrap_or(login.spawn.game_mode);
        conn.send(&play::login(ids.login, &login)).await?;
        if let Some(packet) = self.full_advancement_packet(uuid) {
            conn.send(&packet).await?;
        }
        conn.send(&self.stonecutter_recipes_packet()).await?;
        for packet in self.recipe_book_initial(uuid) {
            conn.send(&packet).await?;
        }
        // Спавн и граница — до чанков: Xaero по ним выбирает мир и включает
        // локальную карту. Без спавна тайлы так и не пишутся.
        self.send_map_markers(conn).await?;
        for packet in self.join_board_packets(uuid) {
            conn.send(&packet).await?;
        }
        for packet in self.joined_packets(uuid) {
            conn.send(&packet).await?;
        }
        conn.send(&self.abilities_packet(uuid, login.spawn.game_mode))
            .await?;
        conn.send(&self.time_packet_for(uuid)).await?;
        // `PlayerList.sendLevelInfo`: о ясной погоде клиент не слышит.
        self.send_rain(conn).await?;
        conn.send(&play::change_difficulty(
            ids.change_difficulty,
            self.difficulty().id(),
            self.survival.difficulty_locked.load(Ordering::Relaxed),
        ))
        .await?;
        let level = self.op_level(uuid);
        conn.send(&self.commands_packet(uuid, level)).await?;
        conn.send(&permission_event(ids.entity_event, me.entity_id, level))
            .await?;
        // `PlayerList.placeNewPlayer`: место раньше `sendLevelInfo`.
        conn.send(&play::player_position(
            ids.player_position,
            1,
            me.pos,
            me.yaw,
            me.pitch,
        ))
        .await?;
        conn.send(&play::game_event(
            ids.game_event,
            game_event::LEVEL_CHUNKS_LOAD_START,
            0.0,
        ))
        .await?;

        let (cx, cz) = (
            (me.pos[0].floor() as i32) >> 4,
            (me.pos[2].floor() as i32) >> 4,
        );
        let r_view = self.player_view(uuid, me.view_distance);
        self.view_radius.fetch_max(r_view, Ordering::Relaxed);
        let center = (cx, cz);
        let mut stream = stream::ChunkStream::new(center, r_view);
        stream.viewer = uuid;
        stream.pos = me.pos;
        self.stream_start(conn, &mut stream).await?;
        // Таб-лист — все игроки; сущности — только в зоне видимости.
        self.send_tab(conn, uuid, &mut stream).await?;
        let mut visible: FastSet<i32> = FastSet::default();
        let mut out: Vec<u8> = Vec::new();
        let dim = self.active_dim();
        for e in others
            .iter()
            // С плагинами соседей покажет первый тик слежения, как в Paper:
            // `PlayerJoinEvent` успевает скрыть кого надо.
            .filter(|_| self.hooks().is_none())
            .filter(|e| e.dim == dim && stream.sees(e.pos, PLAYER_TRACKING_RANGE))
        {
            if !stream.introduced.contains(&e.entity_id) {
                continue;
            }
            out.extend(self.spawn_frame(e, me.entry.uuid));
            visible.insert(e.entity_id);
            if let Some(p) = self.hub.players.lock().unwrap().get_mut(&e.uuid) {
                p.resync();
            }
        }
        if !out.is_empty() {
            conn.send_frames(&out).await?;
        }

        let last_action = self.idle_clock(uuid);
        let last_book_tick = self.server_ticks.load(Ordering::Relaxed);
        let survival = matches!(login.spawn.game_mode, 0 | 2);
        state.vitals.reset_fall(me.pos);
        let client_dim =
            Dimension::from_key(&login.spawn.dimension).unwrap_or(Dimension::Overworld);
        let mut in_boat = false;
        let mut in_cart = false;
        let root = self.root_vehicles.lock().unwrap().remove(&uuid);
        if let Some(root) = root
            && !state.vitals.dead
        {
            if self.restore_root_boat(uuid, me.entity_id, &root) {
                in_boat = true;
            } else if self.restore_root_cart(uuid, me.entity_id, &root) {
                in_cart = true;
            }
        }
        let flying = self.abilities(uuid).flying;
        self.send_inventory(conn, &mut state.inv).await?;
        // Выбранная ячейка из сохранения: иначе клиент держит 0-ю, а сервер другую.
        conn.send(&chunkwake_protocol::inventory::set_held_slot(
            ids.set_held_slot,
            state.inv.selected as i32,
        ))
        .await?;
        if let Some(model) = self.own_model(uuid) {
            conn.send(&model).await?;
        }
        if let Some(parrots) = self.shoulder_packet(uuid, me.entity_id) {
            conn.send(&parrots).await?;
        }
        self.send_health(conn, &state.vitals).await?;
        self.send_xp(conn, me.entity_id, &state.xp).await?;
        let mut motion = 0u8;
        for e in &state.vitals.effects {
            conn.send(&chunkwake_protocol::inventory::update_mob_effect(
                ids.update_mob_effect,
                me.entity_id,
                e.id,
                e.amplifier as i32,
                e.duration,
                e.flags(),
            ))
            .await?;
            motion |= self.motion_mask(e.id);
        }
        self.sync_motion(conn, me.entry.uuid, me.entity_id, &state.vitals, motion)
            .await?;
        Ok(Session {
            login,
            r_view,
            forced_view: false,
            center,
            stream,
            visible,
            out,
            last_action,
            last_book_tick,
            survival,
            saved_ticks: 0,
            xp_delay: 0,
            last_void: None,
            teleport_id: 1,
            acked_teleport: 0,
            event_pose: Default::default(),
            impulse2: 0.0,
            chat_spam: 0,
            packet_rate: PacketRate::default(),
            client_dim,
            eating: None,
            chewed: 0,
            wounded_by: None,
            drawing: None,
            spyglass: None,
            horn_ends: None,
            brush_use: None,
            drinking: None,
            fixed_pose: None,
            cookies_asked: Vec::new(),
            bundle_use: None,
            spear_use: None,
            trident_use: None,
            window: None,
            next_window: 0,
            sneaking: false,
            jumping: false,
            was_sleeping: false,
            watch: player_events::Watch::default(),
            gliding: false,
            swing: (crate::swing::SwingState::default(), Instant::now()),
            in_boat,
            in_horse: None,
            in_cart,
            fall_fly_ticks: 0,
            flying,
            pending: None,
            ench_attrs: Default::default(),
            ench_gear: [(-1, 0); 6],
            attribute_seen: u64::MAX,
            effects_seen: Vec::new(),
            game_ticks: 0,
            creative_drops: CreativeDropThrottle::default(),
            environment: crate::environment::State::default(),
            burning_visual: false,
            last_environment_pos: me.pos,
            stride: Default::default(),
            gear: Outfit::default(),
            lagged: false,
            resync_after: 0,
            digging: None,
            dig_face: 0,
            delayed: None,
            crack: None,
        })
    }

    /// Раз в `KEEP_ALIVE_INTERVAL`: новый keep-alive и `/setidletimeout`.
    async fn on_keep_alive_timer(&self, conn: &mut Connection, sess: &mut Session) -> Handled {
        let ids = &self.ids;
        // Как в ваниле: новый keep-alive только после ответа на предыдущий.
        match sess.pending {
            Some((_, sent)) if sent.elapsed() > KEEP_ALIVE_TIMEOUT => {
                return Err(NetError::Timeout);
            }
            Some(_) => {}
            None => {
                let payload = rand::random::<i64>();
                conn.send(&play::keep_alive(ids.keep_alive, payload))
                    .await?;
                sess.pending = Some((payload, Instant::now()));
            }
        }
        let idle = self.vars.idle_timeout();
        if idle > 0 && self.idle_for(&sess.last_action) > Duration::from_secs(idle as u64 * 60) {
            conn.send(&text::disconnect_json(
                ids.disconnect,
                r#"{"translate":"multiplayer.disconnect.idling"}"#,
            ))
            .await?;
            conn.flush().await?;
            return Ok(Flow::Close);
        }
        Ok(Flow::Pass)
    }

    /// Сессия игрока: события по одному, в порядке очереди.
    pub(super) async fn session(
        &self,
        conn: &mut Connection,
        mut rx: broadcast::Receiver<Broadcast>,
        mut controls: tokio::sync::mpsc::UnboundedReceiver<Control>,
        me: &Online,
        others: &[EntityRef],
        state: &mut PlayerState,
    ) -> Result<(), NetError> {
        let mut sess = match self.open_session(conn, me, others, state).await {
            Ok(sess) => sess,
            Err(e) => {
                self.plugins_quit(me.entry.uuid).await;
                return Err(e);
            }
        };
        let result = self
            .session_loop(conn, &mut rx, &mut controls, me, state, &mut sess)
            .await;
        self.farewell(conn, &mut controls, me, state, &mut sess)
            .await;
        result
    }

    /// `PlayerQuitEvent` и ожидание его обработчиков.
    async fn plugins_quit(&self, uuid: Uuid) {
        let Some(done) = self.hooks().and_then(|h| h.quit(uuid)) else {
            return;
        };
        if tokio::time::timeout(QUIT_TIMEOUT, done).await.is_err() {
            tracing::warn!("plugins did not finish PlayerQuitEvent in {QUIT_TIMEOUT:?}");
        }
    }

    /// `PlayerList.remove` в Paper: сначала `PlayerQuitEvent`, потом запись
    /// игрока. Всё, что плагины сделали с вышедшим (телепорт, режим, вещи),
    /// попадает в сохранение; клиенту при этом ничего не идёт.
    async fn farewell(
        &self,
        conn: &mut Connection,
        controls: &mut tokio::sync::mpsc::UnboundedReceiver<Control>,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) {
        let uuid = me.entry.uuid;
        // Хвост буфера (например, причина кика) — до события.
        let _ = conn.flush().await;
        self.release_viewer(uuid);
        self.wake_player(uuid);
        self.wake_now(uuid);
        self.plugins_quit(uuid).await;
        conn.mute(true);
        while let Ok(c) = controls.try_recv() {
            if let Err(e) = self.on_control(conn, me, state, sess, c).await {
                tracing::debug!(?e, "control of a leaving player");
            }
        }
        conn.mute(false);
    }

    async fn session_loop(
        &self,
        conn: &mut Connection,
        rx: &mut broadcast::Receiver<Broadcast>,
        controls: &mut tokio::sync::mpsc::UnboundedReceiver<Control>,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        // Keep-alive: шлём раз в 15 с, ответ ждём не дольше 30 с.
        let mut ticker = tokio::time::interval(KEEP_ALIVE_INTERVAL);
        ticker.tick().await;
        let mut food_ticker = tokio::time::interval(TICK);
        food_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            // Всё, что накопила прошлая итерация, — одной записью (вне `select!`:
            // прерванная запись порвала бы поток).
            let before = conn.written();
            conn.flush().await?;
            let written = conn.written() - before;
            if written > 0 {
                self.count_bytes_out(written, 1);
            }
            self.publish_top(uuid, sess.window.as_ref());
            // Поручение от команды (`/give`, телепорт) уже в очереди — сначала
            // оно, потом следующий пакет клиента: у ванили команда меняет мир
            // сразу, и клик после `/give` видит выданный предмет. `select!`
            // выбирает ветки случайно, поэтому пакет здесь ждёт явно.
            let control_first = !controls.is_empty();
            let flow = tokio::select! {
                Some((x, z, present)) = sess.stream.ready.recv() => { self.stream_ready(&mut sess.stream, (x, z), present); Flow::Done }
                Some(lit) = sess.stream.lit.recv() => { self.stream_lit(&mut sess.stream, lit); Flow::Done }
                _ = ticker.tick() => self.on_keep_alive_timer(conn, sess).await?,
                Some(c) = controls.recv() => self.on_control(conn, me, state, sess, c).await?,
                _ = food_ticker.tick() => { self.on_tick(conn, me, state, sess).await?; Flow::Done }
                event = rx.recv() => match event {
                    Ok(first) => { self.on_broadcast(conn, uuid, sess, first, rx).await?; Flow::Done }
                    // Часть рассылок потеряна: что именно, не узнать, поэтому
                    // клиент получит мир вокруг себя заново.
                    Err(broadcast::error::RecvError::Lagged(_)) => { sess.lagged = true; Flow::Done }
                    Err(broadcast::error::RecvError::Closed) => Flow::Close,
                },
                packet = conn.read_packet(), if !control_first => self.on_packet(conn, me, state, sess, packet).await?,
            };
            if flow == Flow::Close {
                return Ok(());
            }
        }
    }

    /// Таб-лист целиком: все, кого этому игроку не скрыли.
    async fn send_tab(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        stream: &mut stream::ChunkStream,
    ) -> Result<(), NetError> {
        let (known, tab): (Vec<i32>, Vec<PlayerEntry>) = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| !self.hub.hides(uuid, p.entity_id))
            .map(|p| (p.entity_id, p.entry.clone()))
            .unzip();
        // Свой TAB-лист тоже идёт через clientbound-мост: иначе плагин не
        // увидит `PLAYER_INFO` для только что вошедшего игрока.
        let packet = play::player_info_add(self.ids.player_info_update, &tab);
        if let Some(frame) = self.frame_for(uuid, &packet) {
            conn.send_frames(&frame).await?;
        }
        stream.introduced.extend(known);
        Ok(())
    }

    /// Очередь рассылок переполнилась: потерянные спавны, дельты и блоки не
    /// восстановить, поэтому таб-лист, сущности и чанки уходят заново. Чаще
    /// раза в [`RESYNC_TICKS`] нельзя: медленному клиенту стало бы только хуже.
    pub(super) async fn recover_from_lag(
        &self,
        conn: &mut Connection,
        me: &Online,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        if !sess.lagged || sess.game_ticks < sess.resync_after {
            return Ok(());
        }
        sess.lagged = false;
        sess.resync_after = sess.game_ticks + RESYNC_TICKS;
        let uuid = me.entry.uuid;
        tracing::debug!(
            "{}: broadcast queue overflow, resending the view",
            me.entry.name
        );
        self.send_tab(conn, uuid, &mut sess.stream).await?;
        let gone: Vec<i32> = sess.visible.drain().collect();
        if !gone.is_empty() {
            conn.send(&play::remove_entities(self.ids.remove_entities, &gone))
                .await?;
        }
        sess.stream.restart(sess.center);
        self.stream_start(conn, &mut sess.stream).await
    }

    /// Забираем всё, что уже накопилось, и пишем одним вызовом.
    async fn on_broadcast(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        sess: &mut Session,
        first: Broadcast,
        rx: &mut broadcast::Receiver<Broadcast>,
    ) -> Result<(), NetError> {
        sess.out.clear();
        let mut next = Some(first);
        while let Some(b) = next {
            if b.skip != Some(uuid)
                && b.only.is_none_or(|o| o == uuid)
                && b.dim.is_none_or(|d| d == self.active_dim())
            {
                self.deliver(uuid, &b, &mut sess.stream, &mut sess.visible, &mut sess.out);
            }
            next = match rx.try_recv() {
                Ok(b) => Some(b),
                Err(broadcast::error::TryRecvError::Lagged(_)) => {
                    sess.lagged = true;
                    None
                }
                Err(_) => None,
            };
        }
        if !sess.out.is_empty() {
            conn.send_frames(&sess.out).await?;
        }
        Ok(())
    }
}
