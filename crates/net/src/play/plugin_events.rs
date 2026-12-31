//! События плагинов и их ответы.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Событие плагинам с ожиданием ответа; `None` — слушателей нет или таймаут.
    /// Аргумент строится, только если слушатели есть.
    pub(super) async fn plugin_event(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: impl FnOnce() -> String,
    ) -> Option<String> {
        let h = self.hooks().filter(|h| h.listens(kind))?;
        let rx = h.event(kind, uuid, arg())?;
        tokio::time::timeout(PLUGIN_TIMEOUT, rx).await.ok()?.ok()
    }

    /// `PlayerMoveEvent`. В Paper шаг ждёт обработчиков сколько нужно, поэтому
    /// занятый поток плагинов не пропускает игрока: по таймауту шаг отменён.
    /// Пустой ответ — плагины согласны или уже выключены.
    pub(super) async fn player_move_event(
        &self,
        uuid: Uuid,
        arg: impl FnOnce() -> String,
    ) -> String {
        let rx = self
            .hooks()
            .filter(|h| h.listens(Event::Move))
            .and_then(|h| h.event(Event::Move, uuid, arg()));
        let Some(rx) = rx else {
            return String::new();
        };
        match tokio::time::timeout(MOVE_TIMEOUT, rx).await {
            Ok(reply) => reply.unwrap_or_default(),
            Err(_) => "c".to_owned(),
        }
    }

    /// Событие игрока из синхронного кода (команда, тик): поток ждёт ответа
    /// плагинов, как главный поток Paper. Без слушателей — сразу `None`.
    pub(super) fn sync_player_event(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: impl FnOnce() -> String,
    ) -> Option<String> {
        let h = self.hooks().filter(|h| h.listens(kind))?;
        if h.on_plugin_thread() {
            return Some(h.event_here(kind, uuid, arg()));
        }
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let rx = h.event(kind, uuid, arg())?;
        let reply = tokio::task::block_in_place(|| {
            rt.block_on(async { tokio::time::timeout(PLUGIN_TIMEOUT, rx).await })
        });
        // Выгрузка идёт фоном и ответа только ждёт: занятый поток плагинов
        // (долгий `onEnable`) для неё не сбой.
        if reply.is_err() && kind != Event::EntitiesUnload {
            tracing::warn!("plugins did not answer {kind:?} in {PLUGIN_TIMEOUT:?}");
        }
        reply.ok()?.ok()
    }

    /// Сообщение канала плагинам без ожидания ответа.
    pub(super) fn plugin_message(&self, uuid: Uuid, channel: &str, data: &[u8]) {
        if let Some(h) = self.hooks().filter(|h| h.listens(Event::PluginMessage)) {
            let _ = h.event(
                Event::PluginMessage,
                uuid,
                format!("{channel} {}", crate::payload::to_hex(data)),
            );
        }
    }

    /// Событие без ответа: плагины узнают о нём, но поток их не ждёт.
    pub(crate) fn notify_event(&self, kind: Event, uuid: Uuid, arg: impl FnOnce() -> String) {
        if let Some(h) = self.hooks().filter(|h| h.listens(kind)) {
            let _ = h.event(kind, uuid, arg());
        }
    }

    /// NBT сущности или блок-сущности для плагинов (`data …`): без JSON —
    /// снимок, с JSON — слияние (`{}` поверх compound'ов, как `/data merge`).
    /// Пусто — цели нет, `1`/`0` — записано ли слияние.
    pub(super) fn plugin_data(&self, line: &str) -> String {
        let patch = |json: &str| {
            serde_json::from_str(json)
                .ok()
                .and_then(|v| crate::stack_nbt::untyped_compound(&v))
        };
        let json = |nbt: &chunkwake_world::nbt::Compound| {
            crate::stack_nbt::typed_compound(nbt).to_string()
        };
        if let Some(rest) = line.strip_prefix("entity ") {
            let (uuid, body) = rest.split_once(' ').unwrap_or((rest, ""));
            let Some(target) = uuid.parse().ok().and_then(|u| self.command_target(u)) else {
                return String::new();
            };
            let mut nbt = self.entity_nbt(&target);
            if body.is_empty() {
                return json(&nbt);
            }
            let Some(patch) = patch(body) else {
                return "0".into();
            };
            commands::snbt::merge_compounds(&mut nbt, &patch);
            return u8::from(self.store_entity_nbt(&target, nbt)).to_string();
        }
        if let Some(rest) = line.strip_prefix("block ") {
            let mut parts = rest.splitn(4, ' ');
            let mut coord = || parts.next().and_then(|v| v.parse::<i32>().ok());
            let (Some(x), Some(y), Some(z)) = (coord(), coord(), coord()) else {
                return String::new();
            };
            let Some(mut nbt) = self.block_nbt([x, y, z]) else {
                return String::new();
            };
            // Отсчёт спавнера идёт в памяти: в снимке — живая задержка.
            if let Some(s) = self
                .sim()
                .trials
                .lock()
                .unwrap()
                .mob_spawners
                .get(&[x, y, z])
            {
                nbt.insert(
                    "Delay".into(),
                    chunkwake_world::nbt::Tag::Short(s.delay as i16),
                );
            }
            let Some(body) = parts.next() else {
                return json(&nbt);
            };
            let Some(patch) = patch(body) else {
                return "0".into();
            };
            commands::snbt::merge_compounds(&mut nbt, &patch);
            return u8::from(self.store_block_nbt([x, y, z], nbt)).to_string();
        }
        String::new()
    }

    /// Сущность одним полем аргумента события (`EventTable.Ctx.entity`):
    /// `P:<uuid>`, `M:<id>:<вид>`, `E:<id>:<вид>:<uuid>`.
    pub(crate) fn event_entity(&self, id: i32) -> String {
        if let Some(uuid) = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|p| p.entity_id == id)
            .map(|p| p.entry.uuid)
        {
            return format!("P:{uuid}");
        }
        if let Some(species) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| e.mob.species.name())
        {
            return format!("M:{id}:{}", species.trim_start_matches("minecraft:"));
        }
        self.command_target(entity_uuid(id))
            .map_or_else(|| "-".into(), |t| self.object_token(id, &t.name))
    }

    /// Событие без игрока из синхронного кода (тик): поток ждёт ответа
    /// плагинов, как главный поток Paper. Без слушателей — сразу `None`.
    pub(super) fn sync_event(&self, kind: Event, arg: impl FnOnce() -> String) -> Option<String> {
        self.sync_player_event(kind, Uuid::nil(), arg)
    }

    /// `Bukkit.dispatchCommand` для встроенной команды:
    /// `<uuid|!|-> <x,y,z,yaw,pitch|-> <команда>`; `!` — сама консоль. Ответ — `U` (не наша команда),
    /// `S`, `B` либо `F` и сообщение отправителю: игроку и блокам — компонент,
    /// консоли — готовый текст.
    pub(super) fn plugin_command(&self, rest: &str) -> String {
        use commands::dispatch::{Outcome, Source};
        let mut parts = rest.splitn(3, ' ');
        let (Some(who), Some(at), Some(line)) = (parts.next(), parts.next(), parts.next()) else {
            return "U".into();
        };
        let source = match who.parse::<Uuid>() {
            Ok(uuid) => {
                let name = self
                    .hub
                    .players
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .map(|p| p.entry.name.clone());
                let Some(name) = name else {
                    return "U".into();
                };
                Source::player(uuid, name, self.op_level(uuid))
            }
            Err(_) => Source::console(),
        };
        let at: Vec<f64> = at.split(',').filter_map(|v| v.parse().ok()).collect();
        let outcome = match at[..] {
            [x, y, z, yaw, pitch] => {
                self.run_command_at(&source, line, [x, y, z], yaw as f32, pitch as f32)
            }
            _ => self.run_command(&source, line),
        };
        // Плагину уходит последний ответ; прежние (`/execute as @a …`) видит
        // тот, от чьего имени он выполнял команду.
        for earlier in crate::play::commands::replies::take() {
            match (earlier, source.uuid) {
                (Outcome::Broadcast(msg), _) => self.broadcast_json(&msg.to_string()),
                (Outcome::Feedback(msg), Some(uuid)) if !msg.is_null() => {
                    let shown = msg.to_string();
                    let packet = text::system_chat_json(self.ids.system_chat, &shown, false);
                    self.send_to(uuid, packet);
                }
                (Outcome::Feedback(msg), None) => tracing::info!("{}", self.command_text(&msg)),
                _ => {}
            }
        }
        match outcome {
            None => "U".into(),
            Some(Outcome::Silent) => "S".into(),
            Some(Outcome::Broadcast(msg)) => {
                self.broadcast_json(&msg.to_string());
                "B".into()
            }
            // Игроку без прав ванила отвечает «неизвестная команда».
            Some(Outcome::Feedback(msg)) if msg.is_null() => "U".into(),
            Some(Outcome::Feedback(msg)) if who == "!" => {
                format!("T{}", self.command_text(&msg))
            }
            Some(Outcome::Feedback(msg)) => format!("F{msg}"),
        }
    }

    /// `BlockRedstoneEvent`: новая сила (плагин может сменить).
    pub(super) fn redstone_event(&self, pos: [i32; 3], old: i32, new: i32) -> i32 {
        self.sync_event(Event::Redstone, || {
            format!("{} {} {} {old} {new}", pos[0], pos[1], pos[2])
        })
        .and_then(|r| r.trim().parse::<i32>().ok())
        .map_or(new, |v| v.clamp(0, 15))
    }

    /// `BlockRedstoneEvent` пачкой — один вызов плагинов на всю сеть проводов.
    pub(super) fn redstone_events(&self, changes: &[([i32; 3], i32, i32)]) -> Vec<i32> {
        let reply = self.sync_event(Event::Redstone, || {
            // Одна строка на изменение, без промежуточного `Vec` строк и
            // `join`: на большой сети это тысячи форматирований.
            let mut arg = String::with_capacity(changes.len() * 24);
            for (i, (p, old, new)) in changes.iter().enumerate() {
                use std::fmt::Write;
                if i > 0 {
                    arg.push(';');
                }
                let _ = write!(arg, "{} {} {} {old} {new}", p[0], p[1], p[2]);
            }
            arg
        });
        let mut parts = reply.as_deref().map(|r| r.split(';'));
        changes
            .iter()
            .map(|&(_, _, new)| {
                parts
                    .as_mut()
                    .and_then(|i| i.next())
                    .and_then(|v| v.trim().parse::<i32>().ok())
                    .map_or(new, |v| v.clamp(0, 15))
            })
            .collect()
    }

    /// Отменено ли событие (`c` в ответе).
    pub(super) async fn cancelled(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: impl FnOnce() -> String,
    ) -> bool {
        let Some(h) = self.hooks().filter(|h| h.listens(kind)) else {
            return false;
        };
        let Some(rx) = h.event(kind, uuid, arg()) else {
            return false;
        };
        match tokio::time::timeout(PLUGIN_TIMEOUT, rx).await {
            Ok(r) => r.is_ok_and(|r| r.trim() == "c"),
            Err(_) => {
                tracing::warn!("plugins did not answer {kind:?} in {PLUGIN_TIMEOUT:?}");
                // Постройка в чужом привате хуже, чем повторный щелчок.
                matches!(kind, Event::Place | Event::BlockMultiPlace)
            }
        }
    }
}
