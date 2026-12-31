//! Shared offline protocol client used by the load bots and chunkwake-lab.

use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_net::Connection;
use chunkwake_protocol::configuration::{KnownPack, select_known_packs};
use chunkwake_protocol::packets::{Handshake, NextState};
use chunkwake_protocol::{Reader, Writer};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;

pub mod body;
pub mod entity_fields;
pub mod player;
pub mod terrain;

#[derive(Clone, Copy)]
pub struct Ids {
    cfg_known_packs: i32,
    cfg_finish: i32,
    cfg_keep_alive: i32,
    cfg_resource_pack_push: i32,
    sb_cfg_resource_pack: i32,
    sb_cfg_known_packs: i32,
    sb_cfg_finish: i32,
    sb_cfg_keep_alive: i32,
    sb_cfg_client_information: i32,
    keep_alive: i32,
    sb_keep_alive: i32,
    sb_move_pos: i32,
    sb_client_tick_end: i32,
    player_position: i32,
    block_update: i32,
    section_blocks_update: i32,
    sb_accept_teleportation: i32,
    sb_player_loaded: i32,
    login: i32,
    add_entity: i32,
    set_entity_data: i32,
    update_attributes: i32,
    move_entity_pos_rot: i32,
    move_entity_pos: i32,
    move_entity_rot: i32,
    teleport_entity: i32,
    entity_position_sync: i32,
    remove_entities: i32,
    set_passengers: i32,
    set_entity_link: i32,
    set_time: i32,
    open_screen: i32,
    award_stats: i32,
    sb_client_command: i32,
    update_advancements: i32,
    recipe_book_add: i32,
    recipe_book_remove: i32,
    place_ghost_recipe: i32,
    level_chunk: i32,
    forget_level_chunk: i32,
    chunk_batch_finished: i32,
    sb_chunk_batch_received: i32,
}

impl Ids {
    pub fn load(t: &PacketTable) -> Result<Self, String> {
        use Direction::{Clientbound as C, Serverbound as S};
        use State::{Configuration as Cfg, Play};
        let id = |s, d, n| t.id(s, d, n).map_err(|e| e.to_string());
        Ok(Self {
            cfg_known_packs: id(Cfg, C, "select_known_packs")?,
            cfg_finish: id(Cfg, C, "finish_configuration")?,
            cfg_keep_alive: id(Cfg, C, "keep_alive")?,
            sb_cfg_known_packs: id(Cfg, S, "select_known_packs")?,
            sb_cfg_finish: id(Cfg, S, "finish_configuration")?,
            sb_cfg_keep_alive: id(Cfg, S, "keep_alive")?,
            cfg_resource_pack_push: id(Cfg, C, "resource_pack_push")?,
            sb_cfg_resource_pack: id(Cfg, S, "resource_pack")?,
            sb_cfg_client_information: id(Cfg, S, "client_information")?,
            keep_alive: id(Play, C, "keep_alive")?,
            sb_keep_alive: id(Play, S, "keep_alive")?,
            sb_move_pos: id(Play, S, "move_player_pos")?,
            sb_client_tick_end: id(Play, S, "client_tick_end")?,
            player_position: id(Play, C, "player_position")?,
            block_update: id(Play, C, "block_update")?,
            section_blocks_update: id(Play, C, "section_blocks_update")?,
            sb_accept_teleportation: id(Play, S, "accept_teleportation")?,
            sb_player_loaded: id(Play, S, "player_loaded")?,
            login: id(Play, C, "login")?,
            add_entity: id(Play, C, "add_entity")?,
            set_entity_data: id(Play, C, "set_entity_data")?,
            update_attributes: id(Play, C, "update_attributes")?,
            move_entity_pos_rot: id(Play, C, "move_entity_pos_rot")?,
            move_entity_pos: id(Play, C, "move_entity_pos")?,
            move_entity_rot: id(Play, C, "move_entity_rot")?,
            teleport_entity: id(Play, C, "teleport_entity")?,
            entity_position_sync: id(Play, C, "entity_position_sync")?,
            remove_entities: id(Play, C, "remove_entities")?,
            set_passengers: id(Play, C, "set_passengers")?,
            set_entity_link: id(Play, C, "set_entity_link")?,
            set_time: id(Play, C, "set_time")?,
            open_screen: id(Play, C, "open_screen")?,
            award_stats: id(Play, C, "award_stats")?,
            sb_client_command: id(Play, S, "client_command")?,
            update_advancements: id(Play, C, "update_advancements")?,
            recipe_book_add: id(Play, C, "recipe_book_add")?,
            recipe_book_remove: id(Play, C, "recipe_book_remove")?,
            place_ghost_recipe: id(Play, C, "place_ghost_recipe")?,
            level_chunk: id(Play, C, "level_chunk_with_light")?,
            forget_level_chunk: id(Play, C, "forget_level_chunk")?,
            chunk_batch_finished: id(Play, C, "chunk_batch_finished")?,
            sb_chunk_batch_received: id(Play, S, "chunk_batch_received")?,
        })
    }
}

