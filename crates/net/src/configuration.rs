//! Фаза configuration: known packs → реестры → теги → finish.
//!
//! Все исходящие пакеты собираются один раз при старте ([`ConfigurationPlan::build`]),
//! на каждого игрока отправляются готовые байты.

mod phase;

pub(crate) use phase::links;
pub use phase::{ClientState, ConfigUser, ConfigurationHooks};

use crate::{Connection, NetError};
use chunkwake_data::DataError;
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_data::registries::RegistryData;
use chunkwake_protocol::Reader;
use chunkwake_protocol::configuration::{self as cfg, KnownPack};

/// Имя ядра в `minecraft:brand`; Java отвечает тем же из `Server.getName()`.
pub const SERVER_BRAND: &str = "Chunkwake";

#[derive(Debug, Clone, Copy)]
struct Ids {
    disconnect: i32,
    sb_select_known_packs: i32,
    sb_finish: i32,
    sb_client_information: i32,
    sb_custom_payload: i32,
    sb_pong: i32,
    sb_cookie_response: i32,
    sb_resource_pack: i32,
    registry_data: i32,
    sb_custom_click_action: i32,
    sb_accept_code_of_conduct: i32,
    keep_alive: Option<i32>,
    show_dialog: Option<i32>,
    server_links: Option<i32>,
    code_of_conduct: Option<i32>,
}

#[derive(Debug)]
pub struct ConfigurationPlan {
    ids: Ids,
    pack: KnownPack,
    /// update_enabled_features + select_known_packs.
    greeting: Vec<Vec<u8>>,
    /// registry_data × N, update_tags, finish_configuration.
    sync: Vec<Vec<u8>>,
    /// Синхронизируемые реестры (имена и записи по порядку сетевых ID).
    registries: Vec<chunkwake_data::registries::Registry>,
    /// Каталог вывода генератора: данные записей для клиента без общего пака.
    data_dir: Option<std::path::PathBuf>,
    /// registry_data с данными записей — собирается при первом таком клиенте.
    full: std::sync::OnceLock<Result<Vec<Vec<u8>>, String>>,
    /// Плагины изменили записи `minecraft`: пак клиента для них не годится.
    changed_entries: bool,
    /// Пакеты configuration, которые плагины шлют сами.
    plugin_ids: Vec<(&'static str, i32)>,
    /// `codeofconduct/<язык>.txt`: язык → текст; пусто — кодекса нет.
    codes: std::collections::BTreeMap<String, String>,
    /// Ссылки сервера без плагинов (`bug-report-link`).
    links: String,
}

pub enum Outcome {
    /// Клиент подтвердил finish_configuration и перешёл в play; настройки —
    /// последний `client_information` (без него — `ClientInformation.createDefault`).
    /// Настройки клиента, каналы плагинов из `minecraft:register`, язык и
    /// `minecraft:brand`.
    Finished(cfg::ClientInfo, Vec<String>, String, String),
    /// Клиент отключён с сообщением.
    Rejected,
}

#[chunkwake_units::own_unit]
impl ConfigurationPlan {
    pub fn build(
        packets: &PacketTable,
        registries: &RegistryData,
        version: &str,
    ) -> Result<Self, DataError> {
        let cb = |name| packets.id(State::Configuration, Direction::Clientbound, name);
        let sb = |name| packets.id(State::Configuration, Direction::Serverbound, name);
        let pack = KnownPack::vanilla(version);

        // `startConfiguration`: сначала бренд. Имя то же, что `Server.getName()`.
        let mut greeting: Vec<Vec<u8>> = cb("custom_payload")
            .map(|id| cfg::brand(id, SERVER_BRAND))
            .into_iter()
            .collect();
        greeting.extend([
            cfg::update_enabled_features(cb("update_enabled_features")?, &["minecraft:vanilla"]),
            cfg::select_known_packs(cb("select_known_packs")?, std::slice::from_ref(&pack)),
        ]);

        let registry_id = cb("registry_data")?;
        let mut sync: Vec<Vec<u8>> = registries
            .synchronized
            .iter()
            .map(|r| cfg::registry_data(registry_id, &format!("minecraft:{}", r.name), &r.entries))
            .collect();
        let tag_names: Vec<String> = registries
            .tags
            .iter()
            .map(|t| format!("minecraft:{}", t.registry))
            .collect();
        sync.push(cfg::update_tags(
            cb("update_tags")?,
            tag_names
                .iter()
                .zip(&registries.tags)
                .map(|(name, t)| (name.as_str(), t.tags.as_slice())),
        ));
        sync.push(cfg::finish_configuration(cb("finish_configuration")?));

        Ok(Self {
            ids: Ids {
                disconnect: cb("disconnect")?,
                sb_select_known_packs: sb("select_known_packs")?,
                sb_finish: sb("finish_configuration")?,
                sb_client_information: sb("client_information")?,
                // Нет в урезанных таблицах тестов: -1 не совпадёт ни с одним ID.
                sb_custom_payload: sb("custom_payload").unwrap_or(-1),
                sb_pong: sb("pong").unwrap_or(-1),
                sb_cookie_response: sb("cookie_response").unwrap_or(-1),
                sb_resource_pack: sb("resource_pack").unwrap_or(-1),
                registry_data: registry_id,
                sb_custom_click_action: sb("custom_click_action").unwrap_or(-1),
                sb_accept_code_of_conduct: sb("accept_code_of_conduct").unwrap_or(-1),
                keep_alive: cb("keep_alive").ok(),
                show_dialog: cb("show_dialog").ok(),
                server_links: cb("server_links").ok(),
                code_of_conduct: cb("code_of_conduct").ok(),
            },
            plugin_ids: phase::PLUGIN_PACKETS
                .iter()
                .filter_map(|&name| Some((name, cb(name).ok()?)))
                .collect(),
            codes: Default::default(),
            links: String::new(),
            pack,
            greeting,
            sync,
            registries: registries.synchronized.clone(),
            data_dir: None,
            full: std::sync::OnceLock::new(),
            changed_entries: false,
        })
    }

