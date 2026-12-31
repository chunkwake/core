//! chunkwake-net — приём соединений и состояния handshake/status/login.

pub mod auth;
pub mod chunkgen;
pub mod configuration;
pub mod crypto;
#[cfg(test)]
mod lang_keys_tests;
pub mod ops;
pub mod play;

pub use chunkwake_mechanics::{
    abilities, anvil, arrows, attributes, border, brewing, campfire, cause, click, clone_item,
    component_wire, dimension, dispense, enchanting, environment, fire, fluids, furnace,
    grindstone, hoppers, items, leash, live, loot, maps, minecart, nbt_path, orbs, par, payload,
    pistons, placement, player_nbt, potions, ray, redstone, side_chain, smithing, snbt, sounds,
    stack_nbt, support, survival, swing, tags, team, ticks, tnt, transform, weather, xp,
};
use chunkwake_mechanics::{plants, soil};
pub use chunkwake_mobs as mobs;

use bytes::BytesMut;
use chunkwake_protocol::ProtocolError;
use chunkwake_protocol::frame::FrameCodec;
use chunkwake_protocol::packets::{
    self, Handshake, LoginC2S, NextState, ProfileProperty, StatusC2S,
};
use crypto::{KeyExchange, SessionInfo, StreamCipher};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
pub use uuid::Uuid;

/// Версия игры, на которую рассчитан сервер (из `version.json` ванильного jar).
#[derive(Clone, Debug)]
pub struct GameVersion {
    pub name: String,
    pub protocol: i32,
}

#[derive(Clone, Debug)]
pub struct NetConfig {
    pub version: GameVersion,
    pub motd: String,
    pub max_players: usize,
    /// Порог сжатия; отрицательное значение выключает сжатие.
    pub compression_threshold: i32,
    pub online_mode: bool,
    /// Секрет modern Velocity forwarding. `Some` — вход принимается только
    /// от Velocity с подписанным `velocity:player_info`; Mojang session server
    /// при этом не вызывается.
    pub velocity_secret: Option<Vec<u8>>,
    /// Разрешает status ping в списке серверов.
    pub enable_status: bool,
    /// Базовый URL session server (по умолчанию Mojang).
    pub session_server: String,
    /// Фаза configuration; `None` — отдать соединение сразу после login.
    pub configuration: Option<Arc<configuration::ConfigurationPlan>>,
    /// Проверка входа (бан, белый список, места, плагины). `None` —
    /// проверяется только число мест.
    pub admit: Option<Admit>,
    /// Ответ на опрос списка серверов (`ServerListPingEvent`).
    pub ping: Option<Ping>,
}

/// Адрес, протокол, хост и порт из handshake и JSON ответа по умолчанию →
/// JSON ответа; `None` — не отвечать.
pub type PingFn = Arc<dyn Fn(SocketAddr, i32, &str, u16, String) -> Option<String> + Send + Sync>;

#[derive(Clone)]
pub struct Ping(pub PingFn);

impl std::fmt::Debug for Ping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ping(..)")
    }
}

/// Ответ на `PlayerHandshakeEvent`: `f <json>` (отказ) или `s <ip|-> <uuid|->`
/// и строки свойств `имя значение [подпись]`; `None` — без изменений.
pub type HandshakeFn = Arc<dyn Fn(SocketAddr, &str) -> Option<String> + Send + Sync>;

/// Подмены из `PlayerHandshakeEvent`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Spoof {
    ip: Option<std::net::IpAddr>,
    uuid: Option<Uuid>,
    properties: Option<Vec<ProfileProperty>>,
}

#[chunkwake_units::own_unit]
impl Spoof {
    /// `Err` — причина отказа (JSON).
    fn parse(reply: &str) -> Result<Self, String> {
        if let Some(json) = reply.strip_prefix("f ") {
            return Err(json.to_owned());
        }
        let mut lines = reply.lines();
        let Some(head) = lines.next().and_then(|l| l.strip_prefix("s ")) else {
            return Ok(Self::default());
        };
        let mut head = head.split(' ');
        let ip = head.next().and_then(|v| v.parse().ok());
        let uuid = head.next().and_then(|v| v.parse().ok());
        let properties: Vec<ProfileProperty> = lines
            .filter_map(|line| {
                let mut f = line.splitn(3, ' ');
                Some(ProfileProperty {
                    name: f.next()?.to_owned(),
                    value: f.next()?.to_owned(),
                    signature: f.next().map(str::to_owned),
                })
            })
            .collect();
        Ok(Self {
            ip,
            uuid,
            properties: (!properties.is_empty()).then_some(properties),
        })
    }
}

/// Проверка входа после авторизации: имя, uuid, адрес, свойства профиля и
/// «мест нет». `Some(json причины)` — отказать (JSON-компонент).
pub type AdmitFn =
    Arc<dyn Fn(&str, Uuid, SocketAddr, &[ProfileProperty], bool) -> Option<String> + Send + Sync>;

/// Проверка входа. Отдельный тип, потому что замыкание не реализует `Debug`.
#[derive(Clone)]
pub struct Admit(pub AdmitFn);

impl std::fmt::Debug for Admit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Admit(..)")
    }
}

/// Игрок, прошедший login и перешедший в состояние configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedIn {
    pub name: String,
    pub uuid: Uuid,
    pub addr: SocketAddr,
    pub properties: Vec<ProfileProperty>,
    /// Настройки клиента из configuration (обзор, рука, части скина).
    pub client: chunkwake_protocol::configuration::ClientInfo,
    /// Каналы плагинов, объявленные клиентом в configuration.
    pub channels: Vec<String>,
    /// Язык клиента (`en_us`) и его `minecraft:brand`.
    pub locale: String,
    pub brand: String,
}

#[derive(Debug)]
pub enum NetError {
    Io(std::io::Error),
    Protocol(ProtocolError),
    Timeout,
    /// ViaVersion закрыл сессию со своей причиной (кик в play).
    Via(String),
}

impl From<std::io::Error> for NetError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<ProtocolError> for NetError {
    fn from(e: ProtocolError) -> Self {
        Self::Protocol(e)
    }
}

