//! Игроки на сервере: права, рассылка, положение, чат.

use super::*;

pub(super) fn eye_of(feet: [f64; 3]) -> [f64; 3] {
    [feet[0], feet[1] + 1.62, feet[2]]
}

/// Квадрат расстояния от глаз до ближайшей точки блока не больше `reach`².
pub(super) fn block_reach(eye: [f64; 3], block: [i32; 3], reach: f64) -> bool {
    let mut d2 = 0.0;
    for i in 0..3 {
        let b = block[i] as f64;
        let c = eye[i].clamp(b, b + 1.0);
        let d = eye[i] - c;
        d2 += d * d;
    }
    d2 <= reach * reach
}

/// Полный куб пересекает хитбокс игрока 0.6×1.8.
pub(super) fn player_hits_cube(feet: [f64; 3], block: [i32; 3]) -> bool {
    let min = [feet[0] - 0.3, feet[1], feet[2] - 0.3];
    let max = [feet[0] + 0.3, feet[1] + 1.8, feet[2] + 0.3];
    (0..3).all(|i| {
        let b = block[i] as f64;
        min[i] < b + 1.0 && max[i] > b
    })
}

/// Чем блок приземления смягчает падение.
pub(super) fn landing_on(name: &str) -> crate::mobs::Landing {
    let (height, harm) = match name {
        // `PowderSnowBlock.fallOn` урона не наносит.
        "minecraft:slime_block" | "minecraft:powder_snow" => (1.0, 0.0),
        "minecraft:hay_block" | "minecraft:honey_block" => (1.0, 0.2),
        _ if name.ends_with("_bed") => (0.5, 1.0),
        _ => (1.0, 1.0),
    };
    crate::mobs::Landing {
        height,
        harm,
        spike: false,
    }
}

/// Ширина и рост игрока стоя (`EntityDimensions` игрока).
pub(super) const PLAYER_WIDTH: f64 = 0.6;

pub(super) const PLAYER_HEIGHT: f64 = 1.8;

/// Общие флаги сущности: присед, бег, элитры.
pub(super) fn player_flags(sneaking: bool, sprinting: bool, gliding: bool, burning: bool) -> u8 {
    u8::from(burning) | u8::from(sneaking) << 1 | u8::from(sprinting) << 3 | u8::from(gliding) << 7
}

pub(super) fn permission_event(id: i32, entity: i32, level: i32) -> Vec<u8> {
    chunkwake_protocol::inventory::entity_event(
        id,
        entity,
        chunkwake_protocol::inventory::ENTITY_EVENT_PERMISSION_LEVEL_0 + level.clamp(0, 4) as u8,
    )
}

/// Бит шифта в `ServerboundPlayerInputPacket`.
pub(super) const INPUT_SHIFT: u8 = 0x20;

/// Бит `flying` в `ServerboundPlayerAbilitiesPacket`.
pub(super) const ABILITY_FLYING: u8 = 0x02;

/// `Direction` по номеру (как `BlockFace` Bukkit).
pub(super) const FACES: [&str; 6] = ["DOWN", "UP", "NORTH", "SOUTH", "WEST", "EAST"];

/// Высота глаз стоящего игрока (`Player.getStandingEyeHeight`).
pub(super) const EYE_HEIGHT: f64 = 1.62;

/// Режимы игры по номерам (`GameType`).
pub(super) const GAME_MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];

#[derive(Debug, PartialEq, Eq)]
pub(super) enum GameModeChange {
    Denied(u8),
    Unchanged,
    Change(u8),
}

/// Решение `handleChangeGameMode`: тот же уровень прав, что у `/gamemode`,
/// а неизвестный ID `GameType.BY_ID` сводит к survival.
pub(super) fn game_mode_change(requested: i32, level: i32, current: u8) -> GameModeChange {
    let mode = if (0..GAME_MODES.len() as i32).contains(&requested) {
        requested as u8
    } else {
        0
    };
    if level < commands::registry::GAMEMASTERS {
        GameModeChange::Denied(mode)
    } else if mode == current {
        GameModeChange::Unchanged
    } else {
        GameModeChange::Change(mode)
    }
}

/// Номер вида сообщения: записи `chat_type` уходят клиенту по алфавиту.
fn chat_type_id(kind: &str) -> i32 {
    const KINDS: [&str; 7] = [
        "chat",
        "emote_command",
        "msg_command_incoming",
        "msg_command_outgoing",
        "say_command",
        "team_msg_command_incoming",
        "team_msg_command_outgoing",
    ];
    KINDS
        .iter()
        .position(|k| *k == kind)
        .map_or(0, |i| i as i32)
}

