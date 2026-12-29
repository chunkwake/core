//! Мировые часы 26.3: `ServerClockManager`, метки времени и таймлайны.
//!
//! Часов двое: `minecraft:overworld` и `minecraft:the_end` (у Нижнего мира
//! часов по умолчанию нет). Счёт верхних часов лежит в `PlayPlan::day_time`,
//! чтобы читатели времени не брали замок; остальное состояние — под замком
//! [`PlayPlan::clocks`]. Сохраняются в `data/minecraft/world_clocks.dat`.

use super::*;
use chunkwake_world::nbt::{Compound, Tag};

/// Часы по сетевому id реестра `minecraft:world_clock` (записи по алфавиту
/// ванильного набора: верхний мир, затем Энд).
pub(crate) const CLOCKS: [&str; 2] = ["minecraft:overworld", "minecraft:the_end"];
pub(crate) const OVERWORLD: usize = 0;
pub(crate) const THE_END: usize = 1;

/// `ServerClockManager.ClockState`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClockState {
    pub(crate) total_ticks: i64,
    pub(crate) partial_tick: f32,
    pub(crate) rate: f32,
    pub(crate) paused: bool,
}

impl Default for ClockState {
    fn default() -> Self {
        Self {
            total_ticks: 0,
            partial_tick: 0.0,
            rate: 1.0,
            paused: false,
        }
    }
}

/// Метка времени из `timeline/day.json` (период 24000).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TimeMarker {
    pub(crate) name: &'static str,
    ticks: i64,
    period: i64,
}

const fn marker(name: &'static str, ticks: i64) -> TimeMarker {
    TimeMarker {
        name,
        ticks,
        period: 24_000,
    }
}

/// Все метки принадлежат часам верхнего мира.
const MARKERS: [TimeMarker; 6] = [
    marker("minecraft:day", 1_000),
    marker("minecraft:noon", 6_000),
    marker("minecraft:night", 13_000),
    marker("minecraft:midnight", 18_000),
    marker("minecraft:roll_village_siege", 18_000),
    marker("minecraft:wake_up_from_sleep", 0),
];

/// Метки часов для подсказок (`commandTimeMarkersForClock`).
pub(crate) fn marker_names(clock: usize) -> Vec<&'static str> {
    let shown = MARKERS.iter().filter(|_| clock == OVERWORLD);
    shown.map(|marker| marker.name).collect()
}

/// Таймлайны часов.
pub(crate) fn timeline_names(clock: usize) -> Vec<&'static str> {
    let shown = TIMELINES.iter().filter(|_| clock == OVERWORLD);
    shown.map(|(name, _)| *name).collect()
}

pub(crate) fn time_marker(clock: usize, name: &str) -> Option<TimeMarker> {
    (clock == OVERWORLD)
        .then(|| MARKERS.iter().find(|m| m.name == name).copied())
        .flatten()
}

impl TimeMarker {
    pub(crate) fn occurs_at(&self, total: i64) -> bool {
        total.rem_euclid(self.period) == self.ticks
    }

    /// Следующее наступление метки строго после `total`.
    pub(crate) fn resolve(&self, total: i64) -> i64 {
        let mut ahead = self.ticks - total.rem_euclid(self.period);
        if ahead <= 0 {
            ahead += self.period;
        }
        total.saturating_add(ahead)
    }
}

/// Таймлайны ванильного набора: имя и период. Все идут по часам верхнего мира.
const TIMELINES: [(&str, Option<i64>); 4] = [
    ("minecraft:day", Some(24_000)),
    ("minecraft:early_game", None),
    ("minecraft:moon", Some(192_000)),
    ("minecraft:villager_schedule", Some(24_000)),
];

/// Период таймлайна; внешний `None` — таймлайна нет.
pub(crate) fn timeline_period(name: &str) -> Option<Option<i64>> {
    TIMELINES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, period)| *period)
}

impl ClockState {
    /// `ServerClockManager.tick` одних часов: дробная скорость копится.
    pub(crate) fn tick(&mut self) {
        if self.paused {
            return;
        }
        self.partial_tick += self.rate;
        let whole = self.partial_tick.floor();
        self.partial_tick -= whole;
        self.total_ticks = self.total_ticks.wrapping_add(whole as i64);
    }

