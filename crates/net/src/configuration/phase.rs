//! События фазы configuration (Paper) и обмен с плагинами, пока клиент в ней:
//! команды `PlayerConfigurationConnection`, ответы клиента, keep-alive.

use super::{ConfigurationPlan, json_to_nbt};
use crate::live::Event;
use crate::{Connection, NetError};
use chunkwake_protocol::Reader;
use chunkwake_protocol::configuration::{self as cfg, ClientInfo};
use chunkwake_protocol::packets::ProfileProperty;
use chunkwake_protocol::text::disconnect_json;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use uuid::Uuid;

const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// Молчание клиента (не отвечает и на keep-alive).
const SILENCE: Duration = Duration::from_secs(30);

/// Пакеты, тело которых Java собирает сама (`send <имя> <hex>`).
pub(super) const PLUGIN_PACKETS: [&str; 9] = [
    "store_cookie",
    "cookie_request",
    "reset_chat",
    "transfer",
    "custom_report_details",
    "custom_payload",
    "resource_pack_push",
    "resource_pack_pop",
    "clear_dialog",
];

/// Кто подключается: то, что плагины видят через `PlayerConfigurationConnection`.
#[derive(Clone, Debug)]
pub struct ConfigUser {
    pub uuid: Uuid,
    pub name: String,
    pub addr: SocketAddr,
    /// Хост и порт из handshake.
    pub host: String,
    pub port: u16,
    pub transferred: bool,
    pub properties: Vec<ProfileProperty>,
}

/// Сторона плагинов (реализует игровой план).
pub trait ConfigurationHooks: Send + Sync {
    /// Начало фазы: команды плагинов этому соединению.
    fn open(&self, user: &ConfigUser) -> mpsc::UnboundedReceiver<String>;
    fn close(&self, uuid: Uuid);
    /// `None` — слушателей нет. `off_main` — вне потока плагинов (обработчик
    /// вправе ждать ответа клиента сколько угодно).
    fn event(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: String,
        off_main: bool,
    ) -> Option<oneshot::Receiver<String>>;
    /// Ссылки сервера: строки `t <номер вида> <url>` / `c <url> <JSON>`.
    fn server_links(&self) -> String;
}

/// Что клиент сообщил о себе за фазу.
#[derive(Clone, Debug)]
pub struct ClientState {
    pub client: ClientInfo,
    pub channels: Vec<String>,
    pub locale: String,
    pub brand: String,
}

impl Default for ClientState {
    fn default() -> Self {
        Self {
            client: ClientInfo::DEFAULT,
            channels: Vec::new(),
            locale: "en_us".into(),
            brand: String::new(),
        }
    }
}

pub(super) enum Step {
    /// Пакет, который разбирает вызывающий (id и тело).
    Packet(i32, Vec<u8>),
    /// Ответ ожидаемого события.
    Reply(String),
    /// `completeReconfiguration()`.
    Complete,
    /// Соединение закрыто сервером.
    Closed,
}

pub(super) struct Phase<'a> {
    pub(super) plan: &'a ConfigurationPlan,
    pub(super) conn: &'a mut Connection,
    pub(super) state: ClientState,
    plugins: Option<(&'a dyn ConfigurationHooks, &'a ConfigUser)>,
    commands: Option<mpsc::UnboundedReceiver<String>>,
    cookies: Vec<String>,
    /// Разбор прошлого статуса ресурс-пака плагинами.
    pack_notice: Option<oneshot::Receiver<String>>,
    /// Плагин уже вызвал `completeReconfiguration()` (и прямо из события).
    pub(super) completed: bool,
    heard: Instant,
    alive: Instant,
}

/// Закрывает соединение у плагинов при любом исходе, в том числе обрыве.
impl Drop for Phase<'_> {
    fn drop(&mut self) {
        if let Some((hooks, user)) = self.plugins {
            hooks.close(user.uuid);
        }
    }
}

enum Wake {
    Reply(String),
    Command(String),
    Packet(Result<Vec<u8>, NetError>),
    Timer,
}