#[own_unit]
impl PlayPlan {
    /// Подключает диск: дальше регионы читаются при первом обращении к их чанкам.
    /// Подключает плагины (один раз, до входа игроков).
    pub fn set_hooks(&self, hooks: Arc<dyn PluginHooks>) {
        let _ = self.hooks.set(hooks);
    }

    /// Плагины не запустились: сервер работает, как будто их нет.
    pub fn drop_hooks(&self) {
        self.hooks_dead.store(true, Ordering::Release);
    }

    pub(super) fn hooks(&self) -> Option<&Arc<dyn PluginHooks>> {
        self.hooks
            .get()
            .filter(|_| !self.hooks_dead.load(Ordering::Relaxed))
    }

    /// Системное сообщение (JSON-компонент) одному игроку.
    pub fn send_json(&self, to: Uuid, json: &str) {
        let raw = text::system_chat_json(self.ids.system_chat, json, false);
        let packet = self.hub.frame(&raw);
        let _ = self.hub.tx.send(Broadcast {
            skip: None,
            dim: None,
            only: Some(to),
            packet: Arc::new(packet),
            raw: Some(Arc::new(raw)),
            raw_spawn: None,
            entity: None,
            moves: None,
            blocks: None,
        });
    }

    /// Системное сообщение (JSON-компонент) всем.
    pub fn broadcast_json(&self, json: &str) {
        self.hub
            .send_global(text::system_chat_json(self.ids.system_chat, json, false));
    }

    /// Команды плагинов (строки `имя\tdefault`, см.
    /// [`crate::play::commands::PluginCommand::parse`]): запоминаем и
    /// обновляем дерево у всех онлайн.
    pub fn set_commands(&self, names: Vec<String>) {
        *self.plugin_commands.lock().unwrap() = names
            .iter()
            .filter_map(|l| crate::play::commands::PluginCommand::parse(l))
            .collect();
        let online: Vec<Uuid> = self.hub.players.lock().unwrap().keys().copied().collect();
        for uuid in online {
            self.send_to(uuid, self.commands_packet(uuid, self.op_level(uuid)));
        }
    }

    pub fn set_spawn_protection(&self, radius: i32) {
        self.spawn_protection
            .store(radius.max(0), Ordering::Relaxed);
    }

    /// Id частиц из реестра `particle_type` (`/particle`).
    pub fn set_particle_types(&self, types: HashMap<String, i32>) {
        *self.particle_types.lock().unwrap() = types;
    }

    /// Строки `en_us.json`: консоль подставляет их вместо ключей перевода.
    pub fn set_command_lang(&self, lang: HashMap<String, String>) {
        *self.command_lang.lock().unwrap() = lang;
    }

    /// Фраза команды для лога. Клиенту уходит исходный компонент.
    pub fn command_text(&self, value: &serde_json::Value) -> String {
        let lang = self.command_lang.lock().unwrap();
        chunkwake_protocol::text::console_line(value, &lang)
    }

    pub fn set_ops(&self, ops: OpList) {
        let _ = self.ops.set(ops);
    }

    /// Уровень прав игрока (0 — не оператор).
    pub fn op_level(&self, uuid: Uuid) -> i32 {
        self.ops.get().map_or(0, |o| o.level(uuid))
    }

    /// `ServerPlayer.openDialog`: `Holder<Dialog>` из реестра `dialog`.
    pub(crate) fn open_dialog(&self, uuid: Uuid, dialog: &str) -> bool {
        let Some(names) = self.survival.registry_keys.get("dialog") else {
            return false;
        };
        let Some(id) = names.iter().position(|name| name == dialog) else {
            return false;
        };
        self.send_to(
            uuid,
            chunkwake_protocol::play::show_dialog(self.ids.show_dialog, id as i32),
        );
        true
    }

    /// `MinecraftServer.handleCustomClickAction`: в ванили только debug-лог,
    /// дальше действуют обработчики плагинов.
    pub(super) fn custom_click_action(&self, uuid: Uuid, id: &str) {
        tracing::debug!(player = %uuid, action = id, "custom click action");
    }

    /// Пакет только одному игроку.
    pub(super) fn send_to(&self, to: Uuid, packet: Vec<u8>) {
        let raw = packet;
        let framed = self.hub.frame(&raw);
        let _ = self.hub.tx.send(Broadcast {
            skip: None,
            dim: None,
            only: Some(to),
            packet: Arc::new(framed),
            raw: Some(Arc::new(raw)),
            raw_spawn: None,
            entity: None,
            moves: None,
            blocks: None,
        });
    }