/// Клиенты спрашивают статистику раз в секунду (`client_command`,
/// `REQUEST_STATS`): сам сервер, как и ванильный, её не присылает.
pub static POLL_STATS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct Client {
    conn: Connection,
    dump: Dump,
    ids: Ids,
    known: entity_fields::Known,
    /// Копить ошибки полей вместо разрыва связи: `Some` — список.
    pub field_errors: Option<Vec<String>>,
    pub join_time: Duration,
    /// Server entity id from the clientbound `login` packet.
    pub entity_id: i32,
    pub packets_in: u64,
    pub bytes_in: u64,
    /// Пришедшие `level_chunk_with_light`.
    pub chunks_in: u64,
    /// Пакеты с этим ID сохраняются целиком в `captured` (без ID): отладка
    /// кодирования против декодера клиента.
    pub capture: Option<i32>,
    /// Чанки, которые сейчас есть у клиента (`level_chunk_with_light` минус
    /// `forget_level_chunk`).
    pub loaded: std::collections::HashSet<(i32, i32)>,
    pub captured: Vec<Vec<u8>>,
    /// Ещё ID для записи: пакеты попадают в `captured_by` вместе с ID.
    pub capture_also: Vec<i32>,
    pub captured_by: Vec<(i32, Vec<u8>)>,
    pub bytes_out: u64,
    pub keep_alives: u64,
    /// Отправлять `player_loaded` сразу после первого `player_position`.
    /// Проверки загрузки клиента выключают это, чтобы самим выбрать момент.
    pub auto_player_loaded: bool,
    /// Отвечать на `player_position` самому. [`player::Player`] отвечает за
    /// клиента: относительный телепорт зависит от того, где он стоит.
    accept_teleports: bool,
    sent_player_loaded: bool,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Position([f64; 3]),
    BlockUpdate([i32; 3], i32),
    BlockUpdates(Vec<([i32; 3], i32)>),
    KeepAlive,
    /// Сущность появилась (или переехала телепортом): её текущая позиция.
    EntitySpawned {
        entity_id: i32,
        kind: i32,
        pos: [f64; 3],
    },
    /// Сущность сдвинулась на дельту (в блоках) относительно прежней позиции.
    EntityMoved {
        entity_id: i32,
        delta: [f64; 3],
        /// Шаговая дельта (`VecDelta.Stepped`): тики шага и смещение от прежней
        /// позиции к концу шага. Для линейной пусто.
        steps: Vec<(i32, [f64; 3])>,
    },
    EntityRemoved(Vec<i32>),
    /// Список пассажиров транспорта (`ClientboundSetPassengersPacket`).
    EntityPassengers {
        vehicle: i32,
        passengers: Vec<i32>,
    },
    /// Поводок (`ClientboundSetEntityLinkPacket`): `dest = 0` — снят.
    EntityLink {
        source: i32,
        dest: i32,
    },
    /// Открылось окно контейнера (`window`, id меню).
    OpenScreen {
        window: i32,
        menu: i32,
    },
    /// Статистика (`award_stats`): (тип, значение) → счётчик.
    Stats {
        stats: Vec<((i32, i32), i32)>,
    },
    /// Достижения (`update_advancements`): добавленные id и прогресс.
    Advancements {
        reset: bool,
        added: Vec<String>,
        /// id → полученные критерии.
        progress: Vec<(String, Vec<String>)>,
    },
    /// Книга рецептов (`recipe_book_add`): (display id, флаги) и замена.
    RecipeBookAdd {
        entries: Vec<(i32, u8)>,
        replace: bool,
    },
    /// Книга рецептов (`recipe_book_remove`): id отображений.
    RecipeBookRemove(Vec<i32>),
    /// `place_ghost_recipe`: окно, для которого не хватило ингредиентов.
    PlaceGhostRecipe(i32),
    /// Игровое время из `set_time`: сервер шлёт раз в 20 тиков.
    GameTime(i64),
    Other,
}

/// Что бот знает о чужой сущности.
#[derive(Debug, Clone, Copy)]
pub struct EntityTrack {
    pub entity_id: i32,
    /// Тип сущности из `add_entity`; -1 — неизвестен (только телепорт).
    pub kind: i32,
    /// Последняя известная позиция.
    pub pos: [f64; 3],
    /// Просуммированный путь по горизонтали (блоков).
    pub path: f64,
    /// Сколько пакетов движения получено.
    pub moves: u32,
    /// Сколько тиков сущность уже наблюдается.
    pub watched: u32,
    /// Самый длинный шаг за один пакет (блоков): скорость, когда моб идёт.
    pub longest_step: f64,
}

/// Учёт чужих сущностей по событиям клиента: путь и число пакетов движения.
#[derive(Default)]
pub struct Entities {
    by_id: std::collections::HashMap<i32, EntityTrack>,
}