impl<'a> Phase<'a> {
    pub(super) fn new(
        plan: &'a ConfigurationPlan,
        conn: &'a mut Connection,
        plugins: Option<(&'a dyn ConfigurationHooks, &'a ConfigUser)>,
        state: ClientState,
    ) -> Self {
        let commands = plugins.map(|(h, u)| h.open(u));
        Self {
            plan,
            conn,
            state,
            plugins,
            commands,
            cookies: Vec::new(),
            pack_notice: None,
            completed: false,
            heard: Instant::now(),
            alive: Instant::now() + KEEP_ALIVE,
        }
    }

    /// Первая часть аргумента событий: сведения о соединении и клиенте.
    fn head(&self) -> String {
        let Some((_, user)) = self.plugins else {
            return String::new();
        };
        head(user, &self.state)
    }

    /// Следующий шаг: пакет клиента, ответ события или команда плагина.
    pub(super) async fn next(
        &mut self,
        mut reply: Option<&mut oneshot::Receiver<String>>,
    ) -> Result<Step, NetError> {
        loop {
            let wake = {
                let waits_reply = reply.is_some();
                let event = async {
                    match reply.as_mut() {
                        Some(rx) => (&mut **rx).await.unwrap_or_default(),
                        None => std::future::pending().await,
                    }
                };
                let command = async {
                    match self.commands.as_mut() {
                        Some(rx) => match rx.recv().await {
                            Some(line) => line,
                            None => std::future::pending().await,
                        },
                        None => std::future::pending().await,
                    }
                };
                // Без плагинов keep-alive не нужен: фаза короткая.
                let timed = self.plugins.is_some();
                let alive = self.alive;
                tokio::select! {
                    // Команды, отданные из обработчика, уходят раньше его ответа.
                    biased;
                    line = command => Wake::Command(line),
                    text = event, if waits_reply => Wake::Reply(text),
                    _ = tokio::time::sleep_until(alive), if timed => Wake::Timer,
                    packet = self.conn.read_packet() => Wake::Packet(packet),
                }
            };
            match wake {
                Wake::Reply(text) => return Ok(Step::Reply(text)),
                Wake::Command(line) => {
                    if let Some(step) = self.command(&line).await? {
                        return Ok(step);
                    }
                    self.conn.flush().await?;
                }
                Wake::Timer => {
                    if self.heard.elapsed() > SILENCE {
                        return Err(NetError::Timeout);
                    }
                    self.alive = Instant::now() + KEEP_ALIVE;
                    if let Some(id) = self.plan.ids.keep_alive {
                        let payload = self.heard.elapsed().as_millis() as i64;
                        self.conn
                            .send(&chunkwake_protocol::play::keep_alive(id, payload))
                            .await?;
                        self.conn.flush().await?;
                    }
                }
                Wake::Packet(Ok(packet)) => {
                    self.heard = Instant::now();
                    let mut r = Reader::new(&packet);
                    let id = r.var_int()?;
                    if let Some(step) = self.packet(id, r).await? {
                        return Ok(step);
                    }
                }
                Wake::Packet(Err(NetError::Via(reason))) => {
                    let _ = self
                        .conn
                        .send(&cfg::disconnect(self.plan.ids.disconnect, &reason))
                        .await;
                    let _ = self.conn.flush().await;
                    return Err(NetError::Via(reason));
                }
                Wake::Packet(Err(error)) => return Err(error),
            }
        }
    }