    /// Каталог вывода генератора (`data/minecraft/...`): с ним клиент без пака
    /// `minecraft:core` нашей версии (другая версия через ViaVersion, моды)
    /// получает реестры с данными записей, а не отказ.
    pub fn with_data_dir(mut self, dir: &std::path::Path) -> Self {
        self.data_dir = Some(dir.to_path_buf());
        self
    }

    /// Всегда слать данные записей: `RegistryEvents` изменили ванильные.
    pub fn with_changed_entries(mut self, changed: bool) -> Self {
        self.changed_entries = changed;
        self
    }

    /// Кодекс поведения (`enable-code-of-conduct`).
    pub fn with_code_of_conduct(
        mut self,
        codes: std::collections::BTreeMap<String, String>,
    ) -> Self {
        self.codes = codes;
        self
    }

    /// Ссылки сервера для режима без плагинов (строки, как у
    /// [`ConfigurationHooks::server_links`]).
    pub fn with_server_links(mut self, lines: String) -> Self {
        self.links = lines;
        self
    }

    /// registry_data с данными, затем общий хвост (теги, finish).
    fn full_sync(&self) -> Result<&[Vec<u8>], String> {
        let full = self.full.get_or_init(|| {
            let dir = self.data_dir.as_ref().ok_or("no vanilla data directory")?;
            let mut out = Vec::with_capacity(self.sync.len());
            for r in &self.registries {
                let entries = r
                    .entries
                    .iter()
                    .map(|e| {
                        let (ns, path) = e.split_once(':').unwrap_or(("minecraft", e));
                        let file = dir
                            .join("data")
                            .join(ns)
                            .join(&r.name)
                            .join(format!("{path}.json"));
                        let text = std::fs::read_to_string(&file)
                            .map_err(|err| format!("{}: {err}", file.display()))?;
                        let json: serde_json::Value = serde_json::from_str(&text)
                            .map_err(|err| format!("{}: {err}", file.display()))?;
                        // Запись — любой тег: у части реестров это строка или список.
                        Ok((
                            e.clone(),
                            chunkwake_world::nbt::write_network_tag(&json_to_nbt(&json)),
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                out.push(cfg::registry_data_full(
                    self.ids.registry_data,
                    &format!("minecraft:{}", r.name),
                    &entries,
                ));
            }
            out.extend_from_slice(&self.sync[self.registries.len()..]);
            Ok(out)
        });
        full.as_deref().map_err(Clone::clone)
    }

    /// Суммарный размер пакетов синхронизации (для лога).
    pub fn sync_bytes(&self) -> usize {
        self.sync.iter().map(Vec::len).sum()
    }

    pub async fn run(&self, conn: &mut Connection) -> Result<Outcome, NetError> {
        self.run_with(conn, None).await
    }

    /// Фаза целиком; с плагинами — их события и соединение для них.
    pub async fn run_with(
        &self,
        conn: &mut Connection,
        plugins: Option<(&dyn ConfigurationHooks, &ConfigUser)>,
    ) -> Result<Outcome, NetError> {
        let mut phase = phase::Phase::new(self, conn, plugins, ClientState::default());
        if !phase.start().await? {
            return Ok(Outcome::Rejected);
        }
        for p in &self.greeting {
            phase.conn.send(p).await?;
        }
        // Реестры и теги (без `finish_configuration`, он идёт после задач).
        loop {
            let (id, body) = match phase.next(None).await? {
                phase::Step::Packet(id, body) => (id, body),
                phase::Step::Closed => return Ok(Outcome::Rejected),
                _ => continue,
            };
            if id != self.ids.sb_select_known_packs {
                continue;
            }
            let packs = cfg::read_known_packs(&mut Reader::new(&body))?;
            // Клиент без нашего пака (ViaVersion, моды) или реестр с
            // записями из датапака: нужны NBT-данные записей, иначе клиент
            // не знает новых биомов и других кастомных элементов.
            let has_custom = self.registries.iter().any(|r| {
                r.entries
                    .iter()
                    .any(|entry| !entry.starts_with("minecraft:"))
            });
            let need_full = !packs.contains(&self.pack) || has_custom || self.changed_entries;
            let sync = if need_full {
                match self.full_sync() {
                    Ok(full) => full,
                    Err(error) => {
                        tracing::warn!("registry data with entry payloads: {error}");
                        let msg = if packs.contains(&self.pack) {
                            "Server could not send datapack registry data".to_owned()
                        } else {
                            format!(
                                "Your client does not have the vanilla data pack {}:{}:{}",
                                self.pack.namespace, self.pack.id, self.pack.version
                            )
                        };
                        phase
                            .conn
                            .send(&cfg::disconnect(self.ids.disconnect, &msg))
                            .await?;
                        return Ok(Outcome::Rejected);
                    }
                }
            } else {
                &self.sync
            };
            for p in &sync[..sync.len() - 1] {
                phase.conn.send(p).await?;
            }
            break;
        }
        if !phase.tasks().await? || !phase.finish().await? {
            return Ok(Outcome::Rejected);
        }
        let ClientState {
            client,
            channels,
            locale,
            brand,
        } = std::mem::take(&mut phase.state);
        Ok(Outcome::Finished(client, channels, locale, brand))
    }

    /// Повторная configuration (`reenterConfiguration`), клиент уже в ней:
    /// ждём `completeReconfiguration()` плагина и подтверждения клиента.
    /// `None` — соединение закрыто.
    pub async fn reconfigure(
        &self,
        conn: &mut Connection,
        plugins: (&dyn ConfigurationHooks, &ConfigUser),
        state: ClientState,
    ) -> Result<Option<ClientState>, NetError> {
        let mut phase = phase::Phase::new(self, conn, Some(plugins), state);
        if phase
            .event(crate::live::Event::Reconfigure, false, "")
            .await?
            .is_none()
        {
            return Ok(None);
        }
        while !phase.completed {
            if let phase::Step::Closed = phase.next(None).await? {
                return Ok(None);
            }
        }
        if !phase.finish().await? {
            return Ok(None);
        }
        Ok(Some(std::mem::take(&mut phase.state)))
    }
}

/// Запись реестра из JSON датапака в NBT — так же, как ванила кодирует её
/// `NbtOps`: числа без дробной части — `Int` (или `Long`), прочие — `Double`
/// (кодеки на клиенте читают любой числовой тег), флаги — `Byte`.
/// Список из разных типов — список compound-ов с ключом `""`, как
/// разнотипные списки NBT с 1.21.5.
pub(crate) fn json_to_nbt(v: &serde_json::Value) -> chunkwake_world::nbt::Tag {
    use chunkwake_world::nbt::Tag;
    use serde_json::Value;
    match v {
        Value::Null => Tag::Compound(Default::default()),
        Value::Bool(b) => Tag::Byte(*b as i8),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i32::try_from(i).map_or(Tag::Long(i), Tag::Int),
            None => Tag::Double(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => Tag::String(s.clone()),
        Value::Array(a) => {
            let mut items: Vec<Tag> = a.iter().map(json_to_nbt).collect();
            // Числа вперемешку (`[1, 0.5]`) — все `Double`, как один тип.
            if items
                .iter()
                .all(|t| matches!(t, Tag::Int(_) | Tag::Long(_) | Tag::Double(_)))
            {
                if items.iter().any(|t| matches!(t, Tag::Double(_))) {
                    for t in &mut items {
                        *t = match *t {
                            Tag::Int(i) => Tag::Double(i as f64),
                            Tag::Long(i) => Tag::Double(i as f64),
                            ref d => d.clone(),
                        };
                    }
                } else if items.iter().any(|t| matches!(t, Tag::Long(_))) {
                    for t in &mut items {
                        if let Tag::Int(i) = *t {
                            *t = Tag::Long(i as i64);
                        }
                    }
                }
            }
            let mixed = items.windows(2).any(|w| w[0].id() != w[1].id());
            if mixed {
                Tag::List(
                    items
                        .into_iter()
                        .map(|t| Tag::Compound([(String::new(), t)].into_iter().collect()))
                        .collect(),
                )
            } else {
                Tag::List(items)
            }
        }
        Value::Object(o) => {
            Tag::Compound(o.iter().map(|(k, v)| (k.clone(), json_to_nbt(v))).collect())
        }
    }
}
