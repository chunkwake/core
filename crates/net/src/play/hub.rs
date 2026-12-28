//! Реестр сессий и широковещание.

use super::*;

/// Кадр для всех игроков; `skip` — кому не слать (обычно автору события).
#[derive(Clone)]
pub(super) struct Broadcast {
    pub(super) skip: Option<Uuid>,
    /// Измерение тика, из которого пришла рассылка: игрок в другом мире её
    /// не получает. `None` — всем (чат, время, список игроков).
    pub(super) dim: Option<Dimension>,
    /// Только этому игроку (сообщения плагинов).
    pub(super) only: Option<Uuid>,
    pub(super) packet: Frame,
    /// Сырые байты пакета (id+data) для clientbound-моста ProtocolLib.
    pub(super) raw: Option<Arc<Vec<u8>>>,
    /// Сырые пакеты spawn-батча (для per-player ProtocolLib).
    pub(super) raw_spawn: Option<Arc<Vec<Vec<u8>>>>,
    /// Событие сущности: получатель сам решает по дальности, слать ли `packet`,
    /// заспавнить сущность или убрать её.
    pub(super) entity: Option<EntityEvent>,
    /// Движения игроков за тик: получатель берёт только видимые.
    pub(super) moves: Option<Arc<Vec<MoveItem>>>,
    /// Изменения блоков за тик по секциям: получатель берёт чанки в своём радиусе.
    pub(super) blocks: Option<Arc<Vec<BlockItem>>>,
}

#[derive(Clone)]
pub(super) enum EntityEvent {
    /// Сущность появилась или сдвинулась; `packet` — дельта для тех, кто её уже видит.
    At(EntityRef),
    /// Сущность исчезла; `packet` слать только тем, кто её видел.
    Gone(i32),
    /// Сущности не стало (`TrackedEntity.broadcastRemoved`): каждому, кто
    /// её видел, — свой `remove_entities` на один ID. `packet` пуст.
    GoneAll(Arc<Vec<i32>>),
    /// Пакет о сущности (не игроке): только тем, у кого она заспавнена
    /// (`ServerEntity.broadcast` → `seenBy`).
    Of(i32),
    /// Пачка таких пакетов: `packet` — кадры подряд, у каждого ID и диапазон.
    Many(Arc<Vec<(i32, std::ops::Range<usize>)>>),
    /// Новая сущность (`ChunkMap.addEntity` → `updatePlayers`): `packet` —
    /// кадры спавна, получатель берёт их, если она в его дальности.
    Spawn(Tracked),
    /// Запись таб-листа игрока с этим ID сущности: после неё его можно
    /// показывать (`stream::ChunkStream::introduced`).
    Info(i32),
    /// Звук у точки: игрокам ближе стольких блоков (`PlayerList.broadcast`).
    Near([f64; 3], f32),
}

/// Сущность (не игрок) для слежения: ID, позиция и дальность в блоках
/// (`clientTrackingRange` × 16).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tracked {
    pub id: i32,
    pub pos: [f64; 3],
    pub range: i32,
}

/// UUID сущности для спавна и `entity_uuid` (селекторы/плагины). Детерминирован
/// по ID, чтобы пакет `add_entity` и UUID сущности совпадали.
pub(crate) fn entity_uuid(id: i32) -> Uuid {
    Uuid::from_u128(u128::from(id as u32).rotate_left(32))
}

/// `EntityType.Builder.clientTrackingRange` по умолчанию: 5 чанков.
pub(super) const DEFAULT_TRACKING_RANGE: i32 = 5 * 16;

/// Игрок: `clientTrackingRange(32)`.
pub(super) const PLAYER_TRACKING_RANGE: i32 = 32 * 16;

/// Минимум для спавна сущности игрока у нового зрителя.
#[derive(Clone, Copy)]
pub(super) struct EntityRef {
    pub(super) entity_id: i32,
    pub(super) uuid: Uuid,
    pub(super) pos: [f64; 3],
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) gliding: bool,
    pub(super) burning: bool,
    pub(super) sleeping: Option<[i32; 3]>,
    pub(super) plugin_flags: u8,
    pub(super) shown: u8,
    pub(super) pose: u8,
    /// Основная рука и части скина (`Avatar`), у мобов не используется.
    pub(super) model: [u8; 2],
    /// Измерение сущности: в чужом мире её не видно.
    pub(super) dim: Dimension,
}

