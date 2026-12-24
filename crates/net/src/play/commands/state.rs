//! Переменные сервера, которые меняются командами: геймрулы, белый список,
//! баны, погода, точка возрождения мира, `idle-timeout`.
//!
//! Всё, что не относится к миру, а относится к серверу, живёт здесь и
//! сохраняется в `world/gamerules.json` рядом с миром, чтобы правило не
//! терялось между запусками (как `level.dat` ванилы).

use crate::play::Dimension;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Mutex;
use uuid::Uuid;

/// Значение геймрула: ванила хранит числа, флаги и строки.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RuleValue {
    Bool(bool),
    Int(i64),
    Text(String),
}

impl RuleValue {
    /// Как его показать в чате.
    pub fn render(&self) -> String {
        match self {
            RuleValue::Bool(v) => v.to_string(),
            RuleValue::Int(v) => v.to_string(),
            RuleValue::Text(v) => v.clone(),
        }
    }

    /// Разбор введённого значения по типу умолчания.
    pub fn parse_like(&self, input: &str) -> Option<Self> {
        match self {
            RuleValue::Bool(_) => input.parse::<bool>().ok().map(RuleValue::Bool),
            RuleValue::Int(_) => input.parse::<i64>().ok().map(RuleValue::Int),
            RuleValue::Text(_) => Some(RuleValue::Text(input.to_owned())),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            RuleValue::Bool(v) => *v,
            RuleValue::Int(v) => *v != 0,
            RuleValue::Text(v) => v == "true",
        }
    }

    pub fn as_int(&self) -> i64 {
        match self {
            RuleValue::Bool(v) => i64::from(*v),
            RuleValue::Int(v) => *v,
            RuleValue::Text(_) => 0,
        }
    }
}

/// Предупреждение, если `random_tick_speed` съест тик: работа растёт прямо
/// пропорционально правилу, а сохраняется оно вместе с миром.
fn random_tick_warning(rules: &BTreeMap<String, RuleValue>) -> Option<String> {
    let speed = rules.get("random_tick_speed")?.as_int();
    (speed > 100).then(|| {
        format!(
            "random_tick_speed is {speed} (vanilla 3): random ticks cost {} times more and may \
             stall the server; reset with /gamerule random_tick_speed 3",
            speed / 3
        )
    })
}

/// Ванильные умолчания 26.3.
///
/// Имена и типы взяты из `reports/commands.json` этой же версии: в 26.x
/// правила переименованы в snake_case (`keep_inventory`, `advance_time`) и
/// у каждого объявлен парсер — `brigadier:bool` или `brigadier:integer`.
/// Список полный: `/gamerule` без аргументов должен показывать ровно то же,
/// что ванила, даже если тик пока читает не все правила.
pub fn defaults() -> BTreeMap<String, RuleValue> {
    let mut m = BTreeMap::new();
    let flag = |m: &mut BTreeMap<String, RuleValue>, name: &str, value: bool| {
        m.insert(name.to_owned(), RuleValue::Bool(value));
    };
    let number = |m: &mut BTreeMap<String, RuleValue>, name: &str, value: i64| {
        m.insert(name.to_owned(), RuleValue::Int(value));
    };
    let flags: &[(&str, bool)] = &[
        ("advance_time", true),
        ("advance_weather", true),
        ("allow_entering_nether_using_portals", true),
        ("block_drops", true),
        ("block_explosion_drop_decay", true),
        ("command_block_output", true),
        ("command_blocks_work", true),
        ("drowning_damage", true),
        ("elytra_movement_check", true),
        ("ender_pearls_vanish_on_death", true),
        ("entity_drops", true),
        ("fall_damage", true),
        ("fire_damage", true),
        ("forgive_dead_players", true),
        ("freeze_damage", true),
        ("global_sound_events", true),
        ("immediate_respawn", false),
        ("keep_inventory", false),
        ("lava_source_conversion", false),
        ("limited_crafting", false),
        ("locator_bar", true),
        ("log_admin_commands", true),
        ("minecart_improvements", false),
        ("mob_drops", true),
        ("mob_explosion_drop_decay", true),
        ("mob_griefing", true),
        ("natural_health_regeneration", true),
        ("player_movement_check", true),
        ("projectiles_can_break_blocks", false),
        ("pvp", true),
        ("raids", true),
        ("reduced_debug_info", false),
        ("send_command_feedback", true),
        ("show_advancement_messages", true),
        ("show_death_messages", true),
        ("spawn_mobs", true),
        ("spawn_monsters", true),
        ("spawn_patrols", true),
        ("spawn_phantoms", true),
        ("spawn_wandering_traders", true),
        ("spawn_wardens", true),
        ("spawner_blocks_work", true),
        ("spectators_generate_chunks", true),
        ("spread_vines", true),
        ("tnt_explodes", true),
        ("tnt_explosion_drop_decay", true),
        ("universal_anger", false),
        ("water_source_conversion", true),
    ];
    let numbers: &[(&str, i64)] = &[
        ("fire_spread_radius_around_player", 128),
        ("max_block_modifications", 32_768),
        ("max_command_forks", 65_536),
        ("max_command_sequence_length", 65_536),
        ("max_entity_cramming", 24),
        ("max_minecart_speed", 8),
        ("max_snow_accumulation_height", 1),
        ("players_nether_portal_creative_delay", 0),
        ("players_nether_portal_default_delay", 80),
        ("players_sleeping_percentage", 100),
        ("random_tick_speed", 3),
        ("respawn_radius", 10),
    ];
    for (name, value) in flags {
        flag(&mut m, name, *value);
    }
    for (name, value) in numbers {
        number(&mut m, name, *value);
    }
    m
}

/// Геймрулы и остальные переменные сервера.
#[derive(Debug)]
pub struct ServerVars {
    rules: Mutex<BTreeMap<String, RuleValue>>,
    /// Точка возрождения каждого измерения (ключ `dimension`); `None` в карте —
    /// спавн из настроек мира.
    world_spawns: Mutex<BTreeMap<String, [f64; 3]>>,
    /// `advance_weather` не трогает явно выставленную погоду, пока она не сменится.
    weather: Mutex<Weather>,
    /// `setidletimeout`: минуты; 0 — выключено.
    idle_timeout: Mutex<i64>,
    /// Белый список (`white-list` + `/whitelist`).
    whitelist: Mutex<AccessLists>,
    /// Последний адрес входа по имени: `/ban-ip <игрок>` банит адрес, как
    /// ваниль, а не строку с ником.
    known_ips: Mutex<BTreeMap<String, IpAddr>>,
    /// Последний UUID входа по имени: нужен для `whitelist.json`.
    known_uuids: Mutex<BTreeMap<String, Uuid>>,
    /// `save-off` — автосейв приостановлен.
    saving: Mutex<bool>,
    /// Открыт ли сервер в LAN (`/publish`).
    published: Mutex<Option<u16>>,
    /// Граница каждого измерения (`/worldborder`).
    borders: Mutex<BTreeMap<Dimension, WorldBorder>>,
    path: Option<std::path::PathBuf>,
}

/// Погода: ясная, дождь, гроза, и сколько тиков осталось.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weather {
    pub rain: bool,
    pub thunder: bool,
    /// Длительность, переданная командой; нормализуется в `set_weather`.
    pub ticks: i64,
    #[serde(default)]
    pub clear_ticks: i64,
    #[serde(default)]
    pub rain_ticks: i64,
    #[serde(default)]
    pub thunder_ticks: i64,
}

/// Белый список и баны.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AccessLists {
    #[serde(default)]
    pub whitelist: Vec<String>,
    #[serde(default)]
    pub banned_players: Vec<String>,
    #[serde(default)]
    pub banned_ips: Vec<String>,
}