pub struct Server {
    config: NetConfig,
    /// Входящие и играющие сессии занимают место до закрытия соединения.
    admission: AtomicUsize,
    /// Только играющие сессии показываются в статусе сервера.
    online: AtomicUsize,
    http: reqwest::Client,
    /// Случайный UUID сессии сервера; клиент получает его в login_finished.
    session_id: Uuid,
    /// Перевод протокола для клиентов других версий (ставит мост с ViaVersion).
    translator: std::sync::OnceLock<Arc<dyn translate::Translator>>,
    tap: std::sync::OnceLock<Arc<dyn translate::Translator>>,
    /// `PlayerHandshakeEvent`: адрес и хост входа → ответ плагинов.
    configuration_hooks: std::sync::OnceLock<Arc<dyn configuration::ConfigurationHooks>>,
    handshake: std::sync::OnceLock<HandshakeFn>,
    /// Незавершённые входы по адресу: один IP не должен занимать весь
    /// глобальный `MAX_PENDING_LOGINS`.
    pending_by_ip: std::sync::Mutex<std::collections::HashMap<std::net::IpAddr, usize>>,
}

const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Клиент, переставший читать, держал `flush` вечно: сессия не видела ни
/// таймаута keep-alive, ни кика, ни остановки сервера.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// Срок от соединения до входа в игру (рукопожатие, вход, конфигурация).
const LOGIN_TIMEOUT: Duration = Duration::from_secs(120);
/// Сколько соединений одновременно может находиться на пути к игре.
const MAX_PENDING_LOGINS: usize = 1024;
/// Сколько незавершённых входов допускается с одного IP. Остальные
/// соединения с этого адреса отбрасываются до чтения рукопожатия. Петля и
/// прокси Velocity не считаются: там за одним адресом стоят все игроки (так же
/// `connection-throttle` в CraftBukkit пропускает 127.0.0.1).
const MAX_PENDING_PER_IP: usize = 8;
/// Первая версия протокола со сжатием (1.8).
const COMPRESSION_SINCE: i32 = 47;