    /// Пакеты, общие для всей фазы; остальные отдаются вызывающему.
    async fn packet(&mut self, id: i32, mut r: Reader<'_>) -> Result<Option<Step>, NetError> {
        let ids = &self.plan.ids;
        if id == ids.sb_client_information {
            if let Ok(language) = Reader::new(r.remaining()).string(16) {
                self.state.locale = language.to_owned();
            }
            self.state.client = cfg::read_client_information(&mut r)?;
        } else if id == ids.sb_pong {
            let _ = r.i32()?;
        } else if id == ids.sb_cookie_response {
            let (key, value) = chunkwake_protocol::play::read_cookie_response(&mut r)?;
            let asked = self.cookies.iter().position(|k| *k == key);
            let Some(at) = asked else {
                self.disconnect(
                    r#"{"translate":"multiplayer.disconnect.unexpected_query_response"}"#,
                )
                .await?;
                return Ok(Some(Step::Closed));
            };
            self.cookies.swap_remove(at);
            let data = value.map_or_else(
                || "-".to_owned(),
                |v| v.iter().map(|b| format!("{b:02x}")).collect(),
            );
            self.notify(Event::ConfigurationCookie, format!("{key}\n{data}"));
        } else if id == ids.sb_resource_pack {
            // Плагин может держать вход, пока пак не загрузится.
            let (pack, action) = (r.uuid()?, r.var_int()?);
            // Уведомления расходятся по потокам, а статусы плагин ждёт по
            // порядку: следующий — после разбора прошлого (или секунды, если
            // обработчик сам ждёт клиента).
            if let Some(last) = self.pack_notice.take() {
                let _ = tokio::time::timeout(Duration::from_secs(1), last).await;
            }
            self.pack_notice = self.notify(Event::ConfigurationPack, format!("{pack} {action}"));
        } else if id == ids.sb_custom_payload {
            // Моды объявляют каналы ещё до входа в мир; плагины узнают о них
            // после `PlayerJoinEvent`, как в Paper.
            let channel = r.string(32767)?;
            if channel == "minecraft:brand" {
                if let Ok(name) = Reader::new(r.remaining()).string(256) {
                    self.state.brand = name.to_owned();
                }
            } else if channel == "minecraft:register" {
                // Предел на клиента, а не на пакет: пакеты можно слать подряд.
                let room = crate::payload::MAX_CHANNELS.saturating_sub(self.state.channels.len());
                self.state.channels.extend(
                    crate::payload::register_names(r.remaining())
                        .into_iter()
                        .take(room),
                );
            }
        } else if id == ids.sb_custom_click_action {
            let action = r.string(32767)?.to_owned();
            let payload = click_payload(&mut r)?;
            self.notify(Event::ConfigurationClick, format!("{action}\n{payload}"));
        } else {
            return Ok(Some(Step::Packet(id, r.remaining().to_vec())));
        }
        Ok(None)
    }

    /// Уведомление без ожидания: вне потока плагинов, пока тот может ждать нас.
    fn notify(&self, kind: Event, tail: String) -> Option<oneshot::Receiver<String>> {
        let (hooks, user) = self.plugins?;
        let arg = format!("{}\n{tail}", self.head());
        hooks.event(kind, user.uuid, arg, true)
    }

    pub(super) async fn disconnect(&mut self, json: &str) -> Result<(), NetError> {
        self.conn
            .send(&disconnect_json(self.plan.ids.disconnect, json))
            .await?;
        self.conn.flush().await
    }