/// Адрес без IPv4-mapped обёртки: `::ffff:127.0.0.1` -> `127.0.0.1`.
pub fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    }
}

/// `UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(UTF_8))`.
fn offline_uuid(name: &str) -> Uuid {
    use md5::Digest;
    let digest = md5::Md5::digest(format!("OfflinePlayer:{name}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest);
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

fn json_str<'a>(entry: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(serde_json::Value::as_str)
}

fn read_json_array(path: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

fn write_json(path: &std::path::Path, value: &[serde_json::Value]) {
    match serde_json::to_string(value) {
        Ok(text) => {
            if let Err(e) = std::fs::write(path, text) {
                tracing::error!("write {}: {e}", path.display());
            }
        }
        Err(e) => tracing::error!("encode {}: {e}", path.display()),
    }
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    // Howard Hinnant, `civil_from_days`.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month, day)
}

/// Текущее время в формате ISO-8601 UTC (`2026-05-12T10:30:00Z`).
fn now_iso() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64);
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// Диаметр ванильной границы: `WorldBorder.MAX_SIZE`.
pub const BORDER_MAX_SIZE: f64 = 5.9999968e7;
/// Край мира, за который центр и кромка границы не выходят.
pub const BORDER_MAX_CENTER: f64 = 2.9999984e7;

/// Граница мира. Поля анимации живут только в памяти: на диск пишется итог.
#[derive(Clone, Debug)]
pub struct WorldBorder {
    pub center_x: f64,
    pub center_z: f64,
    /// Диаметр в начале сдвига.
    pub from: f64,
    /// Диаметр в конце сдвига. Без анимации равен `from`.
    pub to: f64,
    /// Игровое время начала сдвига. `lerp_ticks == 0` — граница стоит.
    pub lerp_start: i64,
    pub lerp_ticks: i64,
    pub damage: f32,
    pub buffer: f32,
    pub warning_blocks: i32,
    pub warning_time: i32,
}

impl Default for WorldBorder {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            from: BORDER_MAX_SIZE,
            to: BORDER_MAX_SIZE,
            lerp_start: 0,
            lerp_ticks: 0,
            damage: 0.2,
            buffer: 5.0,
            warning_blocks: 5,
            warning_time: 15,
        }
    }
}

impl WorldBorder {
    /// Диаметр в момент `now`.
    pub fn size_at(&self, now: i64) -> f64 {
        if self.lerp_ticks <= 0 {
            return self.to;
        }
        let elapsed = (now - self.lerp_start).clamp(0, self.lerp_ticks);
        let t = elapsed as f64 / self.lerp_ticks as f64;
        self.from + (self.to - self.from) * t
    }

    /// Урон `LivingEntity.baseTick` в точке `(x, z)`.
    ///
    /// `dist` — расстояние до кромки плюс `safeZone`. Снаружи и при ненулевом
    /// уроне за блок это `max(1, floor(-dist * damage))`, иначе `0`.
    pub fn outside_damage(&self, now: i64, x: f64, z: f64) -> f32 {
        let per_block = f64::from(self.damage);
        if per_block <= 0.0 {
            return 0.0;
        }
        let dist = self.distance_to(now, x, z) + f64::from(self.buffer);
        if dist >= 0.0 {
            return 0.0;
        }
        ((-dist) * per_block).floor().max(1.0) as f32
    }

    /// `WorldBorder.getDistanceToBorder(x, z)`: расстояние до ближайшей
    /// кромки. Отрицательное снаружи, положительное внутри.
    pub fn distance_to(&self, now: i64, x: f64, z: f64) -> f64 {
        let half = self.size_at(now) / 2.0;
        let (min_x, max_x) = (self.center_x - half, self.center_x + half);
        let (min_z, max_z) = (self.center_z - half, self.center_z + half);
        let from_west = x - min_x;
        let from_east = max_x - x;
        let from_north = z - min_z;
        let from_south = max_z - z;
        from_west.min(from_east).min(from_north).min(from_south)
    }

    /// `WorldBorder.isWithinBounds(x, z, margin)`.
    pub fn is_within(&self, now: i64, x: f64, z: f64, margin: f64) -> bool {
        let half = self.size_at(now) / 2.0;
        x >= self.center_x - half - margin
            && x < self.center_x + half + margin
            && z >= self.center_z - half - margin
            && z < self.center_z + half + margin
    }

    /// `WorldBorder.clampToBounds`: блок для поиска портала после
    /// масштабирования координат между измерениями.
    pub fn clamp_to_bounds(&self, now: i64, pos: [f64; 3]) -> [i32; 3] {
        let half = self.size_at(now) / 2.0;
        let clamp = |value: f64, center: f64| {
            let min = (center - half).max(-BORDER_MAX_CENTER).floor() as i32;
            let max = (center + half).min(BORDER_MAX_CENTER).ceil() as i32 - 1;
            (value.floor() as i32).clamp(min, max.max(min))
        };
        [
            clamp(pos[0], self.center_x),
            pos[1].floor() as i32,
            clamp(pos[2], self.center_z),
        ]
    }

    /// `WorldBorder.isWithinBounds(BlockPos)`: блок может пересекать
    /// границу даже тогда, когда его центр уже снаружи.
    pub fn contains_block(&self, now: i64, pos: [i32; 3]) -> bool {
        let half = self.size_at(now) / 2.0;
        let min_x = (self.center_x - half).max(-BORDER_MAX_CENTER);
        let max_x = (self.center_x + half).min(BORDER_MAX_CENTER);
        let min_z = (self.center_z - half).max(-BORDER_MAX_CENTER);
        let max_z = (self.center_z + half).min(BORDER_MAX_CENTER);
        pos[0] as f64 + 1.0 > min_x
            && (pos[0] as f64) < max_x
            && pos[2] as f64 + 1.0 > min_z
            && (pos[2] as f64) < max_z
    }

    /// Прямоугольник целых блоков целиком внутри границы. `max` включён.
    pub fn contains_box(&self, now: i64, min: [i32; 2], max: [i32; 2]) -> bool {
        let half = self.size_at(now) / 2.0;
        (min[0] as f64) >= (self.center_x - half).max(-BORDER_MAX_CENTER)
            && (max[0] as f64 + 1.0) <= (self.center_x + half).min(BORDER_MAX_CENTER)
            && (min[1] as f64) >= (self.center_z - half).max(-BORDER_MAX_CENTER)
            && (max[1] as f64 + 1.0) <= (self.center_z + half).min(BORDER_MAX_CENTER)
    }

    /// Останавливает горизонтальное движение коробки у кромки. Если коробка
    /// уже оказалась снаружи (например, граница сжалась), путь обратно открыт.
    pub fn clip_movement(
        &self,
        now: i64,
        from: [f64; 3],
        mut to: [f64; 3],
        width: f64,
    ) -> [f64; 3] {
        let half = self.size_at(now) / 2.0;
        let radius = width / 2.0;
        let min_x = (self.center_x - half).max(-BORDER_MAX_CENTER) + radius;
        let max_x = (self.center_x + half).min(BORDER_MAX_CENTER) - radius;
        let min_z = (self.center_z - half).max(-BORDER_MAX_CENTER) + radius;
        let max_z = (self.center_z + half).min(BORDER_MAX_CENTER) - radius;
        if min_x <= max_x
            && min_z <= max_z
            && (min_x..=max_x).contains(&from[0])
            && (min_z..=max_z).contains(&from[2])
        {
            to[0] = to[0].clamp(min_x, max_x);
            to[2] = to[2].clamp(min_z, max_z);
        }
        to
    }