#[chunkwake_units::own_unit]
impl Server {
    pub fn new(config: NetConfig) -> Arc<Self> {
        Arc::new(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("HTTP client"),
            config,
            admission: AtomicUsize::new(0),
            online: AtomicUsize::new(0),
            session_id: uuid::Builder::from_random_bytes(rand::random()).into_uuid(),
            translator: std::sync::OnceLock::new(),
            tap: std::sync::OnceLock::new(),
            handshake: std::sync::OnceLock::new(),
            pending_by_ip: std::sync::Mutex::new(std::collections::HashMap::new()),
            configuration_hooks: std::sync::OnceLock::new(),
        })
    }

    /// Ставит канал плагинов: соединения пойдут через него, если в конвейер
    /// сервера кто-то встроился (решает сам канал на каждом соединении).
    pub fn set_handshake(&self, hook: HandshakeFn) -> bool {
        self.handshake.set(hook).is_ok()
    }

    /// Плагины в фазе configuration (события Paper).
    pub fn set_configuration_hooks(
        &self,
        hooks: Arc<dyn configuration::ConfigurationHooks>,
    ) -> bool {
        self.configuration_hooks.set(hooks).is_ok()
    }

    pub fn set_tap(&self, tap: Arc<dyn translate::Translator>) -> bool {
        self.tap.set(tap).is_ok()
    }

    /// Ставит переводчик протокола: клиенты других версий пойдут через него.
    /// Ставится один раз (мост поднимает ViaVersion после старта сети).
    pub fn set_translator(&self, translator: Arc<dyn translate::Translator>) -> bool {
        self.translator.set(translator).is_ok()
    }

    /// Берёт место незавершённого входа для `ip`; `false` — с адреса уже
    /// висит `MAX_PENDING_PER_IP` соединений.
    fn reserve_pending_ip(&self, ip: std::net::IpAddr) -> bool {
        let shared = ip.to_canonical().is_loopback() || self.config.velocity_secret.is_some();
        let mut pending = self.pending_by_ip.lock().unwrap();
        let slot = pending.entry(ip).or_insert(0);
        if *slot >= MAX_PENDING_PER_IP && !shared {
            return false;
        }
        *slot += 1;
        true
    }

    fn release_pending_ip(&self, ip: std::net::IpAddr) {
        let mut pending = self.pending_by_ip.lock().unwrap();
        if let Some(slot) = pending.get_mut(&ip) {
            *slot -= 1;
            if *slot == 0 {
                pending.remove(&ip);
            }
        }
    }

    /// Принимает соединения бесконечно; каждый вошедший игрок передаётся в `on_login`.
    pub async fn serve<F>(
        self: Arc<Self>,
        listener: TcpListener,
        on_login: F,
    ) -> std::io::Result<()>
    where
        F: Fn(LoggedIn, Connection) + Send + Sync + 'static,
    {
        let (_tx, rx) = tokio::sync::watch::channel(false);
        self.serve_until(listener, rx, on_login).await
    }

    /// Останавливает приём и незавершённые входы при сигнале shutdown.
    pub async fn serve_until<F>(
        self: Arc<Self>,
        listener: TcpListener,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
        on_login: F,
    ) -> std::io::Result<()>
    where
        F: Fn(LoggedIn, Connection) + Send + Sync + 'static,
    {
        let on_login = Arc::new(on_login);
        let mut handshakes = tokio::task::JoinSet::new();
        loop {
            let (stream, addr) = tokio::select! {
                result = listener.accept() => result?,
                _ = shutdown.changed() => {
                    if *shutdown.borrow() { break; }
                    continue;
                }
                Some(_) = handshakes.join_next(), if !handshakes.is_empty() => continue,
            };
            // Незавершённых входов не больше предела: иначе поток соединений,
            // не дошедших до игры, съедал дескрипторы и память.
            if handshakes.len() >= MAX_PENDING_LOGINS {
                tracing::debug!(%addr, "too many pending logins, connection dropped");
                continue;
            }
            if !self.reserve_pending_ip(addr.ip()) {
                tracing::debug!(%addr, "too many pending logins from this IP, connection dropped");
                continue;
            }
            let ip_pending = IpPending {
                server: self.clone(),
                ip: addr.ip(),
            };
            let _ = stream.set_nodelay(true);
            let server = self.clone();
            let on_login = on_login.clone();
            handshakes.spawn(async move {
                let _ip_pending = ip_pending;
                // Срок на весь вход, а не на каждое чтение: байт раз в 29 секунд
                // держал соединение до игры бесконечно.
                match tokio::time::timeout(LOGIN_TIMEOUT, server.handle(stream, addr)).await {
                    Ok(Ok(Some((player, mut conn)))) => {
                        conn.online
                            .as_mut()
                            .expect("login reserved a slot")
                            .activate();
                        on_login(player, conn)
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => tracing::debug!(%addr, ?e, "connection closed"),
                    Err(_) => tracing::debug!(%addr, "login timed out"),
                }
            });
        }
        handshakes.abort_all();
        while handshakes.join_next().await.is_some() {}
        Ok(())
    }

    async fn handle(
        self: &Arc<Self>,
        stream: TcpStream,
        addr: SocketAddr,
    ) -> Result<Option<(LoggedIn, Connection)>, NetError> {
        let mut conn = Connection::new(stream);
        let mut packet = conn.read_packet().await?;
        let mut hs = Handshake::decode(&packet)?;
        // Клиент другой версии: если переводчик её знает, всё дальнейшее
        // (и сам handshake — его версию переводчик переписывает на нашу)
        // идёт через сессию перевода.
        if hs.protocol_version != self.config.version.protocol
            && let Some(translator) = self.translator.get()
            && let Some(id) = translator.open(hs.protocol_version, addr)
        {
            tracing::debug!(%addr, protocol = hs.protocol_version, "translated connection");
            conn.translate_with(translator.clone(), id, hs.protocol_version);
        }
        // Плагин, встроившийся в конвейер сервера, видит соединение с рукопожатия.
        if let Some(tap) = self.tap.get()
            && let Some(id) = tap.open(hs.protocol_version, addr)
        {
            conn.tap_with(tap.clone(), id);
        }
        if conn.routed() {
            conn.receive_translated(&packet)?;
            packet = conn.read_packet().await?;
            hs = Handshake::decode(&packet)?;
        }
        match hs.next_state {
            NextState::Status => {
                if self.config.enable_status {
                    let from = (
                        addr,
                        hs.protocol_version,
                        hs.server_address.to_owned(),
                        hs.server_port,
                    );
                    self.status(&mut conn, from).await?;
                }
                Ok(None)
            }
            NextState::Login | NextState::Transfer => {
                if hs.protocol_version != self.config.version.protocol {
                    let msg = format!(
                        "Unsupported client version. Please use {}",
                        self.config.version.name
                    );
                    conn.send(&packets::login_disconnect(&text_json(&msg)))
                        .await?;
                    return Ok(None);
                }
                // `ServerHandshakePacketListenerImpl`: отказ или подмена адреса и профиля.
                let mut spoof = Spoof::default();
                if let Some(hook) = self.handshake.get() {
                    let (hook, host) = (hook.clone(), hs.server_address.to_owned());
                    if let Ok(Some(reply)) =
                        tokio::task::spawn_blocking(move || hook(addr, &host)).await
                    {
                        match Spoof::parse(&reply) {
                            Ok(set) => spoof = set,
                            Err(json) => {
                                conn.send(&packets::login_disconnect(&json)).await?;
                                return Ok(None);
                            }
                        }
                    }
                }
                let addr = spoof.ip.map_or(addr, |ip| SocketAddr::new(ip, addr.port()));
                let virtual_host = (
                    hs.server_address.to_owned(),
                    hs.server_port,
                    matches!(hs.next_state, NextState::Transfer),
                );
                self.login(conn, addr, spoof, virtual_host).await
            }
        }
    }

    fn status_json(&self) -> String {
        serde_json::json!({
            "version": { "name": self.config.version.name, "protocol": self.config.version.protocol },
            "players": {
                "max": self.config.max_players,
                "online": self.online.load(Ordering::Relaxed),
                "sample": []
            },
            "description": { "text": self.config.motd },
            "enforcesSecureChat": false
        })
        .to_string()
    }

    async fn status(
        &self,
        conn: &mut Connection,
        (addr, protocol, host, port): (SocketAddr, i32, String, u16),
    ) -> Result<(), NetError> {
        // Ответ на статус один на соединение, как в `ServerStatusPacketListenerImpl`:
        // второй запрос — разрыв, а не бесконечная раздача JSON.
        let mut answered = false;
        loop {
            let packet = conn.read_packet().await?;
            match StatusC2S::decode(&packet)? {
                StatusC2S::Request => {
                    if std::mem::replace(&mut answered, true) {
                        return Ok(());
                    }
                    let mut json = self.status_json();
                    if let Some(ping) = &self.config.ping {
                        let (ping, host) = (ping.0.clone(), host.clone());
                        // Плагины думают вне потока рантайма.
                        let reply = tokio::task::spawn_blocking(move || {
                            ping(addr, protocol, &host, port, json)
                        })
                        .await;
                        let Ok(Some(reply)) = reply else {
                            return Ok(());
                        };
                        json = reply;
                    }
                    conn.send(&packets::status_response(&json)).await?
                }
                StatusC2S::Ping(payload) => {
                    conn.send(&packets::pong(payload)).await?;
                    return Ok(());
                }
            }
        }
    }

    async fn login(
        self: &Arc<Self>,
        mut conn: Connection,
        addr: SocketAddr,
        spoof: Spoof,
        (host, port, transferred): (String, u16, bool),
    ) -> Result<Option<(LoggedIn, Connection)>, NetError> {
        let packet = conn.read_packet().await?;
        let LoginC2S::Start { name, .. } = LoginC2S::decode(&packet)? else {
            return Ok(None);
        };
        let name = name.to_owned();
        if !valid_name(&name) {
            conn.send(&packets::login_disconnect(&text_json("Invalid username")))
                .await?;
            return Ok(None);
        }
        let (name, uuid, properties, addr) = if let Some(secret) = &self.config.velocity_secret {
            match self.forward_velocity(&mut conn, secret).await? {
                Some(profile) => {
                    // Подписанный адрес прокси — это адрес игрока, а не
                    // адрес TCP-соединения с самим прокси. Бан-листы и
                    // события входа должны видеть настоящий.
                    let addr = profile
                        .address
                        .map_or(addr, |ip| SocketAddr::new(ip, addr.port()));
                    (profile.name, profile.uuid, profile.properties, addr)
                }
                None => return Ok(None),
            }
        } else {
            if self.config.online_mode {
                match self.authenticate(&mut conn, &name).await? {
                    Some(profile) => (profile.name, profile.uuid, profile.properties, addr),
                    None => return Ok(None),
                }
            } else {
                let uuid = packets::offline_uuid(&name);
                (name, uuid, Vec::new(), addr)
            }
        };
        // `PlayerHandshakeEvent`: UUID и свойства, названные плагином.
        let uuid = spoof.uuid.unwrap_or(uuid);
        let properties = spoof.properties.unwrap_or(properties);
        // Как `PlayerList.canPlayerLogin`: бан, белый список, места; решение
        // могут сменить плагины (`AsyncPlayerPreLoginEvent`, `PlayerLoginEvent`).
        // Бронируем место атомарно до асинхронной проверки плагинов: два
        // одновременных входа больше не получают последнее место вместе.
        let slot = OnlineGuard::reserve(self.clone());
        let full = slot.is_none();
        let denied = match &self.config.admit {
            Some(admit) => {
                let admit = admit.0.clone();
                let (n, p) = (name.clone(), properties.clone());
                // Плагины могут думать долго (база данных): поток рантайма не держим.
                match tokio::task::spawn_blocking(move || admit(&n, uuid, addr, &p, full)).await {
                    Ok(decision) => decision,
                    Err(error) => {
                        tracing::error!(%error, "login admission failed");
                        Some(text_json("Internal server error"))
                    }
                }
            }
            None => full.then(|| text_json("The server is full!")),
        };
        if let Some(reason) = denied {
            conn.send(&packets::login_disconnect(&reason)).await?;
            return Ok(None);
        }
        // Плагин вправе снять отказ из-за полного сервера, как PlayerLoginEvent.
        conn.online = Some(slot.unwrap_or_else(|| OnlineGuard::override_full(self.clone())));

        // Рассылки play кодируются общим `Hub.codec` с порогом сервера. У
        // клиентов Via (например, 1.7.10) проводной кодек может быть без
        // сжатия, поэтому входящие общие кадры разбираем именно этим кодеком.
        conn.shared_codec = FrameCodec {
            threshold: (self.config.compression_threshold >= 0)
                .then_some(self.config.compression_threshold as usize),
        };
        // Клиенты до 1.8 (протокол 47) сжатия не знают: ViaRewind гасит пакет
        // setup_compression, и кадры должны остаться несжатыми.
        let compress = self.config.compression_threshold >= 0
            && conn
                .client_protocol()
                .is_none_or(|p| p >= COMPRESSION_SINCE);
        if compress {
            conn.send(&packets::setup_compression(
                self.config.compression_threshold,
            ))
            .await?;
        }
        conn.send(&packets::login_success(
            uuid,
            &name,
            &properties,
            self.session_id,
            if compress {
                packets::OPTION_COMPRESSION
            } else {
                0
            },
        ))
        .await?;

        loop {
            let packet = conn.read_packet().await?;
            match LoginC2S::decode(&packet)? {
                LoginC2S::Acknowledged => break,
                LoginC2S::PluginResponse { .. } | LoginC2S::CookieResponse => continue,
                _ => return Ok(None),
            }
        }
        // Всё после login_acknowledged сжато в обе стороны.
        if compress {
            conn.codec.threshold = Some(self.config.compression_threshold as usize);
        }
        tracing::info!(%name, %uuid, %addr, "player logged in");
        let mut client = chunkwake_protocol::configuration::ClientInfo::DEFAULT;
        let mut channels = Vec::new();
        let (mut locale, mut brand) = (String::from("en_us"), String::new());
        if let Some(plan) = &self.config.configuration {
            let user = configuration::ConfigUser {
                uuid,
                name: name.clone(),
                addr,
                host,
                port,
                transferred,
                properties: properties.clone(),
            };
            let plugins = self
                .configuration_hooks
                .get()
                .map(|hooks| (hooks.as_ref(), &user));
            match plan.run_with(&mut conn, plugins).await? {
                configuration::Outcome::Finished(info, registered, language, name_) => {
                    (locale, brand) = (language, name_);
                    tracing::info!(%name, "configuration finished");
                    client = info;
                    channels = registered;
                }
                configuration::Outcome::Rejected => return Ok(None),
            }
        }
        Ok(Some((
            LoggedIn {
                name,
                uuid,
                addr,
                properties,
                client,
                channels,
                locale,
                brand,
            },
            conn,
        )))
    }

    /// Modern Velocity forwarding: запрос `velocity:player_info` и проверка
    /// HMAC-SHA256 от общего секрета. `Ok(None)` — прокси/клиент отключён.
    async fn forward_velocity(
        &self,
        conn: &mut Connection,
        secret: &[u8],
    ) -> Result<Option<auth::GameProfile>, NetError> {
        const MESSAGE_ID: i32 = 0;
        conn.send(&packets::login_plugin_request(
            MESSAGE_ID,
            velocity::CHANNEL,
            &[],
        ))
        .await?;
        loop {
            let packet = conn.read_packet().await?;
            match LoginC2S::decode(&packet)? {
                LoginC2S::PluginResponse { message_id, data } if message_id == MESSAGE_ID => {
                    let Some(data) = data else {
                        tracing::info!("velocity forwarding: proxy declined the request");
                        conn.send(&packets::login_disconnect(&text_json(
                            "Invalid proxy forwarding data",
                        )))
                        .await?;
                        return Ok(None);
                    };
                    return match velocity::parse(secret, data) {
                        Ok(profile) => Ok(Some(profile)),
                        Err(error) => {
                            tracing::info!(%error, "velocity forwarding rejected");
                            conn.send(&packets::login_disconnect(&text_json(
                                "Invalid proxy forwarding data",
                            )))
                            .await?;
                            Ok(None)
                        }
                    };
                }
                // Cookie-ответы не относятся к профилю; остальные пакеты в
                // этом состоянии означают, что вход идёт не через Velocity.
                LoginC2S::CookieResponse => continue,
                _ => {
                    tracing::info!("velocity forwarding: unexpected login packet");
                    conn.send(&packets::login_disconnect(&text_json(
                        "This server requires Velocity player info forwarding",
                    )))
                    .await?;
                    return Ok(None);
                }
            }
        }
    }

    /// Обмен ключами, проверка через session server и включение шифрования.
    /// `Ok(None)` — игрок отключён с сообщением.
    ///
    /// Порядок ванильный: шифрование включается только после ответа session
    /// server, поэтому отказ уходит открытым текстом.
    async fn authenticate(
        &self,
        conn: &mut Connection,
        name: &str,
    ) -> Result<Option<auth::GameProfile>, NetError> {
        let info = SessionInfo {
            protocol: self.config.version.protocol,
            salt: rand::random(),
            authenticate: true,
            player: name,
        };
        let Some(exchange) = KeyExchange::generate() else {
            tracing::error!("no system randomness for the login key exchange");
            return Ok(None);
        };
        conn.send(&packets::login_key(
            info.salt,
            crypto::SERVER_NAME,
            exchange.public_der(),
            info.authenticate,
        ))
        .await?;
        let packet = conn.read_packet().await?;
        let LoginC2S::Key {
            public_key,
            signature,
        } = LoginC2S::decode(&packet)?
        else {
            return Ok(None);
        };
        let Some(keys) = exchange
            .server_keys(public_key, &info)
            .filter(|keys| keys.verify(signature))
        else {
            tracing::warn!(%name, "login key signature mismatch, potential tampering detected");
            return Ok(None);
        };

        let server = &self.config.session_server;
        match auth::has_joined(&self.http, server, name, &keys.server_id).await {
            Ok(profile) => {
                conn.send(&packets::apply_options(packets::OPTION_ENCRYPTION))
                    .await?;
                let packet = conn.read_packet().await?;
                if LoginC2S::decode(&packet)? != LoginC2S::OptionsApplied {
                    return Ok(None);
                }
                conn.enable_encryption(keys.server_cipher());
                Ok(Some(profile))
            }
            Err(e) => {
                tracing::info!(%name, ?e, "authentication failed");
                let key = match e {
                    auth::AuthError::NotAuthenticated => "unverified_username",
                    auth::AuthError::Http(_) => "authservers_down",
                };
                let reason = serde_json::json!({
                    "translate": format!("multiplayer.disconnect.{key}")
                });
                conn.send(&packets::login_disconnect(&reason.to_string()))
                    .await?;
                Ok(None)
            }
        }
    }
}

fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn text_json(text: &str) -> String {
    serde_json::json!({ "text": text }).to_string()
}

/// Соединение с клиентом: шифрование, фрейминг и сжатие поверх TCP.
pub struct Connection {
    stream: TcpStream,
    buf: BytesMut,
    pub codec: FrameCodec,
    /// Кодек общих (широковещательных) кадров play: порог сервера, а не
    /// клиента. Нужен для `send_frames_translated`, когда Via-клиент без
    /// сжатия (до 1.8) получает кадры, закодированные `Hub.codec`.
    shared_codec: FrameCodec,
    cipher: Option<StreamCipher>,
    /// Закодированные, ещё не отправленные кадры (шифруются при `flush`).
    out: Vec<u8>,
    /// Сколько байт `out` уже записано в сокет. Переживает отмену `flush`
    /// (таймаут у вызывающего), поэтому повторная запись не дублирует кадры.
    out_pos: usize,
    /// Начало `out`, записанное до включения шифрования: уходит открытым.
    plain: usize,
    /// Сколько байт уже ушло в сокет: по разнице видно объём записи.
    written_bytes: u64,
    /// Перевод протокола для клиента другой версии.
    via: Option<translate::Session>,
    /// Канал плагинов, встроившихся в конвейер (PacketEvents); стоит между
    /// переводом и сервером, поэтому видит пакеты нашей версии.
    tap: Option<translate::Session>,
    /// Переведённые пакеты от клиента, которые сервер ещё не прочитал.
    inbox: VecDeque<Vec<u8>>,
    /// Место игрока на сервере: занято, пока жива сессия (`max-players`, статус).
    online: Option<OnlineGuard>,
    /// Игрок уже вышел: пакеты никуда не идут, ошибок записи нет.
    muted: bool,
}