    /// `ClockNetworkState`: остановленные часы шлются со скоростью 0.
    pub(crate) fn network(&self, advance: bool) -> (i64, f32, f32) {
        let rate = if self.paused || !advance {
            0.0
        } else {
            self.rate
        };
        (self.total_ticks, self.partial_tick, rate)
    }

    pub(crate) fn set_total(&mut self, ticks: i64) {
        self.total_ticks = ticks;
        self.partial_tick = 0.0;
    }

    fn to_nbt(self) -> Tag {
        let mut map = Compound::new();
        map.insert("total_ticks".into(), Tag::Long(self.total_ticks));
        map.insert("partial_tick".into(), Tag::Float(self.partial_tick));
        map.insert("rate".into(), Tag::Float(self.rate));
        map.insert("paused".into(), Tag::Byte(i8::from(self.paused)));
        Tag::Compound(map)
    }

    fn from_nbt(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let default = Self::default();
        let float = |key: &str, fallback: f32| match map.get(key) {
            Some(Tag::Float(v)) if v.is_finite() => *v,
            _ => fallback,
        };
        Some(Self {
            total_ticks: match map.get("total_ticks") {
                Some(Tag::Long(v)) => *v,
                _ => default.total_ticks,
            },
            partial_tick: float("partial_tick", default.partial_tick),
            rate: float("rate", default.rate),
            paused: matches!(map.get("paused"), Some(Tag::Byte(v)) if *v != 0),
        })
    }
}

/// Корень `world_clocks.dat` (`SavedData`).
fn clocks_nbt(states: &[ClockState; 2], data_version: i32) -> Compound {
    let data: Compound = CLOCKS
        .iter()
        .zip(states)
        .map(|(name, state)| ((*name).to_owned(), state.to_nbt()))
        .collect();
    let mut root = Compound::new();
    root.insert("data".into(), Tag::Compound(data));
    root.insert("DataVersion".into(), Tag::Int(data_version));
    root
}

fn parse_clocks(root: &Compound) -> [ClockState; 2] {
    let mut states = [ClockState::default(); 2];
    if let Some(Tag::Compound(data)) = root.get("data") {
        for (name, state) in CLOCKS.iter().zip(&mut states) {
            if let Some(saved) = data.get(*name).and_then(ClockState::from_nbt) {
                *state = saved;
            }
        }
    }
    states
}

#[own_unit]
impl PlayPlan {
    /// Состояние часов. Счёт верхних берётся из `day_time`.
    fn clock_locked(&self, states: &[ClockState; 2], clock: usize) -> ClockState {
        let mut state = states[clock];
        if clock == OVERWORLD {
            state.total_ticks = self.day_time.load(Ordering::Relaxed);
        }
        state
    }

    fn store_locked(&self, states: &mut [ClockState; 2], clock: usize, state: ClockState) {
        states[clock] = state;
        if clock == OVERWORLD {
            self.day_time.store(state.total_ticks, Ordering::Relaxed);
        }
    }

    pub(crate) fn clock(&self, clock: usize) -> ClockState {
        let states = self.clocks.lock().unwrap();
        self.clock_locked(&states, clock)
    }

    /// `ServerClockManager.modifyClock`: изменить и разослать эти часы.
    /// `Err` из замыкания оставляет всё как было.
    pub(crate) fn modify_clock<T, E>(
        &self,
        clock: usize,
        change: impl FnOnce(&mut ClockState) -> Result<T, E>,
    ) -> Result<T, E> {
        let out = {
            let mut states = self.clocks.lock().unwrap();
            let mut state = self.clock_locked(&states, clock);
            let out = change(&mut state)?;
            self.store_locked(&mut states, clock, state);
            out
        };
        self.broadcast_clocks(&[clock]);
        Ok(out)
    }

    /// Тик часов под правилом `advance_time`.
    pub(super) fn tick_clocks(&self) {
        let mut states = self.clocks.lock().unwrap();
        for clock in [OVERWORLD, THE_END] {
            let mut state = self.clock_locked(&states, clock);
            state.tick();
            self.store_locked(&mut states, clock, state);
        }
    }