    /// `CollisionGetter.clipIncludingBorder`: для луча снаряда учитывается
    /// точка, а не ширина сущности. Верхнюю кромку `clampVec3ToBound` сдвигает
    /// внутрь на float `1e-5`.
    pub fn clip_projectile(&self, now: i64, from: [f64; 3], mut to: [f64; 3]) -> [f64; 3] {
        if self.is_within(now, from[0], from[2], 0.0) && !self.is_within(now, to[0], to[2], 0.0) {
            let half = self.size_at(now) / 2.0;
            let epsilon = 1e-5_f32 as f64;
            to[0] = to[0].clamp(
                (self.center_x - half).max(-BORDER_MAX_CENTER),
                (self.center_x + half).min(BORDER_MAX_CENTER) - epsilon,
            );
            to[2] = to[2].clamp(
                (self.center_z - half).max(-BORDER_MAX_CENTER),
                (self.center_z + half).min(BORDER_MAX_CENTER) - epsilon,
            );
        }
        to
    }

    /// Снимок для `initialize_border`: старый и новый диаметр и остаток анимации.
    pub fn login(&self, now: i64) -> chunkwake_protocol::play::BorderState {
        let left = if self.lerp_ticks <= 0 {
            0
        } else {
            (self.lerp_ticks - (now - self.lerp_start)).clamp(0, self.lerp_ticks)
        };
        let settled = left == 0;
        chunkwake_protocol::play::BorderState {
            center_x: self.center_x,
            center_z: self.center_z,
            old_size: if settled { self.to } else { self.from },
            new_size: self.to,
            lerp_millis: left.saturating_mul(50),
            warning_blocks: self.warning_blocks,
            warning_time: self.warning_time,
        }
    }
}

/// Что получилось у `/worldborder set|add`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BorderResize {
    Immediate(f64),
    Grow { size: f64, ticks: i64 },
    Shrink { size: f64, ticks: i64 },
    NoChange,
    TooSmall,
    TooBig,
}

/// Граница, которую пишем в `gamerules.json`. Анимация к этому моменту уже снята.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct SavedBorder {
    #[serde(default)]
    center_x: f64,
    #[serde(default)]
    center_z: f64,
    #[serde(default = "default_border_size")]
    size: f64,
    #[serde(default = "default_border_damage")]
    damage: f32,
    #[serde(default = "default_border_buffer")]
    buffer: f32,
    #[serde(default = "default_warning_blocks")]
    warning_blocks: i32,
    #[serde(default = "default_warning_time")]
    warning_time: i32,
}

impl Default for SavedBorder {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            size: default_border_size(),
            damage: default_border_damage(),
            buffer: default_border_buffer(),
            warning_blocks: default_warning_blocks(),
            warning_time: default_warning_time(),
        }
    }
}

fn default_border_size() -> f64 {
    BORDER_MAX_SIZE
}
fn default_border_damage() -> f32 {
    0.2
}
fn default_border_buffer() -> f32 {
    5.0
}
fn default_warning_blocks() -> i32 {
    5
}
fn default_warning_time() -> i32 {
    15
}

impl From<SavedBorder> for WorldBorder {
    fn from(saved: SavedBorder) -> Self {
        Self {
            center_x: saved.center_x,
            center_z: saved.center_z,
            from: saved.size,
            to: saved.size,
            lerp_start: 0,
            lerp_ticks: 0,
            damage: saved.damage,
            buffer: saved.buffer,
            warning_blocks: saved.warning_blocks,
            warning_time: saved.warning_time,
        }
    }
}

/// Сохраняемые переменные (без путей и без мьютексов).
#[derive(Serialize, Deserialize)]
struct Saved {
    #[serde(default = "defaults")]
    rules: BTreeMap<String, RuleValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    world_spawn: Option<[f64; 3]>,
    #[serde(default)]
    world_spawns: BTreeMap<String, [f64; 3]>,
    #[serde(default)]
    access: AccessLists,
    /// Старые миры хранили только границу обычного мира.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    border: Option<SavedBorder>,
    #[serde(default)]
    borders: BTreeMap<String, SavedBorder>,
}

fn default_borders() -> BTreeMap<Dimension, WorldBorder> {
    [Dimension::Overworld, Dimension::Nether, Dimension::End]
        .into_iter()
        .map(|dim| (dim, WorldBorder::default()))
        .collect()
}

impl ServerVars {
    /// Без файла: тесты и сервер в памяти.
    pub fn ephemeral() -> Self {
        Self {
            rules: Mutex::new(defaults()),
            world_spawns: Mutex::new(BTreeMap::new()),
            weather: Mutex::new(Weather::default()),
            idle_timeout: Mutex::new(0),
            whitelist: Mutex::new(AccessLists::default()),
            known_ips: Mutex::new(BTreeMap::new()),
            known_uuids: Mutex::new(BTreeMap::new()),
            saving: Mutex::new(true),
            published: Mutex::new(None),
            borders: Mutex::new(default_borders()),
            path: None,
        }
    }

    /// `pvp` из `server.properties`, если файл мира этот ключ ещё не хранит.
    ///
    /// Уже записанное `/gamerule pvp` остаётся. В память пишется сразу, на диск —
    /// вместе со следующим сохранением правил.
    pub fn seed_pvp(&self, enabled: bool) {
        if self.saved_rule_present("pvp") {
            return;
        }
        let mut rules = self.rules.lock().unwrap();
        if let Some(slot) = rules.get_mut("pvp") {
            *slot = RuleValue::Bool(enabled);
        }
    }