/// Место незавершённого входа для одного IP; освобождается при завершении
/// задачи рукопожатия/входа.
struct IpPending {
    server: Arc<Server>,
    ip: std::net::IpAddr,
}

impl Drop for IpPending {
    fn drop(&mut self) {
        self.server.release_pending_ip(self.ip);
    }
}

/// Бронь места на время входа и игры; освобождается при закрытии соединения.
struct OnlineGuard {
    server: Arc<Server>,
    active: bool,
}

#[chunkwake_units::own_unit]
impl OnlineGuard {
    fn reserve(server: Arc<Server>) -> Option<Self> {
        server
            .admission
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < server.config.max_players).then_some(count + 1)
            })
            .ok()?;
        Some(Self {
            server,
            active: false,
        })
    }

    fn override_full(server: Arc<Server>) -> Self {
        server.admission.fetch_add(1, Ordering::AcqRel);
        Self {
            server,
            active: false,
        }
    }

    fn activate(&mut self) {
        debug_assert!(!self.active);
        self.active = true;
        self.server.online.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for OnlineGuard {
    fn drop(&mut self) {
        if self.active {
            self.server.online.fetch_sub(1, Ordering::Relaxed);
        }
        self.server.admission.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Неотправленный хвост (причина отключения после `send` и `return`) —
/// без ожидания, сколько примет сокет.
impl Drop for Connection {
    fn drop(&mut self) {
        for s in [&self.via, &self.tap].into_iter().flatten() {
            s.translator.close(s.id);
        }
        if self.out.is_empty() {
            return;
        }
        if let Some(c) = &mut self.cipher {
            c.encrypt(&mut self.out[self.plain..]);
        }
        let mut rest = &self.out[..];
        while !rest.is_empty() {
            match self.stream.try_write(rest) {
                Ok(n) if n > 0 => rest = &rest[n..],
                _ => break,
            }
        }
    }
}

/// Буфер вывода сбрасывается, дорастая до этого размера.
const OUT_LIMIT: usize = 64 * 1024;
/// Сколько памяти буфера держать после сброса.
const OUT_KEEP: usize = 256 * 1024;
/// Выше этого буфер ужимается: пачка чанков при входе игрока — единицы
/// мегабайт, и держать их за каждым соединением до конца сессии незачем.
///
/// Раньше ужимали всё, что больше `OUT_KEEP`, то есть на каждой пачке
/// 257 КиБ — а это переезд буфера и `memcpy`. Обычная пачка чанков при
/// входе (96 × ~4.7 КиБ) в новый порог влезает и остаётся на месте.
const OUT_MAX_KEEP: usize = 256 * 1024;

#[chunkwake_units::own_unit]
impl Connection {
    pub fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            buf: BytesMut::with_capacity(4096),
            codec: FrameCodec::default(),
            shared_codec: FrameCodec::default(),
            cipher: None,
            out: Vec::new(),
            out_pos: 0,
            plain: 0,
            written_bytes: 0,
            via: None,
            tap: None,
            inbox: VecDeque::new(),
            online: None,
            muted: false,
        }
    }

    /// Заглушить запись: команды плагинов вышедшему игроку меняют только его
    /// состояние. Снимается, если соединение живёт дальше (настройка).
    pub(crate) fn mute(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Дальше пакеты соединения идут через переводчик (сессия `id`).
    pub fn translate_with(
        &mut self,
        translator: Arc<dyn translate::Translator>,
        id: u64,
        protocol: i32,
    ) {
        self.via = Some(translate::Session {
            id,
            translator,
            protocol,
        });
    }

    /// Дальше пакеты соединения идут и через канал плагинов (сессия `id`).
    fn tap_with(&mut self, translator: Arc<dyn translate::Translator>, id: u64) {
        self.tap = Some(translate::Session {
            id,
            translator,
            protocol: 0,
        });
    }

    /// Версия протокола клиента, если соединение переводится.
    pub fn client_protocol(&self) -> Option<i32> {
        self.via.as_ref().map(|s| s.protocol)
    }

    /// Пакет от клиента — через переводчик; результат ждёт в `inbox`
    /// (серверу) и в буфере записи (ответы переводчика клиенту).
    pub fn receive_translated(&mut self, packet: &[u8]) -> Result<(), NetError> {
        self.translate(translate::Dir::Serverbound, Some(packet))
    }

    /// Идут ли пакеты через переводчика или канал плагинов.
    fn routed(&self) -> bool {
        self.via.is_some() || self.tap.is_some()
    }

    /// Проводит пакет по звеньям: клиент ↔ перевод ↔ канал плагинов ↔ сервер.
    /// `None` — забрать то, что звенья отправили сами.
    fn translate(&mut self, dir: translate::Dir, packet: Option<&[u8]>) -> Result<(), NetError> {
        use std::borrow::Cow;
        use translate::Dir;
        #[derive(Clone, Copy)]
        enum Link {
            Via,
            Tap,
        }
        // Куда идёт вышедшее из звена; `None` — на место: серверу или в сокет.
        let after = |link, dir| match (link, dir) {
            (Link::Via, Dir::Serverbound) => Some(Link::Tap),
            (Link::Tap, Dir::Clientbound) => Some(Link::Via),
            _ => None,
        };
        let mut queue: VecDeque<(Dir, Cow<'_, [u8]>, Option<Link>)> = VecDeque::new();
        let mut failed = None;
        let mut out = Vec::new();
        match packet {
            Some(p) => {
                let first = match dir {
                    Dir::Serverbound => Link::Via,
                    Dir::Clientbound => Link::Tap,
                };
                queue.push_back((dir, Cow::Borrowed(p), Some(first)));
            }
            None => {
                for (link, session) in [(Link::Tap, &self.tap), (Link::Via, &self.via)] {
                    let Some(s) = session else { continue };
                    if let Err(e) = s.translator.poll(s.id, &mut out) {
                        failed.get_or_insert(e);
                    }
                    let polled = out.drain(..);
                    queue.extend(polled.map(|(d, p)| (d, Cow::Owned(p), after(link, d))));
                }
            }
        }
        while let Some((dir, p, link)) = queue.pop_front() {
            let session = match link {
                None => {
                    match dir {
                        Dir::Serverbound => self.inbox.push_back(p.into_owned()),
                        Dir::Clientbound => self.codec.encode(&p, &mut self.out),
                    }
                    continue;
                }
                Some(Link::Via) => &self.via,
                Some(Link::Tap) => &self.tap,
            };
            let link = link.expect("checked above");
            let Some(s) = session else {
                queue.push_front((dir, p, after(link, dir)));
                continue;
            };
            if let Err(e) = s.translator.translate(s.id, dir, &p, &mut out) {
                failed.get_or_insert(e);
            }
            // Вышедшее идёт дальше раньше того, что ждёт в очереди.
            for (dir, p) in out.drain(..).rev() {
                queue.push_front((dir, Cow::Owned(p), after(link, dir)));
            }
        }
        // Причину отключения звено положило в буфер: её нужно отправить
        // клиенту пакетом disconnect, а не просто оборвать сокет.
        failed.map_or(Ok(()), |e| Err(NetError::Via(e)))
    }

    /// Кадры, закодированные для всех (сжатые общим порогом), — по одному
    /// пакету через звенья. Кадр, который канал плагинов не тронул, уходит как
    /// был: сжимать его заново для каждого получателя незачем.
    fn send_frames_translated(&mut self, frames: &[u8]) -> Result<(), NetError> {
        use translate::Dir;
        let mut buf = BytesMut::from(frames);
        let decode = self.shared_codec;
        let mut at = 0;
        while let Some(packet) = decode.decode(&mut buf)? {
            let end = frames.len() - buf.len();
            let frame = &frames[at..end];
            at = end;
            match (&self.via, &self.tap) {
                (None, Some(s)) if self.codec == decode => {
                    let mut out = Vec::new();
                    let result = s
                        .translator
                        .translate(s.id, Dir::Clientbound, &packet, &mut out);
                    for (dir, p) in out {
                        match dir {
                            Dir::Serverbound => self.inbox.push_back(p),
                            Dir::Clientbound if p == packet => self.out.extend_from_slice(frame),
                            Dir::Clientbound => self.codec.encode(&p, &mut self.out),
                        }
                    }
                    result.map_err(NetError::Via)?;
                }
                _ => self.translate(Dir::Clientbound, Some(&packet))?,
            }
        }
        Ok(())
    }

    /// Включает AES/CFB8 для обоих направлений. Уже принятые, но ещё не
    /// разобранные байты пришли после согласия клиента, то есть зашифрованы.
    pub fn enable_encryption(&mut self, mut cipher: StreamCipher) {
        self.plain = self.out.len();
        cipher.decrypt(&mut self.buf);
        self.cipher = Some(cipher);
    }

    /// Сколько байт уже ушло в сокет: по разнице видно объём записи.
    pub fn written(&self) -> u64 {
        self.written_bytes
    }

    pub async fn read_packet(&mut self) -> Result<Vec<u8>, NetError> {
        loop {
            if let Some(packet) = self.inbox.pop_front() {
                return Ok(packet);
            }
            // Ответ ждут на отправленное: сначала оно должно уйти.
            self.flush().await?;
            if let Some(packet) = self.codec.decode(&mut self.buf)? {
                if !self.routed() {
                    return Ok(packet);
                }
                // Переводчик мог съесть пакет (0 на выходе) или ответить
                // клиенту сам — тогда снова на круг.
                self.receive_translated(&packet)?;
                continue;
            }
            let start = self.buf.len();
            let n = tokio::time::timeout(READ_TIMEOUT, self.stream.read_buf(&mut self.buf))
                .await
                .map_err(|_| NetError::Timeout)??;
            if n == 0 {
                return Err(NetError::Io(std::io::ErrorKind::UnexpectedEof.into()));
            }
            if let Some(c) = &mut self.cipher {
                c.decrypt(&mut self.buf[start..]);
            }
        }
    }

    /// Отправляет уже закодированные `codec` кадры (общие для многих соединений):
    /// сжатие сделано один раз, здесь только шифрование и запись.
    ///
    /// Кадры пишутся по одному, без сборки в промежуточный буфер: пачка
    /// чанков — это сотни килобайт, и склеивать её только ради того, чтобы
    /// тут же скопировать в буфер соединения (под шифрование), значило
    /// платить двумя копиями вместо одной.
    pub async fn send_frames(&mut self, frames: &[u8]) -> Result<(), NetError> {
        if frames.is_empty() || self.muted {
            return Ok(());
        }
        if self.routed() {
            self.send_frames_translated(frames)?;
            return self.flush().await;
        }
        if self.out.is_empty() && self.cipher.is_none() {
            tokio::time::timeout(WRITE_TIMEOUT, self.stream.write_all(frames))
                .await
                .map_err(|_| NetError::Timeout)??;
            self.written_bytes += frames.len() as u64;
            return Ok(());
        }
        // Копия всё равно нужна: шифрование идёт на месте, по буферу записи.
        // Но она одна — та, что делает `extend_from_slice`, без промежуточной
        // сборки у вызывающего.
        self.out.extend_from_slice(frames);
        self.flush().await
    }

    /// Пишет кадр, который уже лежит готовым у отправителя: буфер соединения
    /// освобождается до копирования, чтобы не держать две копии пачки.
    pub async fn send_owned_frames(&mut self, mut frame: Vec<u8>) -> Result<(), NetError> {
        if self.muted {
            return Ok(());
        }
        if self.routed() {
            self.send_frames_translated(&frame)?;
            return self.flush().await;
        }
        if self.out.is_empty() && self.cipher.is_none() {
            tokio::time::timeout(WRITE_TIMEOUT, self.stream.write_all(&frame))
                .await
                .map_err(|_| NetError::Timeout)??;
            self.written_bytes += frame.len() as u64;
            return Ok(());
        }
        self.flush().await?;
        std::mem::swap(&mut self.out, &mut frame);
        self.flush().await
    }

    /// Кадр в буфер; уходит при `flush` (конец итерации сессии, чтение ответа)
    /// или при переполнении — один syscall на пачку, а не на пакет.
    pub async fn send(&mut self, packet: &[u8]) -> Result<(), NetError> {
        if self.muted {
            return Ok(());
        }
        if self.routed() {
            self.translate(translate::Dir::Clientbound, Some(packet))?;
        } else {
            self.codec.encode(packet, &mut self.out);
        }
        if self.out.len() >= OUT_LIMIT {
            self.flush().await?;
        }
        Ok(())
    }

    /// Шифрует буфер на месте и пишет его целиком.
    ///
    /// Отмена этой функции (таймаут у вызывающего, `select!`) не ломает
    /// соединение: прогресс записи хранится в `out_pos`, buffer не чистится
    /// и повторно не шифруется. Раньше отмена после шифрования оставляла
    /// зашифрованные байты в `out`, и следующая запись отправляла их повторно
    /// уже зашифрованными — поток разъезжался, сервер молча переставал
    /// разбирать команды.
    pub async fn flush(&mut self) -> Result<(), NetError> {
        if self.muted {
            return Ok(());
        }
        if self.routed() {
            // Что переводчик отправил сам (по таймеру) — с этой же записью.
            self.translate(translate::Dir::Clientbound, None)?;
        }
        if self.out_pos >= self.out.len() {
            self.out.clear();
            self.out_pos = 0;
            self.plain = 0;
            return Ok(());
        }
        if let Some(c) = &mut self.cipher {
            c.encrypt(&mut self.out[self.plain..]);
        }
        self.plain = self.out.len();
        while self.out_pos < self.out.len() {
            let n =
                tokio::time::timeout(WRITE_TIMEOUT, self.stream.write(&self.out[self.out_pos..]))
                    .await
                    .map_err(|_| NetError::Timeout)??;
            if n == 0 {
                return Err(NetError::Io(std::io::ErrorKind::WriteZero.into()));
            }
            self.out_pos += n;
            self.written_bytes += n as u64;
        }
        self.out.clear();
        self.out_pos = 0;
        self.plain = 0;
        if self.out.capacity() > OUT_MAX_KEEP {
            self.out.shrink_to(OUT_KEEP);
        }
        Ok(())
    }
}
pub mod translate;
pub mod velocity;

/// Запись небольшого JSON-файла через временный файл и переименование.
///
/// `std::fs::write` сначала обрезает старый файл: падение или нехватка места
/// посреди записи оставляли бы `ops.json`/`gamerules.json` пустыми, то есть
/// теряли бы всех операторов или все правила. Переименование подменяет файл
/// целиком; при ошибке временный удаляется, старый остаётся.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            Err(error)
        }
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;

    fn server(max_players: usize) -> Arc<Server> {
        Server::new(NetConfig {
            version: GameVersion {
                name: chunkwake_protocol::MC_VERSION.into(),
                protocol: chunkwake_protocol::PROTOCOL_VERSION,
            },
            motd: String::new(),
            max_players,
            compression_threshold: -1,
            online_mode: false,
            velocity_secret: None,
            enable_status: false,
            session_server: String::new(),
            configuration: None,
            admit: None,
            ping: None,
        })
    }

    #[test]
    fn concurrent_logins_share_only_one_free_slot() {
        let server = server(1);
        let release = Arc::new(std::sync::Barrier::new(17));
        let (tx, rx) = std::sync::mpsc::channel();
        let threads: Vec<_> = (0..16)
            .map(|_| {
                let server = server.clone();
                let release = release.clone();
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let slot = OnlineGuard::reserve(server);
                    tx.send(slot.is_some()).unwrap();
                    release.wait();
                })
            })
            .collect();
        let accepted = (0..16).filter(|_| rx.recv().unwrap()).count();
        assert_eq!(accepted, 1);
        assert_eq!(server.admission.load(Ordering::Relaxed), 1);
        release.wait();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(server.admission.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn plugin_override_and_disconnect_update_counters() {
        let server = server(1);
        let reserved = OnlineGuard::reserve(server.clone()).unwrap();
        assert!(OnlineGuard::reserve(server.clone()).is_none());
        let mut overridden = OnlineGuard::override_full(server.clone());
        overridden.activate();
        assert_eq!(server.online.load(Ordering::Relaxed), 1);
        assert_eq!(server.admission.load(Ordering::Relaxed), 2);
        drop(overridden);
        drop(reserved);
        assert_eq!(server.online.load(Ordering::Relaxed), 0);
        assert_eq!(server.admission.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn pending_logins_are_limited_per_ip() {
        let server = server(10);
        let ip: std::net::IpAddr = "192.0.2.1".parse().unwrap();
        let other: std::net::IpAddr = "192.0.2.2".parse().unwrap();
        let guards: Vec<IpPending> = (0..MAX_PENDING_PER_IP)
            .map(|_| {
                assert!(server.reserve_pending_ip(ip));
                IpPending {
                    server: server.clone(),
                    ip,
                }
            })
            .collect();

        assert!(!server.reserve_pending_ip(ip));
        assert!(server.reserve_pending_ip(other), "другой IP не затронут");

        drop(guards);
        assert!(
            server.reserve_pending_ip(ip),
            "после входа место снова свободно"
        );
    }

    /// За петлёй стоит прокси на той же машине: предел его не касается.
    #[test]
    fn loopback_is_not_limited_per_ip() {
        let server = server(10);
        for ip in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            let ip: std::net::IpAddr = ip.parse().unwrap();
            for _ in 0..MAX_PENDING_PER_IP * 4 {
                assert!(server.reserve_pending_ip(ip), "{ip}");
            }
        }
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    async fn read_until_eof(mut stream: tokio::net::TcpStream) -> Vec<u8> {
        let mut got = Vec::new();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = stream.read(&mut buf).await.unwrap();
            if n == 0 {
                return got;
            }
            got.extend_from_slice(&buf[..n]);
        }
    }

    /// Отменённый `flush` (таймаут вызывающего) не должен повторно слать уже
    /// записанные байты: прогресс живёт в `out_pos`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_flush_resumes_without_duplicating_bytes() {
        let payload: Vec<u8> = (0..256 * 1024u32).map(|i| (i % 251) as u8).collect();
        let half = payload.len() / 2;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let reader = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            read_until_eof(stream).await
        });
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut conn = Connection::new(stream);
        conn.out.extend_from_slice(&payload);
        // Состояние после отменённой записи: первая половина уже в сокете.
        conn.out_pos = half;
        conn.plain = payload.len();
        conn.flush().await.unwrap();
        assert_eq!(conn.written_bytes, (payload.len() - half) as u64);
        drop(conn);
        let got = reader.await.unwrap();
        assert_eq!(
            got,
            &payload[half..],
            "повторный flush не должен дублировать записанные байты"
        );
    }
}

#[cfg(test)]
mod spoof_tests {
    use super::*;

    #[test]
    fn handshake_reply_is_parsed() {
        assert_eq!(Spoof::parse("f {}"), Err("{}".to_owned()));
        assert_eq!(Spoof::parse(""), Ok(Spoof::default()));
        let got = Spoof::parse("s 10.0.0.7 -\ntextures v s").unwrap();
        assert_eq!(got.ip, "10.0.0.7".parse().ok());
        assert_eq!(got.uuid, None);
        assert_eq!(got.properties.unwrap()[0].signature.as_deref(), Some("s"));
    }
}