/// Что игрок держит, носит и использует — это видят остальные.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Outfit {
    /// По номерам слотов `set_equipment`: рука, ноги, поножи, грудь, голова,
    /// левая рука.
    pub(super) slots: [chunkwake_protocol::inventory::Slot; 6],
    /// `DATA_LIVING_ENTITY_FLAGS`: 1 — использует предмет, 2 — левой рукой,
    /// 4 — вращается с трезубцем.
    pub(super) using: u8,
}

/// Игрок онлайн: запись таб-листа и его сущность в мире.
#[derive(Clone)]
pub(super) struct Online {
    pub(super) entry: PlayerEntry,
    pub(super) entity_id: i32,
    pub(super) pos: [f64; 3],
    /// Позиция на прошлом тике мобов: длина сдвига — `Player.getKnownSpeed`.
    pub(super) known_from: [f64; 3],
    /// Сдвиг за прошлый тик мобов (`Player.getKnownMovement`).
    pub(super) known_motion: [f64; 3],
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    /// Позиция, от которой считаются дельты (последняя разосланная, квантованная).
    pub(super) base: [i64; 3],
    /// Счётчик движений: каждое `SYNC_EVERY`-е — абсолютный телепорт против дрейфа.
    pub(super) moves: u32,
    /// С прошлого тика были движение / поворот.
    pub(super) dirty: bool,
    pub(super) rotated: bool,
    pub(super) on_ground: bool,
    /// Полёт на элитрах: другим игрокам уходит в метаданных при спавне.
    pub(super) gliding: bool,
    pub(super) burning: bool,
    pub(super) sleeping: Option<[i32; 3]>,
    /// `Player.sleepCounter`: тиков во сне (до `FULL_SLEEP_TICKS`).
    pub(super) sleep_timer: i32,
    /// Свечение и невидимость от плагина (биты метаданных сущности).
    pub(super) plugin_flags: u8,
    /// Разосланные биты `DATA_SHARED_FLAGS` без битов плагина и номер позы.
    pub(super) shown: u8,
    pub(super) pose: u8,
    /// Основная рука (`HumanoidArm`) и части скина из `client_information`.
    pub(super) model: [u8; 2],
    /// Запрошенная клиентом дальность обзора (`requestedViewDistance`).
    pub(super) view_distance: u8,
    /// `text_filtering_enabled` из `client_information`.
    pub(super) text_filtering: bool,
    /// Язык и `minecraft:brand` клиента (`Player.locale`, `getClientBrandName`).
    pub(super) locale: String,
    pub(super) brand: String,
    /// Снаряжение, каким его видят остальные; обновляет тик сессии.
    pub(super) gear: Outfit,
    /// Едет в лодке, вагонетке или верхом: место ему считает клиент.
    pub(super) riding: bool,
    /// Живой и не наблюдатель: к нему тянутся сферы опыта.
    pub(super) collects: bool,
    /// Измерение игрока: у каждого своё, как `ServerPlayer.level()` в ванили.
    pub(super) dimension: crate::play::Dimension,
}

#[chunkwake_units::own_unit]
impl Online {
    /// Кто-то получил игрока со снимка, а не из рассылки: следующий тик
    /// скажет всем точное место, иначе дельты из очереди легли бы дважды.
    pub(super) fn resync(&mut self) {
        self.base = play::UNSENT;
        self.dirty = true;
    }

    pub(super) fn at(&self) -> EntityRef {
        EntityRef {
            entity_id: self.entity_id,
            uuid: self.entry.uuid,
            pos: self.pos,
            yaw: self.yaw,
            pitch: self.pitch,
            gliding: self.gliding,
            burning: self.burning,
            sleeping: self.sleeping,
            plugin_flags: self.plugin_flags,
            shown: self.shown,
            pose: self.pose,
            model: self.model,
            dim: self.dimension,
        }
    }
}

/// `CLIENT_LOADED_TIMEOUT_TIME`: столько тиков после входа или респауна
/// игрок неуязвим, если клиент не прислал `player_loaded`.
pub(super) const CLIENT_LOADED_TIMEOUT: i64 = 60;