    /// Пакет `set_time` с перечисленными часами; `own` — своё время игрока
    /// (`setPlayerTime`) поверх часов верхнего мира.
    pub(super) fn clock_packet(&self, clocks: &[usize], own: Option<(i64, bool)>) -> Vec<u8> {
        let advance = self.vars.flag("advance_time");
        let updates: Vec<(i32, i64, f32, f32)> = clocks
            .iter()
            .map(|&clock| {
                let (mut total, partial, mut rate) = self.clock(clock).network(advance);
                if clock == OVERWORLD && own.is_some() {
                    total = super::player_prefs::player_time(total, own);
                    // Замороженное своё время не идёт.
                    if own.is_some_and(|(_, relative)| !relative) {
                        rate = 0.0;
                    }
                }
                (clock as i32, total, partial, rate)
            })
            .collect();
        play::set_time(
            self.ids.set_time,
            self.game_time.load(Ordering::Relaxed),
            &updates,
        )
    }

    /// Изменившиеся часы — всем, со своим временем там, где оно задано.
    fn broadcast_clocks(&self, clocks: &[usize]) {
        self.send_with_prefs(self.clock_packet(clocks, None), Self::has_own_time, |p| {
            Some(self.clock_packet(clocks, Self::own_time(p)))
        });
    }

    /// Раз в секунду: только игровое время, часы клиент ведёт сам
    /// (`MinecraftServer.forceGameTimeSynchronization`).
    pub(super) fn sync_game_time(&self) {
        self.hub.send(None, self.clock_packet(&[], None));
    }

    /// Полная сверка всех часов.
    pub(super) fn broadcast_time(&self) {
        self.broadcast_clocks(&[OVERWORLD, THE_END]);
    }

    /// Прочитать `data/minecraft/world_clocks.dat`.
    pub(super) fn load_clocks(&self, world_dir: &std::path::Path) {
        let path = clocks_path(world_dir);
        match chunkwake_world::nbt::read_gzip_file(&path) {
            Ok(Some(root)) => {
                let loaded = parse_clocks(&root);
                let mut states = self.clocks.lock().unwrap();
                for (clock, state) in loaded.into_iter().enumerate() {
                    self.store_locked(&mut states, clock, state);
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!("world clocks {}: {error}", path.display()),
        }
    }

    /// Записать часы вместе с остальными данными мира.
    pub fn save_clocks(&self, data_version: i32) -> Result<(), String> {
        let Some(dir) = self.world_dir.as_deref() else {
            return Ok(());
        };
        let states = [self.clock(OVERWORLD), self.clock(THE_END)];
        let path = clocks_path(dir);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        chunkwake_world::nbt::write_gzip_file(&path, &clocks_nbt(&states, data_version))
    }
}

fn clocks_path(world_dir: &std::path::Path) -> std::path::PathBuf {
    world_dir
        .join("data")
        .join("minecraft")
        .join("world_clocks.dat")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_rate_accumulates_and_pause_stops() {
        let mut clock = ClockState {
            rate: 0.25,
            ..ClockState::default()
        };
        for _ in 0..7 {
            clock.tick();
        }
        assert_eq!((clock.total_ticks, clock.partial_tick), (1, 0.75));
        clock.paused = true;
        clock.tick();
        assert_eq!(clock.total_ticks, 1);
        assert_eq!(clock.network(true).2, 0.0);
        clock.paused = false;
        assert_eq!(clock.network(true).2, 0.25);
        assert_eq!(clock.network(false).2, 0.0);
        clock.rate = 2.5;
        clock.partial_tick = 0.0;
        clock.tick();
        clock.tick();
        assert_eq!(clock.total_ticks, 6);
    }

    #[test]
    fn markers_resolve_to_the_next_occurrence() {
        let day = time_marker(OVERWORLD, "minecraft:day").unwrap();
        assert_eq!(day.resolve(0), 1_000);
        assert_eq!(day.resolve(1_000), 25_000);
        assert_eq!(day.resolve(30_000), 49_000);
        assert!(day.occurs_at(49_000));
        let wake = time_marker(OVERWORLD, "minecraft:wake_up_from_sleep").unwrap();
        assert_eq!(wake.resolve(13_000), 24_000);
        assert!(time_marker(THE_END, "minecraft:day").is_none());
    }

    #[test]
    fn saved_data_roundtrip() {
        let states = [
            ClockState {
                total_ticks: 50_000,
                partial_tick: 0.5,
                rate: 3.0,
                paused: true,
            },
            ClockState::default(),
        ];
        assert_eq!(parse_clocks(&clocks_nbt(&states, 1)), states);
        assert_eq!(parse_clocks(&Compound::new()), [ClockState::default(); 2]);
    }
}