    fn saved_rule_present(&self, name: &str) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return false;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return false;
        };
        value
            .get("rules")
            .and_then(|rules| rules.get(name))
            .is_some()
    }

    /// Читает `gamerules.json` из каталога мира; нет файла — умолчания.
    pub fn load(dir: &std::path::Path) -> Self {
        let path = dir.join("gamerules.json");
        let saved = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Saved>(&text).ok());
        let mut rules = defaults();
        let mut borders = default_borders();
        let (spawns, access) = match saved {
            Some(saved) => {
                // Незнакомые правила из файла сохраняем: их могла записать
                // другая версия сервера, и терять их при сохранении нельзя.
                rules.extend(saved.rules);
                if let Some(border) = saved.border {
                    borders.insert(Dimension::Overworld, border.into());
                }
                for (key, border) in saved.borders {
                    if let Some(dim) = Dimension::from_key(&key) {
                        borders.insert(dim, border.into());
                    }
                }
                let mut spawns = saved.world_spawns;
                // Старый файл хранил одну точку — это спавн оверворлда.
                if let Some(old) = saved.world_spawn {
                    spawns
                        .entry(Dimension::Overworld.key().to_owned())
                        .or_insert(old);
                }
                (spawns, saved.access)
            }
            None => (BTreeMap::new(), AccessLists::default()),
        };
        if let Some(warning) = random_tick_warning(&rules) {
            tracing::warn!("{warning}");
        }
        Self {
            rules: Mutex::new(rules),
            world_spawns: Mutex::new(spawns),
            weather: Mutex::new(Weather::default()),
            idle_timeout: Mutex::new(0),
            whitelist: Mutex::new(access),
            known_ips: Mutex::new(BTreeMap::new()),
            known_uuids: Mutex::new(BTreeMap::new()),
            saving: Mutex::new(true),
            published: Mutex::new(None),
            borders: Mutex::new(borders),
            path: Some(path),
        }
    }

    /// Все правила по алфавиту: `/gamerule` без аргументов и дерево.
    pub fn rule_names(&self) -> Vec<String> {
        self.rules.lock().unwrap().keys().cloned().collect()
    }

    pub fn rule(&self, name: &str) -> Option<RuleValue> {
        self.rules.lock().unwrap().get(name).cloned()
    }

    /// Установка правила: `None` — такого правила нет.
    pub fn set_rule(&self, name: &str, value: RuleValue) -> Option<RuleValue> {
        let mut rules = self.rules.lock().unwrap();
        let slot = rules.get_mut(name)?;
        let old = slot.clone();
        *slot = value;
        let warning = (name == "random_tick_speed")
            .then(|| random_tick_warning(&rules))
            .flatten();
        drop(rules);
        if let Some(warning) = warning {
            tracing::warn!("{warning}");
        }
        self.save();
        Some(old)
    }

    /// Удобное чтение флага из тика: без аллокаций.
    pub fn flag(&self, name: &str) -> bool {
        self.rules
            .lock()
            .unwrap()
            .get(name)
            .is_some_and(RuleValue::as_bool)
    }

    pub fn number(&self, name: &str) -> i64 {
        self.rules
            .lock()
            .unwrap()
            .get(name)
            .map_or(0, RuleValue::as_int)
    }

    pub fn weather(&self) -> Weather {
        *self.weather.lock().unwrap()
    }

    pub fn set_weather(&self, weather: Weather) {
        let mut weather = weather;
        if weather.clear_ticks == 0 && weather.rain_ticks == 0 && weather.thunder_ticks == 0 {
            if weather.rain {
                weather.rain_ticks = weather.ticks;
                weather.thunder_ticks = weather.ticks;
            } else {
                weather.clear_ticks = weather.ticks;
            }
        }
        *self.weather.lock().unwrap() = weather;
    }

    /// Только флаги дождя и грозы (плагин отменил смену погоды), таймеры не трогаем.
    pub fn set_weather_flags(&self, rain: bool, thunder: bool) {
        let mut weather = self.weather.lock().unwrap();
        weather.rain = rain;
        weather.thunder = thunder;
    }

    /// Продвигает цикл погоды; новое состояние возвращается только когда его
    /// нужно отправить клиентам.
    pub fn tick_weather(&self) -> Option<Weather> {
        if !self.flag("advance_weather") {
            return None;
        }
        let mut weather = self.weather.lock().unwrap();
        let before = (weather.rain, weather.thunder);
        if weather.clear_ticks > 0 {
            weather.clear_ticks -= 1;
            weather.rain = false;
            weather.thunder = false;
            if weather.clear_ticks == 0 {
                weather.rain_ticks = 0;
                weather.thunder_ticks = 0;
            }
        } else if weather.rain_ticks == 0 && weather.thunder_ticks == 0 {
            // Новый мир или первый тик после принудительной ясной погоды.
            weather.rain_ticks = 12_000 + rand::random::<i64>().rem_euclid(168_001);
            weather.thunder_ticks = 12_000 + rand::random::<i64>().rem_euclid(168_001);
        } else {
            if weather.rain_ticks > 0 {
                weather.rain_ticks -= 1;
            }
            if weather.rain_ticks == 0 {
                weather.rain_ticks = if weather.rain {
                    12_000 + rand::random::<i64>().rem_euclid(168_001)
                } else {
                    12_000 + rand::random::<i64>().rem_euclid(12_001)
                };
                weather.rain = !weather.rain;
            }
            if weather.thunder_ticks > 0 {
                weather.thunder_ticks -= 1;
            }
            if weather.thunder_ticks == 0 {
                weather.thunder_ticks = if weather.thunder {
                    12_000 + rand::random::<i64>().rem_euclid(168_001)
                } else {
                    3_600 + rand::random::<i64>().rem_euclid(12_001)
                };
                // Гроза бывает только при дожде. Раньше `/weather rain N`
                // ставил обоим таймерам N, и в тик окончания дождя гром
                // включался следом за ним.
                if weather.thunder || weather.rain {
                    weather.thunder = !weather.thunder;
                }
            }
        }
        weather.ticks = weather.clear_ticks.max(weather.rain_ticks);
        (before != (weather.rain, weather.thunder)).then_some(*weather)
    }

    pub fn world_spawn(&self, key: &str) -> Option<[f64; 3]> {
        self.world_spawns.lock().unwrap().get(key).copied()
    }

    pub fn set_world_spawn(&self, key: &str, pos: [f64; 3]) {
        self.world_spawns
            .lock()
            .unwrap()
            .insert(key.to_owned(), pos);
        self.save();
    }

    pub fn idle_timeout(&self) -> i64 {
        *self.idle_timeout.lock().unwrap()
    }

    pub fn set_idle_timeout(&self, minutes: i64) {
        *self.idle_timeout.lock().unwrap() = minutes;
    }

    pub fn access(&self) -> AccessLists {
        self.whitelist.lock().unwrap().clone()
    }

    /// Перечитывает `whitelist.json`, `banned-players.json` и `banned-ips.json`
    /// из каталога сервера. Отсутствующий файл список не очищает: его мог не
    /// создать ни один плагин, а правила из `gamerules.json` уже загружены.
    pub fn reload_access(&self, server_dir: &std::path::Path) -> bool {
        fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
            // Howard Hinnant, `days_from_civil`.
            let y = year - i64::from(month <= 2);
            let era = if y >= 0 { y } else { y - 399 } / 400;
            let yoe = y - era * 400;
            let mp = month + if month > 2 { -3 } else { 9 };
            let doy = (153 * mp + 2) / 5 + day - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            era * 146_097 + doe - 719_468
        }

        /// ISO-8601 с `Z`, `+0000` или `+00:00` → секунды Unix.
        fn parse_utc(text: &str) -> Option<i64> {
            let text = text.trim();
            let (date, rest) = text.split_once('T').or_else(|| text.split_once(' '))?;
            let mut date = date.split('-');
            let year = date.next()?.parse::<i64>().ok()?;
            let month = date.next()?.parse::<i64>().ok()?;
            let day = date.next()?.parse::<i64>().ok()?;
            let (time, offset) = match rest.strip_suffix('Z') {
                Some(time) => (time, 0),
                None => match rest.rfind(['+', '-']) {
                    Some(pos) => {
                        let (time, zone) = rest.split_at(pos);
                        let sign = if zone.starts_with('-') { -1 } else { 1 };
                        let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
                        let (hours, minutes) = match digits.len() {
                            4 => (&digits[..2], &digits[2..]),
                            2 => (&digits[..2], "0"),
                            _ => return None,
                        };
                        (
                            time,
                            sign * (hours.parse::<i64>().ok()? * 60
                                + minutes.parse::<i64>().ok()?),
                        )
                    }
                    None => (rest, 0),
                },
            };
            let mut time = time.trim().split(':');
            let hours = time.next()?.parse::<i64>().ok()?;
            let minutes = time.next()?.parse::<i64>().ok()?;
            let seconds = time.next()?.split('.').next()?.parse::<i64>().ok()?;
            Some(
                days_from_civil(year, month, day) * 86_400 + hours * 3_600 + minutes * 60 + seconds
                    - offset * 60,
            )
        }

        fn read(file: &std::path::Path, key: &str, expiring: bool) -> Option<Vec<String>> {
            let text = std::fs::read_to_string(file).ok()?;
            let value: serde_json::Value = serde_json::from_str(&text).ok()?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs() as i64;
            let mut names = Vec::new();
            for entry in value.as_array()? {
                let expires = entry
                    .get("expires")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("forever");
                if expiring
                    && !expires.eq_ignore_ascii_case("forever")
                    && parse_utc(expires).is_some_and(|until| until <= now)
                {
                    continue;
                }
                let Some(name) = entry
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                else {
                    continue;
                };
                if !names
                    .iter()
                    .any(|seen: &String| seen.eq_ignore_ascii_case(name))
                {
                    names.push(name.to_owned());
                }
            }
            Some(names)
        }
        let mut access = self.whitelist.lock().unwrap();
        let mut changed = false;
        if let Some(names) = read(&server_dir.join("whitelist.json"), "name", false) {
            access.whitelist = names;
            changed = true;
        }
        if let Some(names) = read(&server_dir.join("banned-players.json"), "name", true) {
            access.banned_players = names;
            changed = true;
        }
        if let Some(names) = read(&server_dir.join("banned-ips.json"), "ip", true) {
            access.banned_ips = names;
            changed = true;
        }
        changed
    }

    /// Изменение списков: `Some(true)` — добавить, `Some(false)` — убрать.
    pub fn update_access(&self, list: AccessList, name: &str, add: Option<bool>) -> bool {
        self.update_access_reason(list, name, add, None)
    }

    /// То же с причиной бана: она попадает в `banned-*.json` для новой записи.
    pub fn update_access_reason(
        &self,
        list: AccessList,
        name: &str,
        add: Option<bool>,
        reason: Option<&str>,
    ) -> bool {
        let mut access = self.whitelist.lock().unwrap();
        let names = match list {
            AccessList::Whitelist => &mut access.whitelist,
            AccessList::BannedPlayers => &mut access.banned_players,
            AccessList::BannedIps => &mut access.banned_ips,
        };
        let present = names.iter().any(|n| n.eq_ignore_ascii_case(name));
        let changed = match add {
            Some(true) if !present => {
                names.push(name.to_owned());
                true
            }
            Some(false) if present => {
                names.retain(|n| !n.eq_ignore_ascii_case(name));
                true
            }
            Some(true) | Some(false) => false,
            None => false,
        };
        drop(access);
        if changed {
            self.save();
            self.save_access_files(reason);
        }
        changed
    }

    /// Пишет канонические `whitelist.json`/`banned-*.json` после команд,
    /// чтобы API и внешние инструменты видели то же, что и проверка входа.
    fn save_access_files(&self, reason: Option<&str>) {
        let Some(server_dir) = self
            .path
            .as_deref()
            .and_then(std::path::Path::parent)
            .and_then(std::path::Path::parent)
        else {
            return;
        };
        let access = self.whitelist.lock().unwrap().clone();
        let now = now_iso();
        let reason = reason.unwrap_or("Banned by an operator.");

        let old = read_json_array(&server_dir.join("whitelist.json"));
        let mut whitelist = Vec::new();
        for name in &access.whitelist {
            if let Some(entry) = old
                .iter()
                .find(|entry| json_str(entry, "name").is_some_and(|n| n.eq_ignore_ascii_case(name)))
            {
                whitelist.push(entry.clone());
            } else {
                whitelist.push(serde_json::json!({
                    "uuid": self.access_uuid(name),
                    "name": name,
                }));
            }
        }
        write_json(&server_dir.join("whitelist.json"), &whitelist);

        let old = read_json_array(&server_dir.join("banned-players.json"));
        let mut banned_players = Vec::new();
        for name in &access.banned_players {
            if let Some(entry) = old
                .iter()
                .find(|entry| json_str(entry, "name").is_some_and(|n| n.eq_ignore_ascii_case(name)))
            {
                banned_players.push(entry.clone());
            } else {
                banned_players.push(serde_json::json!({
                    "uuid": self.access_uuid(name),
                    "name": name,
                    "created": now,
                    "source": "Server",
                    "expires": "forever",
                    "reason": reason,
                }));
            }
        }
        write_json(&server_dir.join("banned-players.json"), &banned_players);

        let old = read_json_array(&server_dir.join("banned-ips.json"));
        let mut banned_ips = Vec::new();
        for ip in &access.banned_ips {
            if let Some(entry) = old
                .iter()
                .find(|entry| json_str(entry, "ip").is_some_and(|v| v.eq_ignore_ascii_case(ip)))
            {
                banned_ips.push(entry.clone());
            } else {
                banned_ips.push(serde_json::json!({
                    "ip": ip,
                    "created": now,
                    "source": "Server",
                    "expires": "forever",
                    "reason": reason,
                }));
            }
        }
        write_json(&server_dir.join("banned-ips.json"), &banned_ips);
    }

    /// UUID для новой записи `whitelist.json`: известный вход, иначе
    /// ванильный офлайн-UUID `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`.
    fn access_uuid(&self, name: &str) -> Uuid {
        self.known_uuids
            .lock()
            .unwrap()
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or_else(|| offline_uuid(name))
    }

    /// IPv4-mapped IPv6 (`::ffff:127.0.0.1`) банится тем же адресом, что
    /// пришёл по IPv4: иначе `/ban-ip` обходится сменой стека.
    ///
    /// Карта ограничена 4096 именами: при переполнении вытесняется запись
    /// с наименьшим именем. Для бана всегда можно указать сам адрес.
    pub fn ensure_known_ip(&self, name: &str, ip: IpAddr) {
        const MAX: usize = 4096;
        let key = name.to_ascii_lowercase();
        let mut ips = self.known_ips.lock().unwrap();
        if !ips.contains_key(&key) && ips.len() >= MAX {
            ips.pop_first();
        }
        ips.insert(key, canonical_ip(ip));
    }

    /// Запоминает UUID входа: он нужен `/whitelist add` для `whitelist.json`.
    pub fn ensure_known_uuid(&self, name: &str, uuid: Uuid) {
        const MAX: usize = 4096;
        let key = name.to_ascii_lowercase();
        let mut uuids = self.known_uuids.lock().unwrap();
        if !uuids.contains_key(&key) && uuids.len() >= MAX {
            uuids.pop_first();
        }
        uuids.insert(key, uuid);
    }

    /// Адрес последнего входа игрока с таким именем.
    pub fn known_ip(&self, name: &str) -> Option<IpAddr> {
        self.known_ips
            .lock()
            .unwrap()
            .get(&name.to_ascii_lowercase())
            .copied()
    }

    /// Имена, последний вход которых был с этого адреса. Нужно `/ban-ip`
    /// по адресу: в ванили он выгоняет всех, кто сейчас сидит на нём.
    pub fn names_with_ip(&self, ip: IpAddr) -> Vec<String> {
        let ip = canonical_ip(ip);
        self.known_ips
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, known)| **known == ip)
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub fn is_allowed(&self, list: AccessList, name: &str) -> bool {
        let access = self.whitelist.lock().unwrap();
        let names = match list {
            AccessList::Whitelist => &access.whitelist,
            AccessList::BannedPlayers => &access.banned_players,
            AccessList::BannedIps => &access.banned_ips,
        };
        names.iter().any(|n| n.eq_ignore_ascii_case(name))
    }

    pub fn saving(&self) -> bool {
        *self.saving.lock().unwrap()
    }

    pub fn set_saving(&self, on: bool) {
        *self.saving.lock().unwrap() = on;
    }

    pub fn published(&self) -> Option<u16> {
        *self.published.lock().unwrap()
    }

    pub fn set_published(&self, port: Option<u16>) {
        *self.published.lock().unwrap() = port;
    }

    pub fn border(&self, dim: Dimension) -> WorldBorder {
        self.borders
            .lock()
            .unwrap()
            .get(&dim)
            .cloned()
            .unwrap_or_default()
    }

    pub fn border_at(&self, dim: Dimension, now: i64) -> WorldBorder {
        let mut border = self.border(dim);
        if border.lerp_ticks > 0 && now - border.lerp_start >= border.lerp_ticks {
            border.from = border.to;
            border.lerp_ticks = 0;
        }
        border
    }

    /// Доехавшие границы: `мир, было, стало, тики` для события завершения.
    pub fn settle_borders(&self, now: i64) -> Vec<(Dimension, f64, f64, i64)> {
        let mut borders = self.borders.lock().unwrap();
        let mut out = Vec::new();
        for (&dim, b) in borders.iter_mut() {
            if b.lerp_ticks > 0 && now - b.lerp_start >= b.lerp_ticks {
                out.push((dim, b.from, b.to, b.lerp_ticks));
                b.from = b.to;
                b.lerp_ticks = 0;
            }
        }
        out
    }

    /// `/worldborder set|add`. `adding` прибавляет расстояние к текущему диаметру.
    pub fn resize_border(
        &self,
        dim: Dimension,
        distance: f64,
        ticks: i64,
        now: i64,
        adding: bool,
    ) -> BorderResize {
        let mut borders = self.borders.lock().unwrap();
        let border = borders.entry(dim).or_default();
        let current = border.size_at(now);
        let next = if adding { current + distance } else { distance };
        if next < 1.0 {
            return BorderResize::TooSmall;
        }
        if next > BORDER_MAX_SIZE {
            return BorderResize::TooBig;
        }
        if ticks <= 0 && (next - current).abs() < 1e-6 {
            return BorderResize::NoChange;
        }
        if ticks <= 0 {
            border.from = next;
            border.to = next;
            border.lerp_ticks = 0;
            drop(borders);
            self.save();
            return BorderResize::Immediate(next);
        }
        border.from = current;
        border.to = next;
        border.lerp_start = now;
        border.lerp_ticks = ticks;
        drop(borders);
        self.save();
        if next > current {
            BorderResize::Grow { size: next, ticks }
        } else {
            BorderResize::Shrink { size: next, ticks }
        }
    }

    /// `/worldborder center`. `None` — центр или кромка выходят за мир.
    pub fn set_border_center(&self, dim: Dimension, x: f64, z: f64) -> bool {
        if x.abs() > BORDER_MAX_CENTER || z.abs() > BORDER_MAX_CENTER {
            return false;
        }
        let mut borders = self.borders.lock().unwrap();
        let border = borders.entry(dim).or_default();
        if (border.center_x - x).abs() < 1e-4 && (border.center_z - z).abs() < 1e-4 {
            return false;
        }
        border.center_x = x;
        border.center_z = z;
        drop(borders);
        self.save();
        true
    }

    /// Урон и буфер границы. `false` — значение уже такое.
    pub fn set_border_damage(
        &self,
        dim: Dimension,
        per_block: Option<f32>,
        buffer: Option<f32>,
    ) -> bool {
        let mut borders = self.borders.lock().unwrap();
        let border = borders.entry(dim).or_default();
        let mut changed = false;
        if let Some(value) = per_block
            && (border.damage - value).abs() > 1e-6
        {
            border.damage = value;
            changed = true;
        }
        if let Some(value) = buffer
            && (border.buffer - value).abs() > 1e-6
        {
            border.buffer = value;
            changed = true;
        }
        drop(borders);
        if changed {
            self.save();
        }
        changed
    }

    /// Предупреждение границы. `false` — значение уже такое.
    pub fn set_border_warning(
        &self,
        dim: Dimension,
        blocks: Option<i32>,
        time: Option<i32>,
    ) -> bool {
        let mut borders = self.borders.lock().unwrap();
        let border = borders.entry(dim).or_default();
        let mut changed = false;
        if let Some(value) = blocks
            && border.warning_blocks != value
        {
            border.warning_blocks = value;
            changed = true;
        }
        if let Some(value) = time
            && border.warning_time != value
        {
            border.warning_time = value;
            changed = true;
        }
        drop(borders);
        if changed {
            self.save();
        }
        changed
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let borders = self
            .borders
            .lock()
            .unwrap()
            .iter()
            .map(|(dim, border)| {
                (
                    dim.key().to_owned(),
                    SavedBorder {
                        center_x: border.center_x,
                        center_z: border.center_z,
                        size: border.to,
                        damage: border.damage,
                        buffer: border.buffer,
                        warning_blocks: border.warning_blocks,
                        warning_time: border.warning_time,
                    },
                )
            })
            .collect();
        let saved = Saved {
            rules: self.rules.lock().unwrap().clone(),
            world_spawn: None,
            world_spawns: self.world_spawns.lock().unwrap().clone(),
            access: self.whitelist.lock().unwrap().clone(),
            border: None,
            borders,
        };
        match serde_json::to_string_pretty(&saved) {
            Ok(text) => {
                if let Err(e) = crate::write_atomic(path, text.as_bytes()) {
                    tracing::error!("write {}: {e}", path.display());
                }
            }
            Err(e) => tracing::error!("gamerules: {e}"),
        }
    }
}

