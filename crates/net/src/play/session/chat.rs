//! Чат и команды.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Команда из чата.
    pub(super) async fn on_chat_command(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let mut line = r.string(32767)?.to_owned();
        if let Some(reason) = chat_violation(&line, &mut sess.chat_spam, self.op_level(uuid) > 0) {
            conn.send(&text::disconnect_json(ids.disconnect, reason))
                .await?;
            conn.flush().await?;
            return Ok(Flow::Close);
        }
        tracing::info!(
            "{} issued server command: /{}",
            me.entry.name,
            log_line(&line)
        );
        // `PlayerCommandPreprocessEvent`: отмена или подмена строки.
        if let Some(reply) = self
            .plugin_event(Event::CommandPreprocess, uuid, || line.clone())
            .await
        {
            let reply = reply.trim();
            if reply == "c" {
                return Ok(Flow::Done);
            }
            if let Some(m) = reply.strip_prefix("m ") {
                line = m.trim().trim_start_matches('/').to_owned();
            }
        }
        // Встроенные команды: права, дерево и выполнение — в диспетчере.
        let source = crate::play::commands::dispatch::Source::player(
            uuid,
            me.entry.name.as_str(),
            self.op_level(uuid),
        );
        // `data get entity @s` читает `live`: публикуем
        // актуальные слоты и здоровье перед командой, иначе
        // подобранный предмет виден только со следующего тика.
        self.publish_live(uuid, state, sess.login.spawn.game_mode);
        if let Some(last) = self.run_command(&source, &line) {
            // `/execute as @a run …` отвечает за каждого.
            let mut replies = crate::play::commands::replies::take();
            replies.push(last);
            for outcome in replies {
                match outcome {
                    crate::play::commands::dispatch::Outcome::Feedback(msg) => {
                        // Игроку без прав ванила отвечает «неизвестная команда».
                        if !msg.is_null() {
                            if command_error(&msg) {
                                tracing::warn!(
                                    "{}: {}",
                                    me.entry.name,
                                    log_line(&self.command_text(&msg))
                                );
                            }
                            conn.send(&text::system_chat_json(
                                ids.system_chat,
                                &msg.to_string(),
                                false,
                            ))
                            .await?;
                        }
                    }
                    crate::play::commands::dispatch::Outcome::Broadcast(msg) => {
                        self.broadcast_json(&msg.to_string());
                    }
                    crate::play::commands::dispatch::Outcome::Silent => {}
                }
            }
            // Команда могла изменить инвентарь/здоровье/позицию:
            // публикуем `Live` до следующего тика.
            self.publish_live(uuid, state, sess.login.spawn.game_mode);
            return Ok(Flow::Done);
        }
        let known = match self.hooks() {
            Some(h) => {
                let rx = h.command(uuid, &line);
                tokio::time::timeout(Duration::from_secs(5), rx)
                    .await
                    .is_ok_and(|r| r.unwrap_or(false))
            }
            None => false,
        };
        if !known {
            tracing::warn!("{}: Unknown command: /{}", me.entry.name, log_line(&line));
            // `Commands.performCommand`: ошибка Brigadier с местом разбора.
            let mut msg = match crate::play::commands::dispatch::syntax_error(
                &line,
                0,
                "command.unknown.command",
                Vec::new(),
            ) {
                crate::play::commands::dispatch::Outcome::Feedback(value) => value.to_string(),
                _ => String::new(),
            };
            // `UnknownCommandEvent`: сообщение можно заменить или убрать.
            if let Some(own) = self
                .plugin_event(Event::UnknownCommand, uuid, || format!("{line}\n{msg}"))
                .await
                .filter(|r| !r.is_empty())
            {
                if own == "-" {
                    return Ok(Flow::Done);
                }
                msg = own;
            }
            conn.send(&text::system_chat_json(ids.system_chat, &msg, false))
                .await?;
        }
        Ok(Flow::Done)
    }

    /// Подсказки команд.
    pub(super) async fn on_command_suggestion(
        &self,
        conn: &mut Connection,
        me: &Online,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let tx = r.var_int()?;
        let typed = r.string(32500)?.to_owned();
        let line = typed.strip_prefix('/').unwrap_or(&typed).to_owned();
        // Литералы клиент берёт из пакета `commands`; сервер
        // добавляет то, что тот знать не может (имена плагинов
        // и цели от `ask_server`), поэтому его ответ не должен
        // затирать дерево пустым списком.
        let source = crate::play::commands::dispatch::Source::player(
            uuid,
            me.entry.name.as_str(),
            self.op_level(uuid),
        );
        let mut matches = crate::play::commands::suggestions(self, &source, &line);
        let reply = self
            .plugin_event(Event::TabComplete, uuid, || line.clone())
            .await
            .unwrap_or_default();
        matches.extend(reply.lines().filter(|l| !l.is_empty()).map(str::to_owned));
        matches.sort();
        matches.dedup();
        // Заменяемый участок — текущее слово после пробела.
        let at = typed.rfind(' ').map_or(0, |i| i + 1);
        let mut start = typed[..at].chars().count() as i32;
        let mut length = typed[at..].chars().count() as i32;
        // `AsyncPlayerSendSuggestionsEvent`: плагины правят или отменяют набор.
        if let Some(reply) = self
            .plugin_event(Event::SendSuggestions, uuid, || {
                format!("{start} {length}\n{typed}\n{}", matches.join("\n"))
            })
            .await
            .filter(|r| !r.is_empty())
        {
            let mut lines = reply.lines();
            let head = lines.next().unwrap_or("");
            if head == "c" {
                return Ok(Flow::Done);
            }
            if let Some((s, l)) = head.split_once(' ') {
                start = s.parse().unwrap_or(start);
                length = l.parse().unwrap_or(length);
                matches = lines.map(str::to_owned).collect();
            }
        }
        let matches: Vec<&str> = matches.iter().map(String::as_str).collect();
        conn.send(&text::command_suggestions(
            ids.command_suggestions,
            tx,
            start,
            length,
            &matches,
        ))
        .await?;
        Ok(Flow::Done)
    }

    /// Сообщение чата.
    pub(super) async fn on_chat(
        &self,
        conn: &mut Connection,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let text = play::read_chat_message(r)?.to_owned();
        if let Some(reason) = chat_violation(&text, &mut sess.chat_spam, self.op_level(uuid) > 0) {
            conn.send(&text::disconnect_json(ids.disconnect, reason))
                .await?;
            conn.flush().await?;
            return Ok(Flow::Close);
        }
        self.say(uuid, &me.entry.name, &text).await;
        Ok(Flow::Done)
    }
}
