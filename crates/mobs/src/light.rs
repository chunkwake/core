//! Свет: горение на солнце, темнота для появления.

use super::*;

// --- Свет, солнце и исчезновение -------------------------------------------

/// Ключевые кадры `gameplay/sky_light_level` в `timeline/day.json`: множитель
/// к 15, линейно между кадрами, по кругу с периодом 24000.
pub(super) const SKY_LIGHT_KEYFRAMES: [(f32, f32); 4] = [
    (133.0, 1.0),
    (11867.0, 1.0),
    (13670.0, 0.26666668),
    (22330.0, 0.26666668),
];

/// `KeyframeTrack` с линейным переходом: значение в тике `t` периода 24000.
pub(super) fn sky_light_factor(t: f32) -> f32 {
    let n = SKY_LIGHT_KEYFRAMES.len();
    // Последний кадр, не позже `t`; до первого — последний прошлого периода.
    let i = SKY_LIGHT_KEYFRAMES
        .iter()
        .rposition(|k| k.0 <= t)
        .unwrap_or(n - 1);
    let (t0, v0) = SKY_LIGHT_KEYFRAMES[i];
    let (t1, v1) = SKY_LIGHT_KEYFRAMES[(i + 1) % n];
    let span = (t1 - t0).rem_euclid(24000.0);
    let x = (t - t0).rem_euclid(24000.0) / span;
    v0 + (v1 - v0) * x
}

/// Затемнение неба (`Level.updateSkyBrightness`): `(int)(15 − SKY_LIGHT_LEVEL)`.
/// Уровень — 15, умноженное на таймлайн дня, затем слои погоды
/// (`WeatherAttributes`): дождь без грозы тянет к 4 с долей 0.3125, гроза — с
/// долей 0.52734375. `day` — время суток, дождь и гроза — 0..1.
/// `DifficultyInstance.calculateDifficulty` без inhabitedTime (0) и с
/// нулевой лунной поправкой: `id × (0.75 + 0.25 × g)`, где `g` растёт от
/// 72000 до 1440000 тиков мира (`world_time` — `getGameTime`); у Easy
/// локальная часть ×0.5 (здесь 0).
pub fn phantom_effective_difficulty(id: u8, world_time: i64) -> f32 {
    if id == 0 {
        return 0.0;
    }
    let global = ((world_time as f32 - 72_000.0) / 1_440_000.0).clamp(0.0, 1.0);
    let factor = 0.75 + global * 0.25;
    f32::from(id) * factor
}

/// `NaturalSpawner.isValidEmptySpawnBlock` для фантома: не полный блок, не
/// источник сигнала, без жидкости, не в `#prevent_mob_spawning_inside` и не
/// опасный блок (`isBlockDangerous` для не-огнестойкого моба).
pub fn phantom_spawn_cell_ok(
    name: &str,
    full_shape: bool,
    fluid: bool,
    signal_source: bool,
    prevent_mob_spawning_inside: bool,
) -> bool {
    !full_shape
        && !fluid
        && !signal_source
        && !prevent_mob_spawning_inside
        && !spawn_cell_forbidden(name)
}

pub fn sky_darken(day: f32, rain: f32, thunder: f32) -> i32 {
    let mut level = 15.0 * sky_light_factor(day.rem_euclid(24000.0));
    let lerp = |a: f32, from: f32, to: f32| from + a * (to - from);
    let rain_only = rain - thunder;
    if rain_only > 0.0 {
        level = lerp(rain_only, level, lerp(0.3125, level, 4.0));
    }
    if thunder > 0.0 {
        level = lerp(thunder, level, lerp(0.52734375, level, 4.0));
    }
    (15.0 - level) as i32
}

/// `getMaxLocalRawBrightness`: блочный свет или небесный минус затемнение.
pub fn raw_brightness(sky: u8, block: u8, darken: i32) -> u8 {
    block.max((i32::from(sky) - darken).clamp(0, 15) as u8)
}

/// `LightTexture.getBrightness` при `ambient_light` 0: `f / (4 − 3f)`, `f = уровень / 15`.
pub fn brightness(level: u8) -> f32 {
    let f = f32::from(level.min(15)) / 15.0;
    f / (4.0 - 3.0 * f)
}

/// `Mob.isSunBurnTick`: светло снаружи (`skyDarken < 4`), яркость у глаз
/// больше 0.5, бросок `nextFloat × 30 < (яркость − 0.4) × 2`, не мокрый и
/// видит небо. `raw` — сырая яркость у глаз, `r` — `nextFloat`.
pub fn sun_burn_tick(raw: u8, darken: i32, sees_sky: bool, wet: bool, r: f64) -> bool {
    if darken >= 4 || wet || !sees_sky {
        return false;
    }
    let br = brightness(raw);
    br > 0.5 && (r as f32) * 30.0 < (br - 0.4) * 2.0
}

/// Световые правила спавна монстров измерения (`DimensionType`):
/// предел блочного света и диапазон `monster_spawn_light_level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonsterLight {
    pub block_limit: u8,
    pub level: (u8, u8),
}

#[chunkwake_units::own_unit]
impl MonsterLight {
    /// Оверворлд и Край: блочный свет 0, уровень `uniform(0, 7)`.
    pub const OVERWORLD: Self = Self {
        block_limit: 0,
        level: (0, 7),
    };
    /// Ад: блочный свет до 15 не мешает, уровень 7.
    pub const NETHER: Self = Self {
        block_limit: 15,
        level: (7, 7),
    };
}

/// `Monster.isDarkEnoughToSpawn`: небесный свет больше `nextInt(32)` — нет;
/// блочный выше предела — нет; иначе сырая яркость (в грозу затемнение 10)
/// не выше случайного уровня из диапазона.
pub fn dark_enough(
    sky: u8,
    block: u8,
    darken: i32,
    thundering: bool,
    rules: MonsterLight,
    rand: &mut dyn FnMut() -> f64,
) -> bool {
    let roll = (rand() * 32.0).floor() as i32;
    if i32::from(sky) > roll {
        return false;
    }
    if rules.block_limit < 15 && block > rules.block_limit {
        return false;
    }
    let raw = raw_brightness(sky, block, if thundering { 10 } else { darken });
    let (lo, hi) = rules.level;
    let sample = lo + ((rand() * f64::from(hi - lo + 1)).floor() as u8).min(hi - lo);
    raw <= sample
}

/// `Animal.isBrightEnoughToSpawn`: `getRawBrightness(pos, 0) > 8`.
pub fn bright_enough(sky: u8, block: u8) -> bool {
    raw_brightness(sky, block, 0) > 8
}
