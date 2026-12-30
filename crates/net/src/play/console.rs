//! Консоль, операторы и выполнение команд.

use super::*;

/// Текст чата или команды для журнала: перевод строки в сообщении клиента
/// создавал бы поддельную запись лога. Сам текст команды не меняется.
pub(super) fn log_line(text: &str) -> String {
    text.replace("\r\n", "\\n").replace(['\r', '\n'], "\\n")
}

/// Красный ответ и ключи провала: их пишем в консоль отдельно от успеха.
pub(crate) fn command_error(value: &serde_json::Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    if object.get("color").and_then(|color| color.as_str()) == Some("red") {
        return true;
    }
    let key = object
        .get("translate")
        .and_then(|key| key.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    key.contains("failed")
        || key.contains("unknown")
        || key.contains("notfound")
        || key.contains("not_found")
        || key.contains("invalid")
}

/// Сведения о сервере для опроса GameSpy4.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryStatus {
    pub motd: String,
    pub version: String,
    /// `Имя on версия: плагин версия; …`.
    pub plugins: String,
    pub map: String,
    pub online: i32,
    pub max: i32,
    pub host: String,
    pub port: i32,
    pub players: Vec<String>,
}

impl QueryStatus {
    fn lines(&self) -> String {
        let one = |s: &str| s.replace('\n', " ");
        [
            format!("{} {} {}", self.online, self.max, self.port),
            one(&self.motd),
            one(&self.version),
            one(&self.map),
            one(&self.host),
            self.players.join(" "),
            one(&self.plugins),
        ]
        .join("\n")
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.split('\n');
        let mut numbers = lines.next()?.split(' ').map(|n| n.parse().ok());
        let mut number = || numbers.next().flatten();
        let (online, max, port) = (number()?, number()?, number()?);
        let mut line = || lines.next().map(str::to_owned);
        Some(Self {
            motd: line()?,
            version: line()?,
            map: line()?,
            host: line()?,
            players: line()?.split_whitespace().map(str::to_owned).collect(),
            plugins: line()?,
            online,
            max,
            port,
        })
    }
}