impl Entities {
    /// Применяет событие; `true` — оно относилось к сущности.
    pub fn apply(&mut self, event: &Event) -> bool {
        match event {
            Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            } => {
                self.by_id.insert(
                    *entity_id,
                    EntityTrack {
                        entity_id: *entity_id,
                        kind: if *kind >= 0 { *kind } else { 0 },
                        pos: *pos,
                        path: 0.0,
                        moves: 0,
                        watched: 0,
                        longest_step: 0.0,
                    },
                );
                true
            }
            Event::EntityMoved {
                entity_id, delta, ..
            } => {
                if let Some(e) = self.by_id.get_mut(entity_id) {
                    e.pos = [
                        e.pos[0] + delta[0],
                        e.pos[1] + delta[1],
                        e.pos[2] + delta[2],
                    ];
                    e.path += (delta[0] * delta[0] + delta[2] * delta[2]).sqrt();
                    e.longest_step = e
                        .longest_step
                        .max((delta[0] * delta[0] + delta[2] * delta[2]).sqrt());
                    e.moves += 1;
                }
                true
            }
            Event::EntityRemoved(ids) => {
                for id in ids {
                    self.by_id.remove(id);
                }
                true
            }
            _ => false,
        }
    }

    /// Тик наблюдения для всех сущностей.
    pub fn tick(&mut self) {
        for e in self.by_id.values_mut() {
            e.watched += 1;
        }
    }

    pub fn get(&self, entity_id: i32) -> Option<&EntityTrack> {
        self.by_id.get(&entity_id)
    }

    /// Все сущности, отсортированные по id.
    pub fn all(&self) -> Vec<EntityTrack> {
        let mut v: Vec<_> = self.by_id.values().copied().collect();
        v.sort_by_key(|e| e.entity_id);
        v
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Сбросить накопленный путь, оставив позиции: удобно для замера за окно.
    pub fn reset_paths(&mut self) {
        for e in self.by_id.values_mut() {
            e.path = 0.0;
            e.moves = 0;
            e.watched = 0;
            e.longest_step = 0.0;
        }
    }
}

/// `CW_DUMP=<файл>`: все пакеты фаз configuration (0) и play (1) подряд —
/// фаза, длина (u32 BE), тело с ID. У второго и следующих подключений свой
/// файл: `dump.2.bin`, `dump.3.bin`… Файлы разбирает настоящими классами игры
/// `java/tools/audit/PacketCheck.java`.
struct Dump(Option<std::io::BufWriter<std::fs::File>>);

impl Dump {
    fn open() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static OPENED: AtomicU32 = AtomicU32::new(0);
        let Some(path) = std::env::var_os("CW_DUMP") else {
            return Self(None);
        };
        let mut path = std::path::PathBuf::from(path);
        let n = OPENED.fetch_add(1, Ordering::Relaxed) + 1;
        if n > 1 {
            path.set_extension(format!("{n}.bin"));
        }
        Self(
            std::fs::File::create(path)
                .ok()
                .map(std::io::BufWriter::new),
        )
    }

    fn write(&mut self, phase: u8, packet: &[u8]) {
        use std::io::Write as _;
        if let Some(file) = &mut self.0 {
            // Сразу на диск: упавшая проба не вызывает деструкторов, а её
            // последние пакеты нужнее всего.
            let _ = file
                .write_all(&[phase])
                .and_then(|()| file.write_all(&(packet.len() as u32).to_be_bytes()))
                .and_then(|()| file.write_all(packet))
                .and_then(|()| file.flush());
        }
    }
}

