//! Медный голем: окисление и переноска.

use super::*;

/// `WeatheringCopper.WeatherState`: стадии окисления медного голема.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeatherState {
    #[default]
    Unaffected,
    Exposed,
    Weathered,
    Oxidized,
}

#[chunkwake_units::own_unit]
impl WeatherState {
    pub fn name(self) -> &'static str {
        match self {
            WeatherState::Unaffected => "unaffected",
            WeatherState::Exposed => "exposed",
            WeatherState::Weathered => "weathered",
            WeatherState::Oxidized => "oxidized",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "unaffected" => WeatherState::Unaffected,
            "exposed" => WeatherState::Exposed,
            "weathered" => WeatherState::Weathered,
            "oxidized" => WeatherState::Oxidized,
            _ => return None,
        })
    }

    /// `WeatheringCopper.WeatherState` id для `set_entity_data`.
    pub fn id(self) -> i32 {
        match self {
            WeatherState::Unaffected => 0,
            WeatherState::Exposed => 1,
            WeatherState::Weathered => 2,
            WeatherState::Oxidized => 3,
        }
    }

    pub fn next(self) -> Self {
        match self {
            WeatherState::Unaffected => WeatherState::Exposed,
            WeatherState::Exposed => WeatherState::Weathered,
            WeatherState::Weathered | WeatherState::Oxidized => WeatherState::Oxidized,
        }
    }

    /// `WeatheringCopper.WeatherState.previous`: молния откатывает стадию.
    pub fn previous(self) -> Self {
        match self {
            WeatherState::Unaffected => WeatherState::Unaffected,
            WeatherState::Exposed => WeatherState::Unaffected,
            WeatherState::Weathered => WeatherState::Exposed,
            WeatherState::Oxidized => WeatherState::Weathered,
        }
    }
}

/// `CopperGolemState`: задача голема в `DATA_COPPER_GOLEM_STATE` (17).
pub const GOLEM_STATE_IDLE: u8 = 0;

pub const GOLEM_STATE_GETTING_ITEM: u8 = 1;

pub const GOLEM_STATE_GETTING_NO_ITEM: u8 = 2;

pub const GOLEM_STATE_DROPPING_ITEM: u8 = 3;

pub const GOLEM_STATE_DROPPING_NO_ITEM: u8 = 4;

/// `TransportItemsBetweenContainers.TransportItemState`.
pub const TRANSPORT_TRAVELLING: u8 = 0;

pub const TRANSPORT_QUEUING: u8 = 1;

pub const TRANSPORT_INTERACTING: u8 = 2;

/// `TransportItemsBetweenContainers.ContainerInteractionState` (0 — нет).
pub const TRANSPORT_INTERACT_NONE: u8 = 0;

pub const TRANSPORT_INTERACT_PICKUP_ITEM: u8 = 1;

pub const TRANSPORT_INTERACT_PICKUP_NO_ITEM: u8 = 2;

pub const TRANSPORT_INTERACT_PLACE_ITEM: u8 = 3;

pub const TRANSPORT_INTERACT_PLACE_NO_ITEM: u8 = 4;

/// `TransportItemsBetweenContainers.TransportItemTarget`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportTarget {
    pub pos: [i32; 3],
    /// Снимок состояния блока (`BlockState`) на момент выбора цели.
    pub state: u32,
}

/// Отложенные операции транспорта: выполняются вне `with_world`, где
/// разрешена запись в контейнеры и блок-сущности.
#[derive(Clone, Debug, PartialEq)]
pub enum TransportOp {
    Open {
        uuid: u128,
        pos: [i32; 3],
    },
    Close {
        uuid: u128,
        pos: [i32; 3],
    },
    Save {
        pos: [i32; 3],
        slots: Vec<Option<Stack>>,
    },
    Sound {
        sound: &'static str,
        pos: [f64; 3],
    },
}

/// Тик моба (`LivingEntity.tick` → `aiStep`). Возвращает `true`, когда моб исчез.
/// `CopperGolem.updateWeathering`: смена стадии раз в 504000..=552000 тиков;
/// `-2` — воск (стоит), `-1` — пересчитать таймер заново.
pub fn copper_golem_weathering(m: &mut Mob) {
    if m.species != Species::CopperGolem {
        return;
    }
    m.ticks = m.ticks.saturating_add(1);
    let delta = || 504_000 + (rand::random::<u32>() % 48_001) as i64;
    match m.next_weather_age {
        -2 => {}
        -1 => m.next_weather_age = m.ticks as i64 + delta(),
        next if m.ticks as i64 >= next && m.weather_state != WeatherState::Oxidized => {
            m.weather_state = m.weather_state.next();
            m.next_weather_age = if m.weather_state == WeatherState::Oxidized {
                0
            } else {
                next + delta()
            };
        }
        _ => {}
    }
    // `CopperGolem`: полностью окисленный и не вощёный голем с шансом
    // 0.58 % за тик превращается в статую (случайная поза).
    if m.weather_state == WeatherState::Oxidized
        && m.next_weather_age != -2
        && rand::random::<f32>() < 0.0058
    {
        m.statue = true;
    }
}