#[own_unit]
impl PlayPlan {
    /// Онлайн-игрок по имени (без учёта регистра).
    pub(super) fn online_by_name(&self, name: &str) -> Option<(Uuid, String)> {
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|p| p.entry.name.eq_ignore_ascii_case(name))
            .map(|p| (p.entry.uuid, p.entry.name.clone()))
    }

    /// `/op` и `/deop` (`OpCommand`, `DeOpCommand`): сообщение как у ванилы.
    ///
    /// Права обновляются у клиента (`permissions_changed`): дерево команд и
    /// значок оператора приходят сразу, без перезахода.
    pub(crate) fn op_command(&self, name: &str, grant: bool) -> serde_json::Value {
        let Some(list) = self.ops.get() else {
            return serde_json::json!({"text": "Operators are not available", "color": "red"});
        };
        let target = self
            .online_by_name(name)
            .or_else(|| list.find_name(name).map(|e| (e.uuid, e.name)));
        let Some((uuid, name)) = target else {
            return serde_json::json!({"translate": "argument.player.unknown", "color": "red"});
        };
        let changed = if grant {
            list.op(uuid, &name)
        } else {
            list.deop(uuid)
        };
        if !changed {
            let key = if grant {
                "commands.op.failed"
            } else {
                "commands.deop.failed"
            };
            return serde_json::json!({"translate": key, "color": "red"});
        }
        tracing::info!("{} {name}", if grant { "opped" } else { "de-opped" });
        self.permissions_changed(uuid);
        let key = if grant {
            "commands.op.success"
        } else {
            "commands.deop.success"
        };
        serde_json::json!({"translate": key, "with": [name]})
    }

    /// Команда из консоли сервера: встроенные через диспетчер, иначе —
    /// плагинам от имени консоли. Возвращает текст ответа для лога.
    pub async fn console_command(&self, line: &str) -> String {
        // `ServerCommandEvent`: отмена или подмена строки консоли.
        let changed = self
            .plugin_event(Event::ServerCommand, Uuid::nil(), || line.to_owned())
            .await;
        let line = match changed.as_deref() {
            Some("c") => return String::new(),
            Some(r) => r.strip_prefix("m ").unwrap_or(line),
            None => line,
        };
        self.tick_break().await;
        if let Some(reply) = self.console_builtin(line) {
            return reply;
        }
        let known = match self.hooks() {
            Some(h) => tokio::time::timeout(Duration::from_secs(5), h.command(Uuid::nil(), line))
                .await
                .is_ok_and(|r| r.unwrap_or(false)),
            None => false,
        };
        if known {
            String::new()
        } else {
            format!("Unknown command: {line}")
        }
    }

    /// `MinecraftServer.handleConsoleInputs`: команда консоли и RCON идёт между
    /// тиками, а не посреди. Тик, застрявший дольше секунды, команду не держит.
    async fn tick_break(&self) {
        for _ in 0..1000 {
            if !self.ticking.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// Встроенная команда с правами консоли; `None` — такой у ядра нет.
    fn console_builtin(&self, line: &str) -> Option<String> {
        use crate::play::commands::dispatch::{Outcome, Source};
        // Консоль стоит в верхнем мире, где бы ни работал поток RCON.
        let source = Source::console();
        let last = self.with_source_dim(&source, || {
            crate::play::commands::execute(self, &source, line)
        })?;
        let mut replies = crate::play::commands::replies::take();
        replies.push(last);
        let lines: Vec<String> = replies
            .into_iter()
            .filter_map(|outcome| match outcome {
                Outcome::Feedback(msg) => Some(self.command_text(&msg)),
                Outcome::Broadcast(msg) => {
                    self.broadcast_json(&msg.to_string());
                    Some(self.command_text(&msg))
                }
                Outcome::Silent => None,
            })
            .collect();
        Some(lines.join("\n"))
    }

    /// `DedicatedServer.runCommand`: команда из RCON и всё, что она ответила.
    pub async fn remote_command(&self, line: &str, from: std::net::SocketAddr) -> String {
        let line = line.trim().trim_start_matches('/');
        let ask = |line: &str| format!("{} {}\n{line}", from.ip(), from.port());
        tracing::info!("RCON {from} issued server command: /{}", log_line(line));
        let changed = self
            .plugin_event(Event::RemoteServerCommand, Uuid::nil(), || ask(line))
            .await;
        let line = match changed.as_deref() {
            Some("c") => return String::new(),
            Some(r) => r.strip_prefix("m ").unwrap_or(line),
            None => line,
        };
        self.tick_break().await;
        if let Some(reply) = self.console_builtin(line) {
            return reply;
        }
        let ran = self
            .plugin_event(Event::RemoteCommand, Uuid::nil(), || ask(line))
            .await;
        match ran.as_deref().and_then(|r| r.strip_prefix('1')) {
            Some(text) => text.to_owned(),
            None => format!("Unknown command: {line}"),
        }
    }

    /// Имена игроков в сети (`PlayerList.getPlayerNamesArray`).
    pub fn online_names(&self) -> Vec<String> {
        let players = self.hub.players.lock().unwrap();
        players.values().map(|p| p.entry.name.clone()).collect()
    }

    /// Ответ на опрос GameSpy4 с правками плагинов (`GS4QueryEvent`). Без
    /// плагинов — как у ванили: список плагинов пуст.
    pub async fn query_event(
        &self,
        full: bool,
        from: std::net::IpAddr,
        status: QueryStatus,
    ) -> QueryStatus {
        let reply = self
            .plugin_event(Event::Query, Uuid::nil(), || {
                let kind = if full { "FULL" } else { "BASIC" };
                format!("{kind} {from} {}", status.lines())
            })
            .await;
        reply.and_then(|r| QueryStatus::parse(&r)).unwrap_or(status)
    }

    /// Выполнение команды игрока: `None` — команда не наша (её пробуют плагины).
    pub fn run_command(
        &self,
        source: &crate::play::commands::dispatch::Source,
        line: &str,
    ) -> Option<crate::play::commands::dispatch::Outcome> {
        self.with_source_dim(source, || {
            self.command_outcome(source, || {
                crate::play::commands::execute(self, source, line)
            })
        })
    }

    /// Команда из цепочки `/execute`: `~ ~ ~` считается от `pos`.
    pub fn run_command_at(
        &self,
        source: &crate::play::commands::dispatch::Source,
        line: &str,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> Option<crate::play::commands::dispatch::Outcome> {
        crate::play::commands::Context::at(self, pos, yaw, pitch).run(source, line)
    }

    /// `CommandSourceStack`: команда видит мир своего источника (игрока или
    /// консоли), если цепочка `/execute` ещё не задала измерение.
    pub(super) fn with_source_dim<R>(
        &self,
        source: &crate::play::commands::dispatch::Source,
        run: impl FnOnce() -> R,
    ) -> R {
        let before = self.dimension_override();
        if before.is_none() {
            let dim = source
                .uuid
                .map_or(Dimension::Overworld, |uuid| self.player_dim(uuid));
            self.set_active_dimension(dim);
        }
        let outcome = run();
        self.restore_dimension_override(before);
        outcome
    }

    /// Успех, который ещё не отдавали админам: вложенный `run` не дублирует ту же строку.
    pub(super) fn command_outcome(
        &self,
        source: &crate::play::commands::dispatch::Source,
        run: impl FnOnce() -> Option<crate::play::commands::dispatch::Outcome>,
    ) -> Option<crate::play::commands::dispatch::Outcome> {
        thread_local! {
            static LAST_ADMIN: RefCell<Option<String>> = const { RefCell::new(None) };
        }
        let saved = LAST_ADMIN.with(|slot| slot.borrow().clone());
        LAST_ADMIN.with(|slot| slot.borrow_mut().take());
        let outcome = run();
        let child = LAST_ADMIN.with(|slot| slot.borrow().clone());
        if source.inform_admins
            && let Some(crate::play::commands::dispatch::Outcome::Feedback(msg)) = &outcome
            && !msg.is_null()
            && !command_error(msg)
            && !crate::play::commands::dispatch::reply_is_quiet(msg)
        {
            let rendered = msg.to_string();
            if child.as_deref() != Some(rendered.as_str()) {
                self.broadcast_admin_feedback(source, msg);
                LAST_ADMIN.with(|slot| *slot.borrow_mut() = Some(rendered));
                return outcome;
            }
        }
        LAST_ADMIN.with(|slot| *slot.borrow_mut() = child.or(saved));
        outcome
    }

    /// `CommandSourceStack.broadcastToAdmins`: серая курсивная строка другим операторам
    /// и в лог сервера. Провал туда не попадает.
    pub(super) fn broadcast_admin_feedback(
        &self,
        source: &crate::play::commands::dispatch::Source,
        message: &serde_json::Value,
    ) {
        let notice = serde_json::json!({
            "translate": "chat.type.admin",
            "with": [{"text": source.name}, message],
            "color": "gray",
            "italic": true,
        });
        let text = notice.to_string();
        if self.vars.flag("send_command_feedback") {
            let online: Vec<Uuid> = self.hub.players.lock().unwrap().keys().copied().collect();
            let ops: Vec<Uuid> = online
                .into_iter()
                .filter(|id| source.uuid != Some(*id) && self.op_level(*id) > 0)
                .collect();
            let packet = text::system_chat_json(self.ids.system_chat, &text, false);
            for uuid in ops {
                self.send_to(uuid, packet.clone());
                self.admin_notices
                    .lock()
                    .unwrap()
                    .push((uuid, text.clone()));
            }
        }
        if !source.is_console() && self.vars.flag("log_admin_commands") {
            tracing::info!("{}", self.command_text(&notice));
            self.admin_notices.lock().unwrap().push((Uuid::nil(), text));
        }
    }

    /// Снимает строки `broadcastToAdmins`. `Uuid::nil` — запись в лог сервера.
    pub fn take_admin_notices(&self) -> Vec<(Uuid, String)> {
        std::mem::take(&mut *self.admin_notices.lock().unwrap())
    }

    /// Снимает объявления достижений, ушедшие в общий чат.
    pub fn take_advancement_chat(&self) -> Vec<String> {
        std::mem::take(&mut *self.advancement_chat.lock().unwrap())
    }

    /// Снимает пакеты `globalLevelEvent`, только что отправленные игрокам.
    pub fn take_global_sounds(&self) -> Vec<(Uuid, i32, [i32; 3], bool)> {
        std::mem::take(&mut *self.global_sounds.lock().unwrap())
    }

    /// Запоминает тело частицы, которое ушло в `level_particles`.
    pub(crate) fn note_particle_body(&self, body: Vec<u8>) {
        self.particle_bodies.lock().unwrap().push(body);
    }

    /// Снимает тела частиц, собранные с прошлого раза.
    pub fn take_particle_bodies(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.particle_bodies.lock().unwrap())
    }
}