impl Client {
    pub async fn connect(
        addr: &str,
        name: &str,
        ids: Ids,
        protocol: i32,
        version: &str,
    ) -> Result<Self, String> {
        let started = Instant::now();
        let stream = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
        stream.set_nodelay(true).map_err(|e| e.to_string())?;
        let port = stream.peer_addr().map_err(|e| e.to_string())?.port();
        let mut conn = Connection::new(stream);
        conn.send(
            &Handshake {
                protocol_version: protocol,
                server_address: "localhost",
                server_port: port,
                next_state: NextState::Login,
            }
            .encode(),
        )
        .await
        .map_err(err)?;
        let mut w = Writer::new();
        w.var_int(0).string(name).uuid(uuid::Uuid::nil());
        conn.send(&w.buf).await.map_err(err)?;
        let mut threshold = None;
        let mut dump = Dump::open();
        loop {
            let p = conn.read_packet().await.map_err(err)?;
            let mut r = Reader::new(&p);
            match r.var_int().map_err(err)? {
                0 => {
                    return Err(format!(
                        "login disconnected: {}",
                        String::from_utf8_lossy(&p)
                    ));
                }
                2 => break,
                3 => {
                    threshold = usize::try_from(r.var_int().map_err(err)?).ok();
                    // В прежних версиях сжатие начинается сразу за этим пакетом.
                    if protocol < chunkwake_protocol::PROTOCOL_VERSION {
                        conn.codec.threshold = threshold;
                    }
                }
                id => return Err(format!("unexpected login packet {id}")),
            }
        }
        conn.send(&[3]).await.map_err(err)?;
        // Сжатие начинается сразу после login_acknowledged.
        conn.codec.threshold = threshold;
        // Настоящий клиент шлёт настройки сразу: без них сервер (как ваниль)
        // считает обзор равным 2. `CHUNKWAKE_BOT_VIEW` меняет запрошенный обзор.
        let view = std::env::var("CHUNKWAKE_BOT_VIEW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(32);
        conn.send(&chunkwake_protocol::configuration::client_information(
            ids.sb_cfg_client_information,
            &chunkwake_protocol::configuration::ClientInfo {
                view_distance: view,
                skin_parts: 0x7f,
                main_hand: 1,
                text_filtering: false,
                allows_listing: true,
            },
        ))
        .await
        .map_err(err)?;
        loop {
            let p = conn.read_packet().await.map_err(err)?;
            dump.write(0, &p);
            let mut r = Reader::new(&p);
            let id = r.var_int().map_err(err)?;
            if id == ids.cfg_known_packs {
                conn.send(&select_known_packs(
                    ids.sb_cfg_known_packs,
                    &[KnownPack::vanilla(version)],
                ))
                .await
                .map_err(err)?;
            } else if id == ids.cfg_resource_pack_push {
                // Бот ничего не качает, но, как клиент, сообщает итог: принят, загружен.
                let pack = r.uuid().map_err(err)?;
                for action in [3, 4, 0] {
                    let mut w = Writer::new();
                    w.var_int(ids.sb_cfg_resource_pack)
                        .uuid(pack)
                        .var_int(action);
                    conn.send(&w.buf).await.map_err(err)?;
                }
            } else if id == ids.cfg_keep_alive {
                let mut w = Writer::new();
                w.var_int(ids.sb_cfg_keep_alive).i64(r.i64().map_err(err)?);
                conn.send(&w.buf).await.map_err(err)?;
            } else if id == ids.cfg_finish {
                let mut w = Writer::new();
                w.var_int(ids.sb_cfg_finish);
                conn.send(&w.buf).await.map_err(err)?;
                break;
            }
        }
        Ok(Self {
            conn,
            dump,
            ids,
            join_time: started.elapsed(),
            entity_id: 0,
            packets_in: 0,
            chunks_in: 0,
            known: entity_fields::Known::default(),
            field_errors: None,
            capture: None,
            loaded: std::collections::HashSet::new(),
            captured: Vec::new(),
            capture_also: Vec::new(),
            captured_by: Vec::new(),
            bytes_in: 0,
            bytes_out: 0,
            keep_alives: 0,
            auto_player_loaded: true,
            accept_teleports: true,
            sent_player_loaded: false,
        })
    }

    pub async fn next_event(&mut self) -> Result<Event, String> {
        let p = self.read().await?;
        self.receive(&p).await
    }

    /// Следующий пакет как есть. Ожидание можно бросить: пакет не пропадёт.
    async fn read(&mut self) -> Result<Vec<u8>, String> {
        self.conn.read_packet().await.map_err(err)
    }

    /// Разбирает пакет и отвечает на него, если клиент обязан ответить.
    async fn receive(&mut self, p: &[u8]) -> Result<Event, String> {
        self.dump.write(1, p);
        self.packets_in += 1;
        self.bytes_in += p.len() as u64;
        let mut r = Reader::new(p);
        let id = r.var_int().map_err(err)?;
        if id == self.ids.login {
            self.entity_id = r.i32().map_err(err)?;
            self.known.add(
                self.entity_id,
                entity_fields::type_id("minecraft:player").unwrap_or(-1),
            );
            return Ok(Event::Other);
        }
        if id == self.ids.level_chunk {
            self.chunks_in += 1;
            let b = r.remaining();
            if b.len() >= 8 {
                let x = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                let z = i32::from_be_bytes([b[4], b[5], b[6], b[7]]);
                self.loaded.insert((x, z));
            }
        } else if id == self.ids.forget_level_chunk {
            // `ChunkPos.toLong`: x в младших 32 битах, z в старших.
            let mut c = Reader::new(r.remaining());
            if let Ok(v) = c.i64() {
                self.loaded.remove(&(v as i32, (v >> 32) as i32));
            }
        }
        if self.capture == Some(id) {
            self.captured.push(r.remaining().to_vec());
        }
        if self.capture_also.contains(&id) {
            self.captured_by.push((id, r.remaining().to_vec()));
        }
        let accepted = if id == self.ids.set_entity_data {
            self.known.check(r.remaining())
        } else if id == self.ids.update_attributes {
            self.known.check_attributes(r.remaining())
        } else {
            Ok(())
        };
        if let Err(wrong) = accepted {
            // Клиент в этом месте отключается, а многие пробы ошибку чтения
            // считают концом связи — поэтому причина идёт и в журнал.
            if let Some(errors) = &mut self.field_errors {
                errors.push(wrong);
                return Ok(Event::Other);
            }
            eprintln!("клиент отключился бы: {wrong}");
            return Err(format!("invalid entity data: {wrong}"));
        }
        if id == self.ids.chunk_batch_finished {
            // Как клиент: подтвердить пачку, иначе ваниль держит чанки «в
            // отправке» и не показывает в них сущности (`ChunkMap.isChunkTracked`).
            let mut w = Writer::new();
            w.var_int(self.ids.sb_chunk_batch_received).f32(64.0);
            self.bytes_out += w.buf.len() as u64;
            self.conn.send(&w.buf).await.map_err(err)?;
        }
        if id == self.ids.keep_alive {
            let mut w = Writer::new();
            w.var_int(self.ids.sb_keep_alive).i64(r.i64().map_err(err)?);
            self.bytes_out += w.buf.len() as u64;
            self.conn.send(&w.buf).await.map_err(err)?;
            self.keep_alives += 1;
            Ok(Event::KeepAlive)
        } else if id == self.ids.player_position {
            let teleport_id = r.var_int().map_err(err)?;
            let pos = [
                r.f64().map_err(err)?,
                r.f64().map_err(err)?,
                r.f64().map_err(err)?,
            ];
            for _ in 0..3 {
                r.f64().map_err(err)?;
            }
            let yaw = r.f32().map_err(err)?;
            let pitch = r.f32().map_err(err)?;
            if !self.accept_teleports {
                return Ok(Event::Position(pos));
            }
            let mut w = Writer::new();
            w.var_int(self.ids.sb_accept_teleportation)
                .var_int(teleport_id);
            for coordinate in pos {
                w.f64(coordinate);
            }
            w.f32(yaw).f32(pitch);
            self.bytes_out += w.buf.len() as u64;
            self.conn.send(&w.buf).await.map_err(err)?;
            if self.auto_player_loaded && !self.sent_player_loaded {
                let mut loaded = Writer::new();
                loaded.var_int(self.ids.sb_player_loaded);
                self.bytes_out += loaded.buf.len() as u64;
                self.conn.send(&loaded.buf).await.map_err(err)?;
                self.sent_player_loaded = true;
            }
            Ok(Event::Position(pos))
        } else if id == self.ids.block_update {
            let packed = r.i64().map_err(err)?;
            let position = [
                (packed >> 38) as i32,
                (packed << 52 >> 52) as i32,
                (packed << 26 >> 38) as i32,
            ];
            Ok(Event::BlockUpdate(position, r.var_int().map_err(err)?))
        } else if id == self.ids.section_blocks_update {
            let packed = r.i64().map_err(err)?;
            let section = [
                (packed >> 42) as i32,
                (packed << 44 >> 44) as i32,
                (packed << 22 >> 42) as i32,
            ];
            let count = r.var_int().map_err(err)?;
            if !(0..=4096).contains(&count) {
                return Err(format!("invalid section block count {count}"));
            }
            let mut blocks = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let entry = r.var_long().map_err(err)? as u64;
                let local = entry & 0xfff;
                blocks.push((
                    [
                        section[0] * 16 + ((local >> 8) & 15) as i32,
                        section[1] * 16 + (local & 15) as i32,
                        section[2] * 16 + ((local >> 4) & 15) as i32,
                    ],
                    (entry >> 12) as i32,
                ));
            }
            Ok(Event::BlockUpdates(blocks))
        } else if id == self.ids.add_entity {
            let entity_id = r.var_int().map_err(err)?;
            let _uuid = r.uuid().map_err(err)?;
            let kind = r.var_int().map_err(err)?;
            self.known.add(entity_id, kind);
            let pos = [
                r.f64().map_err(err)?,
                r.f64().map_err(err)?,
                r.f64().map_err(err)?,
            ];
            Ok(Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            })
        } else if id == self.ids.entity_position_sync {
            // `PositionPath`: 0 — одна точка, 1 — список шагов (точка, тики); берём конец.
            let entity_id = r.var_int().map_err(err)?;
            let mut pos = [0.0; 3];
            let stepped = r.var_int().map_err(err)? == 1;
            let steps = if stepped {
                r.var_int().map_err(err)?
            } else {
                1
            };
            for _ in 0..steps {
                for v in &mut pos {
                    *v = r.f64().map_err(err)?;
                }
                if stepped {
                    r.var_int().map_err(err)?;
                }
            }
            Ok(Event::EntitySpawned {
                entity_id,
                kind: -1,
                pos,
            })
        } else if id == self.ids.teleport_entity {
            let entity_id = r.var_int().map_err(err)?;
            let pos = [
                r.f64().map_err(err)?,
                r.f64().map_err(err)?,
                r.f64().map_err(err)?,
            ];
            Ok(Event::EntitySpawned {
                entity_id,
                kind: -1,
                pos,
            })
        } else if id == self.ids.move_entity_rot {
            Ok(Event::Other)
        } else if id == self.ids.move_entity_pos_rot || id == self.ids.move_entity_pos {
            let entity_id = r.var_int().map_err(err)?;
            let props = r.var_int().map_err(err)?;
            // Младший бит — onGround, остальные — число шагов (0 — линейная дельта).
            let steps = props >> 1;
            // Перед шагами — флаг `startImmediately`.
            if steps > 0 {
                r.bool().map_err(err)?;
            }
            // `VecDelta`: линейная — три short; шаговая — на каждый шаг varint тиков
            // и три short от предыдущего шага. В 1/4096 блока.
            let mut raw = [0i64; 3];
            let mut path = Vec::new();
            for _ in 0..steps.max(1) {
                let ticks = if steps > 0 {
                    r.var_int().map_err(err)?
                } else {
                    1
                };
                for v in &mut raw {
                    *v += r.u16().map_err(err)? as i16 as i64;
                }
                if steps > 0 {
                    path.push((ticks, raw.map(|v| v as f64 / 4096.0)));
                }
            }
            Ok(Event::EntityMoved {
                entity_id,
                delta: raw.map(|v| v as f64 / 4096.0),
                steps: path,
            })
        } else if id == self.ids.remove_entities {
            let count = r.var_int().map_err(err)?;
            let mut ids = Vec::new();
            for _ in 0..count.max(0) {
                let entity = r.var_int().map_err(err)?;
                self.known.remove(entity);
                ids.push(entity);
            }
            Ok(Event::EntityRemoved(ids))
        } else if id == self.ids.set_passengers {
            let vehicle = r.var_int().map_err(err)?;
            let count = r.var_int().map_err(err)?;
            if !(0..=256).contains(&count) {
                return Err(format!("invalid passenger count {count}"));
            }
            let mut passengers = Vec::with_capacity(count as usize);
            for _ in 0..count {
                passengers.push(r.var_int().map_err(err)?);
            }
            Ok(Event::EntityPassengers {
                vehicle,
                passengers,
            })
        } else if id == self.ids.set_entity_link {
            let source = i32::from_be_bytes(r.bytes(4).map_err(err)?.try_into().unwrap());
            let dest = i32::from_be_bytes(r.bytes(4).map_err(err)?.try_into().unwrap());
            Ok(Event::EntityLink { source, dest })
        } else if id == self.ids.open_screen {
            let window = r.var_int().map_err(err)?;
            let menu = r.var_int().map_err(err)?;
            Ok(Event::OpenScreen { window, menu })
        } else if id == self.ids.award_stats {
            let count = r.var_int().map_err(err)?.max(0);
            let mut stats = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let kind = r.var_int().map_err(err)?;
                let value = r.var_int().map_err(err)?;
                let n = r.var_int().map_err(err)?;
                stats.push(((kind, value), n));
            }
            Ok(Event::Stats { stats })
        } else if id == self.ids.update_advancements {
            let reset = r.bool().map_err(err)?;
            let count = r.var_int().map_err(err)?.max(0);
            let mut added = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let adv = r.string(32767).map_err(err)?.to_owned();
                added.push(adv);
                // Advancement: parent?, display?, requirements, telemetry.
                if r.bool().map_err(err)? {
                    r.string(32767).map_err(err)?;
                }
                if r.bool().map_err(err)? {
                    chunkwake_protocol::text::read_component(&mut r).map_err(err)?;
                    chunkwake_protocol::text::read_component(&mut r).map_err(err)?;
                    // Номеров всех компонентов бот не знает: значок с
                    // незнакомым проверяет `packet_check.py` классами игры.
                    // Чтение останавливается на нём без ошибки, и дальше
                    // пакет разобрать нельзя.
                    let icon = chunkwake_protocol::inventory::read_stack_template(&mut r, 0);
                    let whole = icon.is_ok_and(|icon| {
                        icon.is_none_or(|s| {
                            let extra = chunkwake_protocol::components::get(s.extra);
                            extra.raw.is_none() && extra.raw_tail.is_none()
                        })
                    });
                    if !whole {
                        return Ok(Event::Other);
                    }
                    r.var_int().map_err(err)?; // frame
                    let flags = i32::from_be_bytes(r.bytes(4).map_err(err)?.try_into().unwrap());
                    if flags & 1 != 0 {
                        r.string(32767).map_err(err)?;
                    }
                }
                let groups = r.var_int().map_err(err)?.max(0);
                for _ in 0..groups {
                    let n = r.var_int().map_err(err)?.max(0);
                    for _ in 0..n {
                        r.string(32767).map_err(err)?;
                    }
                }
                r.bool().map_err(err)?; // sends_telemetry_event
                r.f32().map_err(err)?; // x
                r.f32().map_err(err)?; // y
            }
            let removed = r.var_int().map_err(err)?.max(0);
            for _ in 0..removed {
                r.string(32767).map_err(err)?;
            }
            let n = r.var_int().map_err(err)?.max(0);
            let mut progress = Vec::with_capacity(n as usize);
            for _ in 0..n {
                let adv = r.string(32767).map_err(err)?.to_owned();
                let m = r.var_int().map_err(err)?.max(0);
                let mut criteria = Vec::new();
                for _ in 0..m {
                    let name = r.string(32767).map_err(err)?.to_owned();
                    let obtained = r.bool().map_err(err)?;
                    if obtained {
                        r.i64().map_err(err)?;
                        criteria.push(name);
                    }
                }
                progress.push((adv, criteria));
            }
            r.bool().map_err(err)?; // show_advancements
            Ok(Event::Advancements {
                reset,
                added,
                progress,
            })
        } else if id == self.ids.recipe_book_add {
            let n = r.var_int().map_err(err)?.max(0);
            let mut entries = Vec::new();
            for _ in 0..n {
                let display = r.var_int().map_err(err)?;
                // Как со значком достижения: незнакомый боту компонент.
                if read_recipe_display(&mut r).is_err() {
                    return Ok(Event::Other);
                }
                r.var_int().map_err(err)?; // группа: 0 — нет, иначе номер + 1
                r.var_int().map_err(err)?; // recipe_book_category
                if r.bool().map_err(err)? {
                    let k = r.var_int().map_err(err)?.max(0);
                    for _ in 0..k {
                        read_ingredient(&mut r)?;
                    }
                }
                let flags = r.u8().map_err(err)?;
                entries.push((display, flags));
            }
            let replace = r.bool().map_err(err)?;
            Ok(Event::RecipeBookAdd { entries, replace })
        } else if id == self.ids.recipe_book_remove {
            let n = r.var_int().map_err(err)?.max(0);
            let mut displays = Vec::with_capacity(n as usize);
            for _ in 0..n {
                displays.push(r.var_int().map_err(err)?);
            }
            Ok(Event::RecipeBookRemove(displays))
        } else if id == self.ids.place_ghost_recipe {
            let container = r.var_int().map_err(err)?;
            let _ = read_recipe_display(&mut r);
            Ok(Event::PlaceGhostRecipe(container))
        } else if id == self.ids.set_time {
            if POLL_STATS.load(std::sync::atomic::Ordering::Relaxed) {
                let mut w = Writer::new();
                w.var_int(self.ids.sb_client_command)
                    .var_int(chunkwake_protocol::inventory::REQUEST_STATS);
                self.send_raw(&w.buf).await?;
            }
            let game_time = r.i64().map_err(err)?;
            Ok(Event::GameTime(game_time))
        } else {
            Ok(Event::Other)
        }
    }

    /// Отправить готовый пакет (ID и тело) как есть.
    pub async fn send_raw(&mut self, packet: &[u8]) -> Result<(), String> {
        self.bytes_out += packet.len() as u64;
        self.conn.send(packet).await.map_err(err)?;
        self.conn.flush().await.map_err(err)
    }

    /// Подтвердить загрузку мира (player_loaded) после телепорта или смены
    /// измерения: сервер заново включает load-gate и до подтверждения
    /// отбрасывает use_item/use_item_on.
    pub async fn confirm_loaded(&mut self) -> Result<(), String> {
        let mut w = Writer::new();
        w.var_int(self.ids.sb_player_loaded);
        self.sent_player_loaded = true;
        self.send_raw(&w.buf).await
    }

    pub async fn move_to(&mut self, pos: [f64; 3]) -> Result<(), String> {
        let mut w = Writer::new();
        w.var_int(self.ids.sb_move_pos);
        for v in pos {
            w.f64(v);
        }
        w.u8(1);
        self.bytes_out += w.buf.len() as u64;
        self.conn.send(&w.buf).await.map_err(err)?;
        let mut tick_end = Writer::new();
        tick_end.var_int(self.ids.sb_client_tick_end);
        self.bytes_out += tick_end.buf.len() as u64;
        self.conn.send(&tick_end.buf).await.map_err(err)?;
        // Соединение копит кадры: движение должно уйти сейчас, а не к следующему чтению.
        self.conn.flush().await.map_err(err)
    }
}

