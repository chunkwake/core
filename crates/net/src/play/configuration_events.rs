//! Плагины и фаза configuration: команды `PlayerConfigurationConnection`,
//! ссылки сервера и повторная configuration (`reenterConfiguration`).

use super::PlayPlan;
use crate::configuration::{ClientState, ConfigUser, ConfigurationHooks, ConfigurationPlan};
use crate::live::{Control, Event};
use crate::{Connection, LoggedIn, NetError};
use chunkwake_protocol::Reader;
use chunkwake_units::own_unit;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

/// Состояние плана, нужное фазе configuration.
#[derive(Default)]
pub(super) struct ConfigurationState {
    /// Очереди команд соединениям, которые сейчас в configuration.
    commands: Mutex<HashMap<Uuid, mpsc::UnboundedSender<String>>>,
    users: Mutex<HashMap<Uuid, ConfigUser>>,
    /// Ссылки сервера (`Server.getServerLinks`), строки пакета.
    links: Mutex<String>,
    plan: OnceLock<Arc<ConfigurationPlan>>,
    /// Игроки, чью сессию надо увести в configuration.
    reconfigure: Mutex<HashSet<Uuid>>,
}

impl ConfigurationHooks for PlayPlan {
    fn open(&self, user: &ConfigUser) -> mpsc::UnboundedReceiver<String> {
        let (tx, rx) = mpsc::unbounded_channel();
        let state = &self.configuration;
        state.commands.lock().unwrap().insert(user.uuid, tx);
        state.users.lock().unwrap().insert(user.uuid, user.clone());
        rx
    }

    fn close(&self, uuid: Uuid) {
        self.configuration.commands.lock().unwrap().remove(&uuid);
        // Соединение у плагинов больше не в configuration.
        if let Some(h) = self
            .hooks()
            .filter(|h| h.listens(Event::ConfigurationClosed))
        {
            let _ = h.event(Event::ConfigurationClosed, uuid, String::new());
        }
    }

    fn event(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: String,
        off_main: bool,
    ) -> Option<oneshot::Receiver<String>> {
        let h = self.hooks().filter(|h| h.listens(kind))?;
        if off_main {
            h.event_async(kind, uuid, arg)
        } else {
            h.event(kind, uuid, arg)
        }
    }

    fn server_links(&self) -> String {
        self.configuration.links.lock().unwrap().clone()
    }
}

#[own_unit]
impl PlayPlan {
    /// План configuration для повторного входа в неё.
    pub fn set_configuration(&self, plan: Arc<ConfigurationPlan>) {
        let _ = self.configuration.plan.set(plan);
    }

    /// Ссылки сервера на старте (`bug-report-link`).
    pub fn set_server_links(&self, lines: String) {
        *self.configuration.links.lock().unwrap() = lines;
    }

    /// `serverlinks get` / `serverlinks set <строки>`.
    pub(super) fn server_links_request(&self, rest: &str) -> String {
        if let Some(lines) = rest.strip_prefix("set") {
            self.set_server_links(lines.trim_start_matches(' ').to_owned());
            return String::new();
        }
        self.server_links()
    }

    /// `config <uuid> <команда>`: соединение в configuration (или игрок,
    /// которого туда возвращают). `0` — соединения нет.
    pub(super) fn configuration_request(&self, rest: &str) -> String {
        let (uuid, line) = rest.split_once(' ').unwrap_or((rest, ""));
        let Ok(uuid) = uuid.parse::<Uuid>() else {
            return "0".into();
        };
        if line == "reconfigure" {
            let online = self.hub.players.lock().unwrap().contains_key(&uuid);
            if !online || self.configuration.plan.get().is_none() {
                return "0".into();
            }
            self.configuration.reconfigure.lock().unwrap().insert(uuid);
            self.push_control(uuid, Control::Wake);
            return "1".into();
        }
        let sent = self
            .configuration
            .commands
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|tx| tx.send(line.to_owned()).is_ok());
        if !sent && let Some(lines) = line.strip_prefix("links ") {
            // Игрок уже в мире (`Player.sendLinks`).
            self.send_to(
                uuid,
                chunkwake_protocol::configuration::server_links(
                    self.ids.server_links,
                    &crate::configuration::links(lines),
                ),
            );
            return "1".into();
        }
        u8::from(sent).to_string()
    }

    /// Сессии пора закончиться ради configuration.
    pub(super) fn leaving_for_configuration(&self, uuid: Uuid) -> bool {
        self.configuration
            .reconfigure
            .lock()
            .unwrap()
            .contains(&uuid)
    }

    /// После выхода из мира: `start_configuration`, подтверждение клиента,
    /// `PlayerConnectionReconfigureEvent` и ожидание
    /// `completeReconfiguration()`. `true` — снова в play.
    pub(super) async fn reenter_configuration(
        &self,
        player: &mut LoggedIn,
        conn: &mut Connection,
    ) -> Result<bool, NetError> {
        if !self
            .configuration
            .reconfigure
            .lock()
            .unwrap()
            .remove(&player.uuid)
        {
            return Ok(false);
        }
        let user = self
            .configuration
            .users
            .lock()
            .unwrap()
            .get(&player.uuid)
            .cloned();
        let (Some(plan), Some(user)) = (self.configuration.plan.get(), user) else {
            return Ok(false);
        };
        let mut packet = chunkwake_protocol::Writer::new();
        packet.var_int(self.ids.start_configuration);
        conn.send(&packet.buf).await?;
        // Всё, что клиент успел отправить из мира, уже некому разбирать.
        loop {
            let packet = conn.read_packet().await?;
            if Reader::new(&packet).var_int()? == self.ids.sb_configuration_acknowledged {
                break;
            }
        }
        let state = ClientState {
            client: player.client,
            channels: player.channels.clone(),
            locale: player.locale.clone(),
            brand: player.brand.clone(),
        };
        let Some(state) = plan.reconfigure(conn, (self, &user), state).await? else {
            return Ok(false);
        };
        player.client = state.client;
        player.channels = state.channels;
        player.locale = state.locale;
        player.brand = state.brand;
        Ok(true)
    }
}