/// Пакеты, которые ваниль игнорирует, пока клиент не загрузил мир
/// (`ServerGamePacketListenerImpl.hasClientLoaded`): движение, атака и взмах,
/// использование предметов, взаимодействие и команды игрока.
/// `player_loaded`, `accept_teleportation` и `keep_alive` сюда не входят.
pub(super) const LOAD_GATED_PACKETS: [&str; 12] = [
    "player_action",
    "use_item_on",
    "use_item",
    "attack",
    "interact",
    "punch",
    "player_command",
    "move_vehicle",
    "move_player_pos",
    "move_player_pos_rot",
    "move_player_rot",
    "move_player_status_only",
];

/// `hasClientLoaded` одного соединения: `waitingForRespawn` (`i64::MAX`)
/// или таймер `clientLoadedTimeoutTimer` до тика `until`.
/// Нет записи — клиент загружен.
#[derive(Default)]
pub(super) struct ClientLoading {
    pub(super) players: FastMap<Uuid, i64>,
}

#[chunkwake_units::own_unit]
impl ClientLoading {
    pub(super) fn set(&mut self, uuid: Uuid, now: i64, ticks: Option<i64>) {
        match ticks {
            None => {
                self.players.remove(&uuid);
            }
            Some(ticks) => {
                self.players.insert(uuid, now.saturating_add(ticks));
                if self.players.len() > 256 {
                    self.players.retain(|_, until| *until > now);
                }
            }
        }
    }

    pub(super) fn loaded(&mut self, uuid: Uuid, now: i64) -> bool {
        let Some(&until) = self.players.get(&uuid) else {
            return true;
        };
        if now >= until {
            self.players.remove(&uuid);
            return true;
        }
        false
    }

    pub(super) fn remove(&mut self, uuid: Uuid) {
        self.players.remove(&uuid);
    }
}

/// Общее состояние сессий: игроки онлайн и широковещательный канал.
pub(super) struct Hub {
    /// Кодек кадров play (порог сжатия сервера): рассылка кодируется один раз.
    pub(super) codec: FrameCodec,
    pub(super) players: Mutex<HashMap<Uuid, Online>>,
    pub(super) tx: broadcast::Sender<Broadcast>,
    /// Появления и исчезновения сущностей для событий плагинов.
    pub(super) life: entity_events::Lifecycle,
    /// `hideEntity` и `setVisibleByDefault`.
    pub(super) visibility: visibility::Visibility,
}

#[chunkwake_units::own_unit]
impl Hub {
    pub(super) fn frame(&self, packet: &[u8]) -> Vec<u8> {
        // Ёмкость сразу под сжатый размер: `shrink_to_fit` после сжатия —
        // это realloc + memcpy на каждую рассылку, а рассылок десятки за тик.
        //
        // Запас — доля от размера пакета: обычный zlib даёт около половины,
        // но плотные данные (свет, шум) сжимаются хуже, и на чанке запас
        // `len/2` приводил к реаллокации ровно на самом дорогом пакете.
        let mut out = Vec::with_capacity(packet.len() * 3 / 4 + 64);
        self.codec.encode(packet, &mut out);
        out
    }

    pub(super) fn send(&self, skip: Option<Uuid>, packet: Vec<u8>) {
        self.send_entity(skip, packet, None);
    }

    pub(super) fn send_in(&self, dim: Dimension, packet: Vec<u8>) {
        self.send_dim_except(dim, None, packet);
    }

    /// Пакет одному измерению, кроме `skip` (шкала локатора не показывает себя).
    pub(super) fn send_dim_except(&self, dim: Dimension, skip: Option<Uuid>, packet: Vec<u8>) {
        let _ = self.tx.send(Broadcast {
            skip,
            dim: Some(dim),
            only: None,
            packet: Arc::new(self.frame(&packet)),
            raw: Some(Arc::new(packet)),
            raw_spawn: None,
            entity: None,
            moves: None,
            blocks: None,
        });
    }

    /// Всем во всех мирах: чат и прочее, что не привязано к месту.
    pub(super) fn send_global(&self, packet: Vec<u8>) {
        let _ = self.tx.send(Broadcast {
            skip: None,
            dim: None,
            only: None,
            packet: Arc::new(self.frame(&packet)),
            raw: Some(Arc::new(packet)),
            raw_spawn: None,
            entity: None,
            moves: None,
            blocks: None,
        });
    }