    /// Команда плагина: `send`, `dialog`, `links`, `disconnect`, `complete`.
    async fn command(&mut self, line: &str) -> Result<Option<Step>, NetError> {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "disconnect" => {
                self.disconnect(rest).await?;
                return Ok(Some(Step::Closed));
            }
            "complete" => {
                self.completed = true;
                return Ok(Some(Step::Complete));
            }
            "send" => {
                let (name, body) = rest.split_once(' ').unwrap_or((rest, ""));
                let Some(body) = unhex(body) else {
                    return Ok(None);
                };
                if name == "cookie_request"
                    && let Ok(key) = Reader::new(&body).string(32767)
                {
                    self.cookies.push(key.to_owned());
                }
                let id = self.plan.plugin_ids.iter().find(|(n, _)| *n == name);
                if let Some(&(_, id)) = id {
                    let mut w = chunkwake_protocol::Writer::new();
                    w.var_int(id);
                    w.buf.extend_from_slice(&body);
                    self.conn.send(&w.buf).await?;
                }
            }
            "dialog" => {
                if let (Some(id), Some(nbt)) = (self.plan.ids.show_dialog, self.plan.dialog(rest)) {
                    self.conn.send(&cfg::show_dialog(id, &nbt)).await?;
                }
            }
            "links" => self.send_links(rest).await?,
            _ => {}
        }
        Ok(None)
    }

    async fn send_links(&mut self, lines: &str) -> Result<(), NetError> {
        if let Some(id) = self.plan.ids.server_links {
            self.conn
                .send(&cfg::server_links(id, &links(lines)))
                .await?;
        }
        Ok(())
    }

    /// Событие с ответом: пока ждём, соединение живёт. `Ok(None)` — закрыто,
    /// пустая строка — слушателей нет или изменений нет.
    pub(super) async fn event(
        &mut self,
        kind: Event,
        off_main: bool,
        tail: &str,
    ) -> Result<Option<String>, NetError> {
        let Some((hooks, user)) = self.plugins else {
            return Ok(Some(String::new()));
        };
        let arg = format!("{}\n{tail}", self.head());
        let Some(mut rx) = hooks.event(kind, user.uuid, arg, off_main) else {
            return Ok(Some(String::new()));
        };
        loop {
            match self.next(Some(&mut rx)).await? {
                Step::Reply(text) => return Ok(Some(text)),
                Step::Closed => return Ok(None),
                Step::Packet(..) | Step::Complete => {}
            }
        }
    }

    /// Начало фазы, как `startConfiguration`: событие входа и ссылки сервера.
    /// `false` — соединение закрыто плагином.
    pub(super) async fn start(&mut self) -> Result<bool, NetError> {
        if self
            .event(Event::InitialConfigure, false, "")
            .await?
            .is_none()
        {
            return Ok(false);
        }
        let mut lines = match self.plugins {
            Some((hooks, _)) => hooks.server_links(),
            None => self.plan.links.clone(),
        };
        let Some(changed) = self.event(Event::LinksSend, false, &lines).await? else {
            return Ok(false);
        };
        if let Some(changed) = changed.strip_prefix('=') {
            lines = changed.to_owned();
        }
        if !lines.is_empty() {
            self.send_links(&lines).await?;
        }
        Ok(true)
    }

    /// Задачи перед `finish_configuration`: кодекс поведения и
    /// `AsyncPlayerConnectionConfigureEvent`. `false` — соединение закрыто.
    pub(super) async fn tasks(&mut self) -> Result<bool, NetError> {
        if !self.code_of_conduct().await? {
            return Ok(false);
        }
        Ok(self.event(Event::AsyncConfigure, true, "").await?.is_some())
    }

    /// `ServerCodeOfConductConfigurationTask`: ждём согласия клиента.
    async fn code_of_conduct(&mut self) -> Result<bool, NetError> {
        let mut text = choose(&self.plan.codes, &self.state.locale).to_owned();
        let Some(changed) = self.event(Event::CodeOfConductSend, false, &text).await? else {
            return Ok(false);
        };
        if let Some(changed) = changed.strip_prefix('=') {
            text = changed.to_owned();
        }
        let (Some(id), false) = (self.plan.ids.code_of_conduct, text.is_empty()) else {
            return Ok(true);
        };
        self.conn.send(&cfg::code_of_conduct(id, &text)).await?;
        loop {
            match self.next(None).await? {
                Step::Packet(id, _) if id == self.plan.ids.sb_accept_code_of_conduct => {
                    return Ok(true);
                }
                Step::Closed => return Ok(false),
                _ => {}
            }
        }
    }

    /// Отправить `finish_configuration` и дождаться подтверждения.
    pub(super) async fn finish(&mut self) -> Result<bool, NetError> {
        if let Some(finish) = self.plan.sync.last() {
            self.conn.send(finish).await?;
        }
        loop {
            match self.next(None).await? {
                Step::Packet(id, _) if id == self.plan.ids.sb_finish => return Ok(true),
                Step::Closed => return Ok(false),
                _ => {}
            }
        }
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Строка сведений, `minecraft:brand` и свойства профиля.
fn head(user: &ConfigUser, state: &ClientState) -> String {
    let word = |s: &str| -> String {
        let s: String = s
            .split('\0')
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if s.is_empty() { "-".into() } else { s }
    };
    let c = state.client;
    let properties = user
        .properties
        .iter()
        .map(|p| {
            format!(
                "{} {} {}",
                p.name,
                p.value,
                p.signature.as_deref().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\t");
    format!(
        "{} {} {} {} {} {} {} {} {} {} {} {}\n{}\n{}",
        user.name,
        user.addr.ip(),
        user.addr.port(),
        word(&user.host),
        user.port,
        u8::from(user.transferred),
        word(&state.locale),
        c.view_distance,
        c.skin_parts,
        c.main_hand,
        u8::from(c.text_filtering),
        u8::from(c.allows_listing),
        state.brand.replace('\n', " "),
        properties,
    )
}

/// Текст кодекса для языка клиента: он, `en_us`, иначе первый по алфавиту.
fn choose<'a>(codes: &'a std::collections::BTreeMap<String, String>, locale: &str) -> &'a str {
    codes
        .get(&locale.to_lowercase())
        .or_else(|| codes.get("en_us"))
        .or_else(|| codes.values().next())
        .map_or("", String::as_str)
}

/// Строки ссылок в записи пакета `server_links`.
pub(crate) fn links(lines: &str) -> Vec<(cfg::LinkLabel, String)> {
    lines
        .lines()
        .filter_map(|line| {
            let (tag, rest) = line.split_once(' ')?;
            let (first, rest) = rest.split_once(' ')?;
            match tag {
                "t" => Some((cfg::LinkLabel::Known(first.parse().ok()?), rest.to_owned())),
                "c" => Some((
                    cfg::LinkLabel::Custom(serde_json::from_str(rest).ok()?),
                    first.to_owned(),
                )),
                _ => None,
            }
        })
        .collect()
}

/// Данные `custom_click_action` (длина и сетевой NBT) как SNBT; пусто — нет.
fn click_payload(r: &mut Reader<'_>) -> Result<String, NetError> {
    let len = r.var_int()?;
    let data = r.remaining();
    let data = &data[..data.len().min(len.max(0) as usize)];
    // Диалоги шлют compound; безымянный корень дополняется пустым именем.
    if data.first() != Some(&10) {
        return Ok(String::new());
    }
    let mut named = vec![10, 0, 0];
    named.extend_from_slice(&data[1..]);
    Ok(chunkwake_world::nbt::read_root(&named)
        .map(|c| snbt(&chunkwake_world::nbt::Tag::Compound(c)))
        .unwrap_or_default())
}

fn snbt(tag: &chunkwake_world::nbt::Tag) -> String {
    use chunkwake_world::nbt::Tag;
    let quote = |s: &str| {
        let s = s
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        format!("\"{s}\"")
    };
    let list = |head: &str, items: Vec<String>| format!("[{head}{}]", items.join(","));
    match tag {
        Tag::Byte(v) => format!("{v}b"),
        Tag::Short(v) => format!("{v}s"),
        Tag::Int(v) => v.to_string(),
        Tag::Long(v) => format!("{v}L"),
        Tag::Float(v) => format!("{v}f"),
        Tag::Double(v) => format!("{v}d"),
        Tag::String(s) => quote(s),
        Tag::ByteArray(a) => list("B;", a.iter().map(|v| format!("{v}b")).collect()),
        Tag::IntArray(a) => list("I;", a.iter().map(i32::to_string).collect()),
        Tag::LongArray(a) => list("L;", a.iter().map(|v| format!("{v}L")).collect()),
        Tag::List(a) => list("", a.iter().map(snbt).collect()),
        Tag::Compound(c) => {
            let fields: Vec<String> = c
                .iter()
                .map(|(k, v)| format!("{}:{}", quote(k), snbt(v)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
    }
}

#[chunkwake_units::own_unit]
impl ConfigurationPlan {
    /// Диалог для `show_dialog` внутри configuration: там он всегда целиком в
    /// пакете. `spec` — JSON записи или ключ записи реестра (`ns:path`).
    fn dialog(&self, spec: &str) -> Option<Vec<u8>> {
        let text = if spec.starts_with('{') {
            spec.to_owned()
        } else {
            let (ns, path) = spec.split_once(':').unwrap_or(("minecraft", spec));
            let dir = self.data_dir.as_ref()?;
            let file = dir.join("data").join(ns).join("dialog");
            std::fs::read_to_string(file.join(format!("{path}.json"))).ok()?
        };
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(chunkwake_world::nbt::write_network_tag(&json_to_nbt(&json)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_of_conduct_by_language() {
        let mut codes = std::collections::BTreeMap::new();
        assert_eq!(choose(&codes, "en_us"), "");
        codes.insert("de_de".to_owned(), "de".to_owned());
        assert_eq!(choose(&codes, "ru_ru"), "de");
        codes.insert("en_us".to_owned(), "en".to_owned());
        codes.insert("ru_ru".to_owned(), "ru".to_owned());
        assert_eq!(choose(&codes, "RU_RU"), "ru");
        assert_eq!(choose(&codes, "fr_fr"), "en");
    }

    #[test]
    fn server_link_lines() {
        let got =
            links("t 0 https://a.example/bugs\nc https://b.example {\"text\":\"Сайт наш\"}\nx");
        assert_eq!(got.len(), 2);
        assert!(matches!(got[0].0, cfg::LinkLabel::Known(0)));
        assert_eq!(got[1].1, "https://b.example");
    }

    /// Плагин: меняет ссылки, в асинхронном событии шлёт пакет, а при
    /// повторной configuration сразу завершает её из обработчика.
    #[derive(Default)]
    struct Plugin {
        commands: std::sync::Mutex<Option<mpsc::UnboundedSender<String>>>,
        closed: std::sync::atomic::AtomicUsize,
        /// Ответ асинхронного события: ждёт статуса ресурс-пака.
        held: std::sync::Mutex<Option<oneshot::Sender<String>>>,
    }

    impl ConfigurationHooks for Plugin {
        fn open(&self, _: &ConfigUser) -> mpsc::UnboundedReceiver<String> {
            let (tx, rx) = mpsc::unbounded_channel();
            *self.commands.lock().unwrap() = Some(tx);
            rx
        }

        fn close(&self, _: Uuid) {
            self.closed
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }

        fn event(
            &self,
            kind: Event,
            _: Uuid,
            arg: String,
            _: bool,
        ) -> Option<oneshot::Receiver<String>> {
            let command = |line: &str| {
                let tx = self.commands.lock().unwrap().clone().unwrap();
                tx.send(line.to_owned()).unwrap();
            };
            let reply = match kind {
                Event::LinksSend => "=t 0 https://a.example",
                Event::AsyncConfigure => {
                    command("send reset_chat ");
                    let (tx, rx) = oneshot::channel();
                    *self.held.lock().unwrap() = Some(tx);
                    return Some(rx);
                }
                Event::ConfigurationPack => {
                    let want = format!("{} 0", Uuid::from_u128(7));
                    assert_eq!(arg.lines().last(), Some(want.as_str()));
                    let held = self.held.lock().unwrap().take().unwrap();
                    held.send(String::new()).unwrap();
                    return None;
                }
                Event::Reconfigure => {
                    command("complete");
                    ""
                }
                _ => return None,
            };
            let (tx, rx) = oneshot::channel();
            tx.send(reply.to_owned()).unwrap();
            Some(rx)
        }

        fn server_links(&self) -> String {
            String::new()
        }
    }

    async fn expect(client: &mut Connection, id: i32) {
        let p = client.read_packet().await.unwrap();
        assert_eq!(Reader::new(&p).var_int().unwrap(), id);
    }

    #[tokio::test]
    async fn events_run_in_paper_order() {
        use chunkwake_data::packets::{Direction, PacketTable, State};
        // Фикстура урезана: дописываем пакеты этой фазы (номера 26.3).
        let mut table: serde_json::Value =
            serde_json::from_str(include_str!("../../../data/tests/fixtures/packets.json"))
                .unwrap();
        for (side, name, id) in [
            ("clientbound", "server_links", 17),
            ("clientbound", "code_of_conduct", 20),
            ("clientbound", "reset_chat", 6),
            ("clientbound", "keep_alive", 4),
            ("serverbound", "accept_code_of_conduct", 9),
            ("serverbound", "resource_pack", 6),
        ] {
            table["configuration"][side][format!("minecraft:{name}")] =
                serde_json::json!({ "protocol_id": id });
        }
        let packets = PacketTable::parse(&table.to_string()).unwrap();
        let cb = |n| {
            packets
                .id(State::Configuration, Direction::Clientbound, n)
                .unwrap()
        };
        let sb = |n| {
            packets
                .id(State::Configuration, Direction::Serverbound, n)
                .unwrap()
        };
        let registries = chunkwake_data::registries::RegistryData {
            synchronized: Vec::new(),
            tags: Vec::new(),
        };
        let codes = [("en_us".to_owned(), "rules".to_owned())];
        let plan = ConfigurationPlan::build(&packets, &registries, chunkwake_protocol::MC_VERSION)
            .unwrap()
            .with_code_of_conduct(codes.into_iter().collect());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut client = Connection::new(client);
        let mut server = Connection::new(listener.accept().await.unwrap().0);
        let user = ConfigUser {
            uuid: Uuid::nil(),
            name: "Steve".into(),
            addr,
            host: "localhost".into(),
            port: addr.port(),
            transferred: false,
            properties: Vec::new(),
        };
        let plugin = Plugin::default();

        let answer = async {
            expect(&mut client, cb("server_links")).await;
            expect(&mut client, cb("update_enabled_features")).await;
            expect(&mut client, cb("select_known_packs")).await;
            let mut w = chunkwake_protocol::Writer::new();
            w.var_int(sb("select_known_packs")).var_int(1);
            w.string("minecraft")
                .string("core")
                .string(chunkwake_protocol::MC_VERSION);
            client.send(&w.buf).await.unwrap();
            expect(&mut client, cb("update_tags")).await;
            expect(&mut client, cb("code_of_conduct")).await;
            client
                .send(&[sb("accept_code_of_conduct") as u8])
                .await
                .unwrap();
            expect(&mut client, cb("reset_chat")).await;
            // Событие держит вход, пока клиент не ответит о ресурс-паке.
            let mut w = chunkwake_protocol::Writer::new();
            w.var_int(sb("resource_pack"))
                .uuid(Uuid::from_u128(7))
                .var_int(0);
            client.send(&w.buf).await.unwrap();
            expect(&mut client, cb("finish_configuration")).await;
            client
                .send(&[sb("finish_configuration") as u8])
                .await
                .unwrap();
            // Повторная configuration: сразу `finish_configuration`.
            let p = client.read_packet().await.unwrap();
            assert_eq!(
                Reader::new(&p).var_int().unwrap(),
                cb("finish_configuration")
            );
            client
                .send(&[sb("finish_configuration") as u8])
                .await
                .unwrap();
            client.flush().await.unwrap();
        };
        let serve = async {
            let done = plan
                .run_with(&mut server, Some((&plugin, &user)))
                .await
                .unwrap();
            assert!(matches!(done, super::super::Outcome::Finished(..)));
            let again = plan
                .reconfigure(&mut server, (&plugin, &user), ClientState::default())
                .await
                .unwrap();
            assert!(again.is_some());
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(serve, answer)
        })
        .await
        .unwrap();
        assert_eq!(plugin.closed.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn click_payload_is_snbt() {
        use chunkwake_world::nbt::Tag;
        let tag = Tag::Compound(
            [("name".to_owned(), Tag::String("a \"b\"".into()))]
                .into_iter()
                .collect(),
        );
        let nbt = chunkwake_world::nbt::write_network_tag(&tag);
        let mut w = chunkwake_protocol::Writer::new();
        w.var_int(nbt.len() as i32);
        w.buf.extend_from_slice(&nbt);
        assert_eq!(
            click_payload(&mut Reader::new(&w.buf)).unwrap(),
            r#"{"name":"a \"b\""}"#
        );
    }
}