/// Какой список смотреть в `white-list`/`ban`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessList {
    Whitelist,
    BannedPlayers,
    BannedIps,
}

/// Узлы правил для дерева `/gamerule`: имя и тип значения.
///
/// Тип берётся из умолчания (`Bool` → `brigadier:bool`, `Int` →
/// `brigadier:integer`), поэтому дерево не может разойтись с набором правил.
pub fn rule_specs() -> Vec<(String, chunkwake_protocol::text::Parser)> {
    defaults()
        .into_iter()
        .map(|(name, value)| {
            let parser = match value {
                RuleValue::Bool(_) => chunkwake_protocol::text::Parser::Bool,
                RuleValue::Int(_) => {
                    chunkwake_protocol::text::Parser::Integer(i64::MIN as i32, i32::MAX)
                }
                RuleValue::Text(_) => chunkwake_protocol::text::Parser::String(
                    chunkwake_protocol::text::StringMode::Word,
                ),
            };
            (name, parser)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `WorldBorder.getDistanceToBorder` и урон `LivingEntity.baseTick`:
    /// внутри — положительное расстояние, снаружи — урон
    /// `max(1, floor(-dist * damage))`.
    /// Правило, оставленное в мире, видно в журнале, обычные значения — нет.
    #[test]
    fn huge_random_tick_speed_is_reported() {
        let mut rules = defaults();
        assert_eq!(random_tick_warning(&rules), None);
        rules.insert("random_tick_speed".into(), RuleValue::Int(100));
        assert_eq!(random_tick_warning(&rules), None);
        rules.insert("random_tick_speed".into(), RuleValue::Int(4096));
        assert!(random_tick_warning(&rules).unwrap().contains("1365 times"));
    }

    #[test]
    fn border_distance_and_damage() {
        let mut b = WorldBorder {
            center_x: 0.0,
            center_z: 0.0,
            to: 100.0,
            from: 100.0,
            lerp_ticks: 0,
            ..WorldBorder::default()
        };
        // Половина диаметра 50: центр внутри на 50, кромка — ровно 0.
        assert_eq!(b.distance_to(0, 0.0, 0.0), 50.0);
        assert_eq!(b.distance_to(0, 49.0, 0.0), 1.0);
        assert_eq!(b.distance_to(0, 50.0, 0.0), 0.0);
        // Снаружи расстояние отрицательное.
        assert_eq!(b.distance_to(0, 53.0, 0.0), -3.0);
        assert!(b.is_within(0, 49.0, 0.0, 0.0));
        assert!(!b.is_within(0, 51.0, 0.0, 0.0));
        assert!(b.is_within(0, 51.0, 0.0, 2.0));

        // Внутри безопасной зоны и при нулевом уроне за блок — 0.
        b.buffer = 5.0;
        b.damage = 0.2;
        assert_eq!(b.outside_damage(0, 0.0, 0.0), 0.0);
        b.damage = 0.0;
        assert_eq!(b.outside_damage(0, 80.0, 0.0), 0.0);
        // За кромкой на 8 блоков: distance -8 + buffer 5 = -3,
        // floor(3 * 0.2) = 0 → max(1) = 1. Дальше floor даёт больше единицы.
        b.damage = 0.2;
        assert_eq!(b.outside_damage(0, 58.0, 0.0), 1.0);
        assert_eq!(b.outside_damage(0, 80.0, 0.0), 5.0);
    }

    #[test]
    fn border_clamps_portal_search_position() {
        let b = WorldBorder {
            center_x: 20.0,
            center_z: -20.0,
            from: 10.0,
            to: 10.0,
            ..WorldBorder::default()
        };
        assert_eq!(b.clamp_to_bounds(0, [100.0, 64.8, -100.0]), [24, 64, -25]);
        assert_eq!(b.clamp_to_bounds(0, [17.8, 70.1, -17.2]), [17, 70, -18]);
        assert!(b.contains_block(0, [15, 70, -25]));
        assert!(b.contains_block(0, [24, 70, -16]));
        assert!(!b.contains_block(0, [25, 70, -20]));
        assert!(!b.contains_block(0, [20, 70, -26]));
        assert!(b.contains_box(0, [15, -25], [24, -16]));
        assert!(!b.contains_box(0, [14, -25], [24, -16]));
        assert!(!b.contains_box(0, [15, -25], [25, -16]));
    }

    #[test]
    fn border_clips_entity_movement_but_allows_return_from_outside() {
        let b = WorldBorder {
            center_x: 10.0,
            center_z: -10.0,
            from: 10.0,
            to: 10.0,
            ..WorldBorder::default()
        };
        let inside = [10.0, 64.0, -10.0];
        assert_eq!(
            b.clip_movement(0, inside, [20.0, 65.0, -20.0], 0.6),
            [14.7, 65.0, -14.7]
        );
        assert_eq!(b.clip_movement(0, [17.0, 64.0, -10.0], inside, 0.6), inside);
        assert_eq!(
            b.clip_movement(0, [17.0, 64.0, -10.0], [18.0, 64.0, -10.0], 0.6),
            [18.0, 64.0, -10.0]
        );
        assert_eq!(
            b.clip_movement(0, inside, [11.0, 64.0, -11.0], 0.6),
            [11.0, 64.0, -11.0]
        );
        assert_eq!(
            b.clip_movement(0, inside, [20.0, 64.0, -10.0], 0.25),
            [14.875, 64.0, -10.0]
        );
    }

    #[test]
    fn shrinking_border_releases_entities_left_outside() {
        let b = WorldBorder {
            from: 10.0,
            to: 4.0,
            lerp_start: 0,
            lerp_ticks: 10,
            ..WorldBorder::default()
        };
        let edge = b.clip_movement(5, [0.0, 64.0, 0.0], [9.0, 64.0, 0.0], 0.98);
        assert_eq!(edge, [3.01, 64.0, 0.0]);
        assert_eq!(
            b.clip_movement(10, edge, [0.0, 64.0, 0.0], 0.98),
            [0.0, 64.0, 0.0]
        );
    }

    #[test]
    fn projectile_ray_hits_border_and_can_return_from_outside() {
        let b = WorldBorder {
            from: 4.0,
            to: 4.0,
            ..WorldBorder::default()
        };
        let clipped = b.clip_projectile(0, [0.0, 64.0, 0.0], [3.0, 65.0, 0.0]);
        assert_eq!(clipped, [2.0 - 1e-5_f32 as f64, 65.0, 0.0]);
        assert_eq!(
            b.clip_projectile(0, [3.0, 64.0, 0.0], [0.0, 64.0, 0.0]),
            [0.0, 64.0, 0.0]
        );
    }

    #[test]
    fn rule_specs_match_defaults() {
        let specs = rule_specs();
        assert_eq!(specs.len(), defaults().len());
        let by_name: std::collections::HashMap<_, _> = specs.iter().cloned().collect();
        assert!(matches!(
            by_name["keep_inventory"],
            chunkwake_protocol::text::Parser::Bool
        ));
        assert!(matches!(
            by_name["random_tick_speed"],
            chunkwake_protocol::text::Parser::Integer(..)
        ));
    }

    #[test]
    fn defaults_match_game_version() {
        let vars = ServerVars::ephemeral();
        assert!(vars.flag("advance_time"));
        assert!(!vars.flag("keep_inventory"));
        assert_eq!(vars.number("random_tick_speed"), 3);
        assert_eq!(vars.number("max_entity_cramming"), 24);
        assert_eq!(vars.number("respawn_radius"), 10);
        assert!(!vars.rule("doDaylightCycle").is_some(), "старых имён нет");
        let names = vars.rule_names();
        // Имена и число правил сверены с `reports/commands.json` 26.3.
        // 59 ванильных + `minecart_improvements` (26.3: feature flag, у нас
        // геймрул для включения `NewMinecartBehavior`).
        assert_eq!(names.len(), 60, "{names:?}");
        assert!(names.windows(2).all(|w| w[0] < w[1]), "по алфавиту");
    }

    #[test]
    fn set_rule_keeps_type() {
        let vars = ServerVars::ephemeral();
        let old = vars
            .set_rule("keep_inventory", RuleValue::Bool(true))
            .unwrap();
        assert_eq!(old, RuleValue::Bool(false));
        assert!(vars.flag("keep_inventory"));
        assert!(
            vars.set_rule("nope", RuleValue::Bool(true)).is_none(),
            "незнакомое правило не создаётся"
        );
        assert_eq!(RuleValue::Int(3).parse_like("7"), Some(RuleValue::Int(7)));
        assert_eq!(
            RuleValue::Bool(false).parse_like("yes"),
            None,
            "флаг принимает только true/false"
        );
    }

    #[test]
    fn offline_uuid_matches_java_name_uuid() {
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }

    #[test]
    fn access_lists_add_and_remove() {
        let vars = ServerVars::ephemeral();
        assert!(vars.update_access(AccessList::Whitelist, "Alice", Some(true)));
        assert!(!vars.update_access(AccessList::Whitelist, "Alice", Some(true)));
        assert!(vars.is_allowed(AccessList::Whitelist, "alice"));
        assert!(vars.update_access(AccessList::Whitelist, "Alice", Some(false)));
        assert!(!vars.is_allowed(AccessList::Whitelist, "Alice"));
    }

    #[test]
    fn access_files_reload_into_server_lists() {
        let dir = std::env::temp_dir().join(format!(
            "chunkwake-access-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("whitelist.json"),
            r#"[{"uuid":"00000000-0000-0000-0000-000000000001","name":"Alice"}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("banned-players.json"),
            r#"[{"uuid":"00000000-0000-0000-0000-000000000002","name":"Griefer"},
                {"name":"Old","expires":"2000-01-01 00:00:00 +0000"},
                {"name":"Future","expires":"2999-01-01T00:00:00Z"}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("banned-ips.json"),
            r#"[{"ip":"10.0.0.7"},{"ip":"10.0.0.8","expires":"2000-01-01 00:00:00 +0000"}]"#,
        )
        .unwrap();

        let vars = ServerVars::ephemeral();
        assert!(vars.reload_access(&dir));
        assert!(vars.is_allowed(AccessList::Whitelist, "alice"));
        assert!(vars.is_allowed(AccessList::BannedPlayers, "griefer"));
        assert!(vars.is_allowed(AccessList::BannedPlayers, "future"));
        assert!(!vars.is_allowed(AccessList::BannedPlayers, "old"));
        assert!(vars.is_allowed(AccessList::BannedIps, "10.0.0.7"));
        assert!(!vars.is_allowed(AccessList::BannedIps, "10.0.0.8"));
        // Отсутствующий файл не очищает уже загруженный список.
        std::fs::remove_file(dir.join("whitelist.json")).unwrap();
        assert!(vars.reload_access(&dir));
        assert!(vars.is_allowed(AccessList::Whitelist, "Alice"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn access_commands_write_canonical_files() {
        let root = std::env::temp_dir().join(format!(
            "chunkwake-access-write-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let world = root.join("world");
        std::fs::create_dir_all(&world).unwrap();
        let vars = ServerVars::load(&world);
        let alice = Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        vars.ensure_known_uuid("Alice", alice);

        assert!(vars.update_access(AccessList::Whitelist, "Alice", Some(true)));
        assert!(vars.update_access_reason(
            AccessList::BannedPlayers,
            "Griefer",
            Some(true),
            Some("griefing")
        ));
        assert!(vars.update_access(AccessList::BannedIps, "10.0.0.7", Some(true)));

        let read = |name: &str| {
            let text = std::fs::read_to_string(root.join(name)).unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()
        };
        let whitelist = read("whitelist.json");
        assert_eq!(whitelist[0]["uuid"], alice.to_string());
        assert_eq!(whitelist[0]["name"], "Alice");

        let banned = read("banned-players.json");
        assert_eq!(banned[0]["name"], "Griefer");
        assert_eq!(banned[0]["uuid"], offline_uuid("Griefer").to_string());
        assert_eq!(banned[0]["expires"], "forever");
        assert_eq!(banned[0]["reason"], "griefing");
        assert_eq!(banned[0]["source"], "Server");

        let ips = read("banned-ips.json");
        assert_eq!(ips[0]["ip"], "10.0.0.7");
        assert_eq!(ips[0]["expires"], "forever");

        // `/pardon` убирает запись, но остальные файлы не трогает.
        assert!(vars.update_access(AccessList::BannedPlayers, "Griefer", Some(false)));
        let banned = read("banned-players.json");
        assert_eq!(banned.as_array().unwrap().len(), 0);
        assert_eq!(read("whitelist.json")[0]["name"], "Alice");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn weather_clears_after_countdown() {
        let vars = ServerVars::ephemeral();
        vars.set_weather(Weather {
            rain: true,
            thunder: false,
            ticks: 2,
            ..Default::default()
        });
        vars.tick_weather();
        assert!(vars.weather().rain);
        assert!(!vars.weather().thunder);
        vars.tick_weather();
        assert!(!vars.weather().rain);
        assert!(!vars.weather().thunder, "после дождя не начинается гроза");
        assert!(vars.weather().ticks > 0);
        vars.set_weather(Weather {
            rain: false,
            thunder: false,
            ticks: 1,
            ..Default::default()
        });
        vars.tick_weather();
        assert!(!vars.weather().rain);
        assert!(vars.weather().rain_ticks == 0);
    }

    #[test]
    fn thunder_does_not_start_in_clear_weather() {
        let vars = ServerVars::ephemeral();
        vars.set_weather(Weather {
            rain: false,
            thunder: false,
            rain_ticks: 10,
            thunder_ticks: 1,
            ..Default::default()
        });
        vars.tick_weather();
        let weather = vars.weather();
        assert!(!weather.rain);
        assert!(!weather.thunder);
        assert!(weather.thunder_ticks > 1);
    }

    #[test]
    fn rain_and_thunder_have_independent_timers() {
        let vars = ServerVars::ephemeral();
        vars.set_weather(Weather {
            rain_ticks: 1,
            thunder_ticks: 2,
            ..Default::default()
        });
        let first = vars.tick_weather().unwrap();
        assert!(first.rain);
        assert!(!first.thunder);
        let second = vars.tick_weather().unwrap();
        assert!(second.rain);
        assert!(second.thunder);
    }

    #[test]
    fn known_ip_is_canonical_and_case_insensitive() {
        let vars = ServerVars::ephemeral();
        vars.ensure_known_ip("Steve", "::ffff:127.0.0.1".parse().unwrap());
        assert_eq!(
            vars.known_ip("steve"),
            Some("127.0.0.1".parse::<IpAddr>().unwrap())
        );
        assert_eq!(
            canonical_ip("::1".parse().unwrap()),
            "::1".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn names_with_ip_is_canonical_and_case_insensitive() {
        let vars = ServerVars::ephemeral();
        vars.ensure_known_ip("Steve", "::ffff:203.0.113.7".parse().unwrap());
        vars.ensure_known_ip("Alex", "203.0.113.7".parse().unwrap());
        assert_eq!(
            vars.names_with_ip("203.0.113.7".parse().unwrap()),
            vec!["alex", "steve"]
        );
    }

    #[test]
    fn known_ips_are_bounded() {
        let vars = ServerVars::ephemeral();
        for i in 0..=4096 {
            vars.ensure_known_ip(&format!("n{i:04}"), "203.0.113.7".parse().unwrap());
        }
        assert_eq!(vars.known_ip("n0000"), None, "первая запись вытеснена");
        assert!(vars.known_ip("n4096").is_some());
    }

    #[test]
    fn round_trip_through_file() {
        let dir = std::env::temp_dir().join(format!("chunkwake-vars-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        {
            let vars = ServerVars::load(&dir);
            vars.set_rule("keep_inventory", RuleValue::Bool(true));
            vars.set_world_spawn(Dimension::Overworld.key(), [1.0, 2.0, 3.0]);
            vars.set_world_spawn(Dimension::Nether.key(), [4.0, 5.0, 6.0]);
            vars.update_access(AccessList::BannedPlayers, "Griefer", Some(true));
        }
        let vars = ServerVars::load(&dir);
        assert!(vars.flag("keep_inventory"));
        assert_eq!(
            vars.world_spawn(Dimension::Overworld.key()),
            Some([1.0, 2.0, 3.0])
        );
        assert_eq!(
            vars.world_spawn(Dimension::Nether.key()),
            Some([4.0, 5.0, 6.0])
        );
        assert_eq!(vars.world_spawn(Dimension::End.key()), None);
        assert!(vars.is_allowed(AccessList::BannedPlayers, "Griefer"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn borders_are_independent_and_legacy_border_loads_into_overworld() {
        let dir = std::env::temp_dir().join(format!(
            "chunkwake-borders-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("gamerules.json"), r#"{"border":{"size":100}}"#).unwrap();

        let vars = ServerVars::load(&dir);
        assert_eq!(vars.border(Dimension::Overworld).to, 100.0);
        assert_eq!(vars.border(Dimension::Nether).to, BORDER_MAX_SIZE);
        assert_eq!(vars.border(Dimension::End).to, BORDER_MAX_SIZE);
        assert_eq!(
            vars.resize_border(Dimension::Nether, 80.0, 0, 0, false),
            BorderResize::Immediate(80.0)
        );
        assert_eq!(
            vars.resize_border(Dimension::End, 60.0, 0, 0, false),
            BorderResize::Immediate(60.0)
        );
        assert!(vars.set_border_center(Dimension::End, 12.0, -8.0));
        assert!(vars.set_border_warning(Dimension::End, Some(9), None));

        let reloaded = ServerVars::load(&dir);
        assert_eq!(reloaded.border(Dimension::Overworld).to, 100.0);
        assert_eq!(reloaded.border(Dimension::Nether).to, 80.0);
        assert_eq!(reloaded.border(Dimension::End).center_x, 12.0);
        assert_eq!(reloaded.border(Dimension::End).warning_blocks, 9);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn border_for_dynamic_dimension_without_saved_entry_gets_default() {
        let vars = ServerVars::ephemeral();
        let dim = Dimension::Custom(7);
        assert_eq!(vars.border(dim).to, BORDER_MAX_SIZE);
        assert_eq!(
            vars.resize_border(dim, 128.0, 0, 0, false),
            BorderResize::Immediate(128.0)
        );
        assert_eq!(vars.border(dim).to, 128.0);
    }

    #[test]
    fn pvp_property_seeds_only_when_the_file_has_no_key() {
        let dir = std::env::temp_dir().join(format!(
            "chunkwake-pvp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let vars = ServerVars::load(&dir);
        vars.seed_pvp(false);
        assert!(!vars.flag("pvp"));
        vars.set_rule("keep_inventory", RuleValue::Bool(true));
        let vars = ServerVars::load(&dir);
        vars.seed_pvp(true);
        assert!(
            !vars.flag("pvp"),
            "сохранённое правило важнее server.properties"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