    /// Уже сжатый кадр всем: соседний чанк после пролива света.
    pub(super) fn send_ready(&self, frame: Frame) {
        let _ = self.tx.send(Broadcast {
            skip: None,
            dim: tick_dim(),
            only: None,
            packet: frame,
            raw: None,
            raw_spawn: None,
            entity: None,
            moves: None,
            blocks: None,
        });
    }

    /// Пакет о сущности (не игроке) — только тем, кто её видит.
    pub(super) fn send_about(&self, id: i32, packet: Vec<u8>) {
        self.send_entity(None, packet, Some(EntityEvent::Of(id)));
    }

    /// Как [`Self::send_about`], но мимо игрока `skip` (его клиент сам
    /// двигает сущность).
    pub(super) fn send_about_except(&self, skip: Option<Uuid>, id: i32, packet: Vec<u8>) {
        self.send_entity(skip, packet, Some(EntityEvent::Of(id)));
    }

    /// Пакеты о многих сущностях одной рассылкой; каждый — только видящим.
    pub(super) fn send_many_about(&self, packets: impl IntoIterator<Item = (i32, Vec<u8>)>) {
        // Ёмкость по `size_hint`: на стаде это тысяча лишних перемещений.
        let mut it = packets.into_iter();
        let (low, high) = it.size_hint();
        let hint = high.unwrap_or(low);
        let mut out = Vec::with_capacity(hint.saturating_mul(24).max(256));
        let mut parts = Vec::with_capacity(hint);
        for (id, p) in &mut it {
            let start = out.len();
            self.codec.encode(&p, &mut out);
            parts.push((id, start..out.len()));
        }
        if parts.is_empty() {
            return;
        }
        let _ = self.tx.send(Broadcast {
            skip: None,
            dim: tick_dim(),
            only: None,
            packet: Arc::new(out),
            raw: None,
            raw_spawn: None,
            entity: Some(EntityEvent::Many(Arc::new(parts))),
            moves: None,
            blocks: None,
        });
    }

    /// Новая сущность: спавн получат те, у кого она в дальности.
    pub(super) fn spawn_tracked(&self, t: Tracked, packets: impl IntoIterator<Item = Vec<u8>>) {
        self.life.added(t.id);
        self.show_tracked(t, packets);
    }

    pub(super) fn show_tracked(&self, t: Tracked, packets: impl IntoIterator<Item = Vec<u8>>) {
        let mut out = Vec::new();
        let mut raws = Vec::new();
        for p in packets {
            self.codec.encode(&p, &mut out);
            raws.push(p);
        }
        let _ = self.tx.send(Broadcast {
            skip: None,
            dim: tick_dim(),
            only: None,
            packet: Arc::new(out),
            raw: None,
            raw_spawn: Some(Arc::new(raws)),
            entity: Some(EntityEvent::Spawn(t)),
            moves: None,
            blocks: None,
        });
    }

    /// Показать сущность заново: клиент начал анимацию смерти, а моб выжил.
    pub(super) fn reshow_tracked(&self, t: Tracked, packets: impl IntoIterator<Item = Vec<u8>>) {
        self.send_entity(
            None,
            Vec::new(),
            Some(EntityEvent::GoneAll(Arc::new(vec![t.id]))),
        );
        self.show_tracked(t, packets);
    }

    /// Сущностей не стало: каждому видевшему — `remove_entities` на каждую.
    pub(super) fn remove_tracked(&self, ids: &[i32]) {
        if ids.is_empty() {
            return;
        }
        self.life.removed(ids);
        self.send_entity(
            None,
            Vec::new(),
            Some(EntityEvent::GoneAll(Arc::new(ids.to_vec()))),
        );
    }

    pub(super) fn send_entity(
        &self,
        skip: Option<Uuid>,
        packet: Vec<u8>,
        entity: Option<EntityEvent>,
    ) {
        // Ошибка = нет подписчиков; это нормально.
        let raw = (!packet.is_empty()).then(|| Arc::new(packet.clone()));
        let _ = self.tx.send(Broadcast {
            skip,
            dim: tick_dim(),
            only: None,
            packet: Arc::new(if packet.is_empty() {
                packet
            } else {
                self.frame(&packet)
            }),
            raw: raw.clone(),
            raw_spawn: None,
            entity,
            moves: None,
            blocks: None,
        });
    }
}