pub async fn status(addr: &str, protocol: i32) -> Result<serde_json::Value, String> {
    let stream = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
    let port = stream.peer_addr().map_err(|e| e.to_string())?.port();
    let mut conn = Connection::new(stream);
    conn.send(
        &Handshake {
            protocol_version: protocol,
            server_address: "localhost",
            server_port: port,
            next_state: NextState::Status,
        }
        .encode(),
    )
    .await
    .map_err(err)?;
    conn.send(&[0]).await.map_err(err)?;
    let p = conn.read_packet().await.map_err(err)?;
    let mut r = Reader::new(&p);
    if r.var_int().map_err(err)? != 0 {
        return Err("unexpected status response".into());
    }
    let value = serde_json::from_str(r.string(32767).map_err(err)?).map_err(err)?;
    let mut w = Writer::new();
    w.var_int(1).i64(0x1234_5678);
    conn.send(&w.buf).await.map_err(err)?;
    let pong = conn.read_packet().await.map_err(err)?;
    let mut r = Reader::new(&pong);
    if r.var_int().map_err(err)? != 1 || r.i64().map_err(err)? != 0x1234_5678 {
        return Err("invalid status pong".into());
    }
    Ok(value)
}

/// `Ingredient.CONTENTS_STREAM_CODEC`: 0 — пусто, иначе `размер + 1` и id.
fn read_ingredient(r: &mut Reader) -> Result<(), String> {
    let n = r.var_int().map_err(err)?.max(0);
    if n > 0 {
        for _ in 0..n - 1 {
            r.var_int().map_err(err)?;
        }
    }
    Ok(())
}