    /// Права игрока сменились: клиенту — уровень и дерево команд по нему.
    pub(super) fn permissions_changed(&self, uuid: Uuid) {
        let level = self.op_level(uuid);
        let entity = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entity_id);
        if let Some(entity) = entity {
            self.send_to(uuid, permission_event(self.ids.entity_event, entity, level));
            self.send_to(uuid, self.commands_packet(uuid, level));
        }
    }

    /// `Player.setOp` из плагина: онлайн-игрок по UUID.
    pub fn set_op(&self, uuid: Uuid, op: bool) {
        let Some(list) = self.ops.get() else { return };
        let name = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entry.name.clone());
        let changed = match (op, name) {
            (true, Some(name)) => list.op(uuid, &name),
            (false, _) => list.deop(uuid),
            _ => false,
        };
        if changed {
            self.permissions_changed(uuid);
        }
    }

    /// `Level.getDifficulty`: у каждого мира своя, как в Paper.
    pub(super) fn difficulty(&self) -> Difficulty {
        let own = self.dim_state().difficulty.load(Ordering::Relaxed);
        Difficulty::from_id(match own {
            0 => self.survival.difficulty.load(Ordering::Relaxed),
            level => level - 1,
        })
    }

    /// Команда в канал сессии игрока; `false` — игрока нет или канал закрыт.
    pub(super) fn push_control(&self, uuid: Uuid, c: Control) -> bool {
        // Зеркало обновляем сразу: плагин и следующая команда видят результат.
        // Порядок в очереди и в `live_pending` один: `live` держим до отправки.
        let mut live = self.live.lock().unwrap();
        let Some(tx) = self.controls.lock().unwrap().get(&uuid).cloned() else {
            // Сессии нет (`present_player`): зеркало — единственное состояние.
            if let Some(live) = live.get_mut(&uuid) {
                if let Control::Hurt(amount, ..) = c {
                    live.health = (live.health - amount).max(0.0);
                }
                c.apply(live);
            }
            return false;
        };
        let mut switched = None;
        if let Some(live) = live.get_mut(&uuid) {
            if let Control::GameMode(mode) = c {
                switched = Some((live.game_mode, mode));
            }
            c.apply(live);
        }
        self.live_pending
            .lock()
            .unwrap()
            .entry(uuid)
            .or_default()
            .push_back(c.clone());
        let sent = tx.send(c).is_ok();
        drop(live);
        // Способности режима — тоже сразу и ровно один раз: сессия берёт
        // команды позже и не должна вернуть прежний режим.
        if let Some((old, mode)) = switched {
            self.set_mode_abilities(uuid, old, mode);
        }
        sent
    }

    /// Состав тега реестра (`fluid`, `minecraft:water`): ключи записей.
    pub(super) fn registry_tag(&self, registry: &str, name: &str) -> Option<Vec<&str>> {
        let tags = self
            .survival
            .registry_tags
            .iter()
            .find(|r| r.registry == registry)?;
        let (_, ids) = tags.tags.iter().find(|(tag, _)| tag == name)?;
        let keys = self.survival.registry_keys.get(registry)?;
        Some(
            ids.iter()
                .filter_map(|&id| keys.get(usize::try_from(id).ok()?).map(String::as_str))
                .collect(),
        )
    }

    /// Перенос игрока уже решён, но сессия его ещё не отправила клиенту.
    pub(super) fn shift_pending(&self, uuid: Uuid) -> bool {
        self.live_pending
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|queue| {
                queue.iter().any(|c| {
                    matches!(
                        c,
                        Control::Teleport(..) | Control::Shift(_) | Control::DimensionChange(..)
                    )
                })
            })
    }

    /// Сессия приняла команду: дальше её результат несёт сам снимок сессии.
    pub(super) fn control_taken(&self, uuid: Uuid, c: &Control) {
        if let Some(pending) = self.live_pending.lock().unwrap().get_mut(&uuid)
            && pending.front() == Some(c)
        {
            pending.pop_front();
        }
    }

    /// Позиция ног и поворот игрока.
    /// Измерение игрока; нет в мире — оверворлд.
    pub(super) fn player_dim(&self, uuid: Uuid) -> Dimension {
        self.hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or(Dimension::Overworld, |p| p.dimension)
    }

    pub(super) fn player_at(&self, uuid: Uuid) -> Option<([f64; 3], f32, f32)> {
        self.hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| (p.pos, p.yaw, p.pitch))
    }

    /// Новая позиция/поворот игрока: только обновить состояние. Рассылка — в тике.
    pub(super) fn moved(&self, uuid: Uuid, m: Move) {
        let mut players = self.hub.players.lock().unwrap();
        let Some(p) = players.get_mut(&uuid) else {
            return;
        };
        if let Some(pos) = m.pos {
            p.pos = pos;
        }
        if let Some((yaw, pitch)) = m.rot {
            (p.yaw, p.pitch) = (yaw, pitch);
            p.rotated = true;
        }
        p.on_ground = m.on_ground;
        p.dirty = true;
    }

    /// Пересчёт видимости всех игроков после смены своего чанка.
    pub(super) fn refresh_visible(
        &self,
        me: Uuid,
        view: &stream::ChunkStream,
        visible: &mut FastSet<i32>,
        out: &mut Vec<u8>,
    ) {
        let all: Vec<EntityRef> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.entry.uuid != me)
            .map(Online::at)
            .collect();
        let mut gone = Vec::new();
        let mut fresh = Vec::new();
        for e in &all {
            let here = e.dim == self.active_dim()
                && view.introduced.contains(&e.entity_id)
                && view.sees(e.pos, PLAYER_TRACKING_RANGE)
                && !self.hub.hides(me, e.entity_id);
            match (here, visible.contains(&e.entity_id)) {
                (true, false) => {
                    visible.insert(e.entity_id);
                    if self.veto(Event::PlayerTrackEntity, me, || format!("P:{}", e.uuid)) {
                        continue;
                    }
                    out.extend(self.spawn_frame(e, me));
                    fresh.push(e.uuid);
                }
                (false, true) => {
                    gone.push(e.entity_id);
                    visible.remove(&e.entity_id);
                    self.notify_event(Event::PlayerUntrackEntity, me, || format!("P:{}", e.uuid));
                }
                _ => {}
            }
        }
        if !fresh.is_empty() {
            let mut players = self.hub.players.lock().unwrap();
            for uuid in fresh {
                if let Some(p) = players.get_mut(&uuid) {
                    p.resync();
                }
            }
        }
        if !gone.is_empty() {
            out.extend(
                self.hub
                    .frame(&play::remove_entities(self.ids.remove_entities, &gone)),
            );
        }
    }

    /// Точка спавна и стартовая граница мира. Xaero ждёт оба пакета:
    /// спавн задаёт мир карты, граница включает локальную отрисовку.
    pub(super) async fn send_map_markers(&self, conn: &mut Connection) -> Result<(), NetError> {
        // `/setworldspawn` важнее спавна создания мира: карта и возрождение
        // должны идти за ним.
        let here = self
            .vars
            .world_spawn(&self.login.spawn.dimension)
            .unwrap_or(self.spawn);
        let pos = [
            here[0].floor() as i32,
            here[1].floor() as i32,
            here[2].floor() as i32,
        ];
        let look = self.vars.world_spawn_look(&self.login.spawn.dimension);
        conn.send(&play::set_default_spawn_position(
            self.ids.set_default_spawn_position,
            &self.login.spawn.dimension,
            pos,
            look.0,
            look.1,
        ))
        .await?;
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now).login(now);
        conn.send(&play::initialize_border_state(
            self.ids.initialize_border,
            border,
        ))
        .await?;
        // `ServerTickRateManager.updateJoiningPlayer`.
        conn.send(&self.tick_state_packet()).await?;
        conn.send(&self.tick_step_packet()).await?;
        Ok(())
    }

    /// `handleUseItem`: успешный `Item.use` взмахивает рукой и сбрасывает
    /// заряд удара (`swingAndResetAttackStrength`).
    pub(super) fn reset_after_use(
        &self,
        entity_id: i32,
        uuid: Uuid,
        hand: i32,
        state: &mut PlayerState,
        swing: &mut (crate::swing::SwingState, Instant),
    ) {
        self.swing_after_use(entity_id, uuid, (hand, false), state, swing);
    }

    /// То же, когда клиент исхода не предсказывает (`SUCCESS_SERVER`): руку
    /// ему взмахивает сервер.
    pub(super) fn server_swing(
        &self,
        entity_id: i32,
        uuid: Uuid,
        hand: i32,
        state: &mut PlayerState,
        swing: &mut (crate::swing::SwingState, Instant),
    ) {
        self.swing_after_use(entity_id, uuid, (hand, true), state, swing);
    }

    fn swing_after_use(
        &self,
        entity_id: i32,
        uuid: Uuid,
        (hand, to_self): (i32, bool),
        state: &mut PlayerState,
        swing: &mut (crate::swing::SwingState, Instant),
    ) {
        if self.swing_use(entity_id, uuid, (hand, to_self), &state.vitals, swing) {
            state.vitals.reset_attack();
        }
    }

    /// Сообщение игрока в чат. Плагины (`AsyncPlayerChatEvent`/`AsyncChatEvent`)
    /// могут отменить его или показать своё.
    pub(super) async fn say(&self, uuid: Uuid, name: &str, text: &str) {
        let reply = self
            .plugin_event(Event::Chat, uuid, || text.to_owned())
            .await;
        let packet = match reply.as_deref().map(str::trim) {
            Some("c") => return,
            // Плагин изменил круг зрителей или рисует сообщение каждому своё.
            Some(own) if own.starts_with("each\n") => {
                self.say_each(uuid, text, own);
                return;
            }
            Some(json) if !json.is_empty() => {
                let Ok(shown) = serde_json::from_str::<serde_json::Value>(json) else {
                    return;
                };
                tracing::info!("{}", log_line(&text::plain_text(&shown)));
                self.chat_packet(uuid, text, Err(&shown))
            }
            _ => {
                tracing::info!("<{name}> {}", log_line(text));
                self.chat_packet(uuid, text, Ok(&self.player_component(uuid, name)))
            }
        };
        self.hub.send_global(packet);
    }

    /// Строки `<uuid или -> <json>`: `-` — журнал сервера.
    pub(super) fn say_each(&self, from: Uuid, text: &str, lines: &str) {
        for line in lines.lines().skip(1) {
            let Some((to, json)) = line.split_once(' ') else {
                continue;
            };
            let Ok(shown) = serde_json::from_str::<serde_json::Value>(json) else {
                continue;
            };
            match Uuid::parse_str(to) {
                Ok(to) => self.send_to(to, self.chat_packet(from, text, Err(&shown))),
                Err(_) => tracing::info!("{}", log_line(&text::plain_text(&shown))),
            }
        }
    }

    /// Ванильный путь: player chat (unsigned) вместо system chat, чтобы
    /// плагины видели `PLAYER_CHAT`. `shown`: имя отправителя — обычное
    /// сообщение, обвязку «<имя> текст» рисует клиент; `Err` — готовая строка
    /// плагина.
    fn chat_packet(
        &self,
        uuid: Uuid,
        text: &str,
        shown: Result<&serde_json::Value, &serde_json::Value>,
    ) -> Vec<u8> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        play::player_chat(
            self.ids.player_chat,
            uuid,
            0,
            &play::PlayerChatBody {
                content: text,
                timestamp: now,
                salt: 0,
                unsigned: shown.err(),
                // Строка уже собрана целиком: свой вид сообщения без обвязки,
                // как `paper:raw`.
                chat_type: match shown {
                    Ok(_) => play::ChatKind::Registered(chat_type_id("chat")),
                    Err(_) => play::ChatKind::Raw,
                },
                name: shown.unwrap_or(&serde_json::json!({ "text": "" })),
                target: None,
            },
        )
    }

    /// `ClientboundDisguisedChatPacket`: сообщение команды; `kind` — вид из
    /// реестра `chat_type`, обвязку («[имя] текст») рисует клиент.
    pub(super) fn disguised_chat(
        &self,
        kind: &str,
        message: &serde_json::Value,
        name: &serde_json::Value,
        target: Option<&serde_json::Value>,
    ) -> Vec<u8> {
        play::disguised_chat(
            self.ids.disguised_chat,
            message,
            play::ChatKind::Registered(chat_type_id(kind)),
            name,
            target,
        )
    }

    /// `ServerGamePacketListenerImpl.clientLoadedTimeoutTimer`: `Some(тиков)`
    /// от текущего игрового тика (или `i64::MAX` — до респауна), `None` —
    /// загрузился.
    pub(super) fn set_client_loading(&self, uuid: Uuid, ticks: Option<i64>) {
        let now = self.game_time.load(Ordering::Relaxed);
        self.client_loading.lock().unwrap().set(uuid, now, ticks);
    }

    /// `hasClientLoaded`: нет ожидания респауна и таймер истёк.
    pub(crate) fn client_loaded(&self, uuid: Uuid) -> bool {
        let now = self.game_time.load(Ordering::Relaxed);
        let (loaded, timeout) = {
            let mut loading = self.client_loading.lock().unwrap();
            let waited = loading.players.contains_key(&uuid);
            let loaded = loading.loaded(uuid, now);
            (loaded, waited && loaded)
        };
        // Сюда попадают только с истёкшим таймером: пакет снимает запись сам.
        if timeout {
            self.notify_event(Event::PlayerClientLoadedWorld, uuid, || "1".into());
        }
        loaded
    }
}