/// `SlotDisplay.STREAM_CODEC`: id реестра `slot_display` и тело.
fn read_slot_display(r: &mut Reader) -> Result<(), String> {
    let kind = r.var_int().map_err(err)?;
    match kind {
        0 | 1 => {}
        2 => read_slot_display(r)?,
        3 => {
            read_slot_display(r)?;
            r.var_int().map_err(err)?;
        }
        4 => {
            r.var_int().map_err(err)?;
        }
        5 => {
            r.var_int().map_err(err)?;
            r.var_int().map_err(err)?;
            r.var_int().map_err(err)?;
            r.var_int().map_err(err)?;
        }
        6 => read_ingredient(r)?,
        7 => {
            read_slot_display(r)?;
            read_slot_display(r)?;
        }
        8 => {
            read_slot_display(r)?;
            read_slot_display(r)?;
            r.var_int().map_err(err)?;
        }
        9 => {
            read_slot_display(r)?;
            read_slot_display(r)?;
        }
        10 => {
            let n = r.var_int().map_err(err)?.max(0);
            for _ in 0..n {
                read_slot_display(r)?;
            }
        }
        _ => return Err(format!("unknown slot display {kind}")),
    }
    Ok(())
}

/// `RecipeDisplay.STREAM_CODEC`: id реестра `recipe_display` и тело.
fn read_recipe_display(r: &mut Reader) -> Result<(), String> {
    let kind = r.var_int().map_err(err)?;
    match kind {
        0 => {
            let n = r.var_int().map_err(err)?.max(0);
            for _ in 0..n {
                read_slot_display(r)?;
            }
            read_slot_display(r)?;
            read_slot_display(r)?;
        }
        1 => {
            r.var_int().map_err(err)?;
            r.var_int().map_err(err)?;
            let n = r.var_int().map_err(err)?.max(0);
            for _ in 0..n {
                read_slot_display(r)?;
            }
            read_slot_display(r)?;
            read_slot_display(r)?;
        }
        2 => {
            for _ in 0..4 {
                read_slot_display(r)?;
            }
            r.var_int().map_err(err)?;
            r.f32().map_err(err)?;
        }
        3 => {
            for _ in 0..3 {
                read_slot_display(r)?;
            }
        }
        4 => {
            for _ in 0..5 {
                read_slot_display(r)?;
            }
        }
        _ => return Err(format!("unknown recipe display {kind}")),
    }
    Ok(())
}

fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

/// Текст компонента вместе с `extra`. Ответ `/data` — раскрашенный NBT: его
/// части склеиваются в SNBT без пробелов (`Pos:[0.5d,64.0d,0.5d]`).
pub fn with_extra(
    text: &str,
    v: &serde_json::Value,
    flatten: fn(&serde_json::Value) -> String,
) -> String {
    let mut out = text.to_owned();
    for part in v["extra"].as_array().into_iter().flatten() {
        let part = flatten(part);
        match part.as_str() {
            " " | "\n" if text.is_empty() => {}
            ": " => out.push(':'),
            _ => out.push_str(&part),
        }
    }
    out
}

/// Команды, которые поднимают рейд у кровати, и пауза после каждой в мс.
///
/// Деревней место делает занятая кровать, поэтому сперва нужен житель;
/// `bad_omen` в деревне становится `raid_omen`, а его полминуты ожидания
/// сокращает повторная выдача на секунду: точка рейда уже запомнена.
pub fn raid_start(bed: [i32; 3]) -> Vec<(String, u64)> {
    let [x, y, z] = bed;
    let mut lines = vec![(
        format!(
            "summon minecraft:villager {}.5 {y} {z}.5 {{Invulnerable:1b,PersistenceRequired:1b}}",
            x + 1
        ),
        6000,
    )];
    lines.extend(raid_omen());
    lines
}

/// Рейд в уже готовой деревне: первая волна выйдет через 15 секунд.
pub fn raid_omen() -> Vec<(String, u64)> {
    vec![
        ("effect give @s minecraft:bad_omen 600 0".into(), 1500),
        ("effect clear @s minecraft:raid_omen".into(), 300),
        ("effect give @s minecraft:raid_omen 1 0".into(), 1500),
    ]
}

/// Волна выходит за сотню блоков от деревни: переносим её к точке.
pub fn raid_gather(to: [i32; 3]) -> String {
    let [x, y, z] = to;
    format!("execute as @e[type=#minecraft:raiders,distance=..250] run tp @s {x}.5 {y} {z}.5")
}
