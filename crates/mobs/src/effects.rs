//! ID эффектов, которые нужны движению.

use super::*;

/// Имена эффектов по ID: ими проверяется иммунитет ([`Species::shrugs_off`]).
static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// Реестр `mob_effect`: задаётся один раз при загрузке данных.
pub fn set_effect_names<'a>(effects: impl Iterator<Item = (&'a str, i32)>) {
    let mut names = Vec::new();
    for (name, id) in effects {
        let id = id.max(0) as usize;
        if names.len() <= id {
            names.resize(id + 1, String::new());
        }
        names[id] = name.to_owned();
    }
    let _ = NAMES.set(names);
}

pub(super) fn immune(species: Species, effect: i32) -> bool {
    NAMES
        .get()
        .and_then(|names| names.get(usize::try_from(effect).ok()?))
        .is_some_and(|name| species.shrugs_off(name))
}

pub(super) static SPEED_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub(super) static RESISTANCE_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub(super) static SLOWNESS_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

/// Id `resistance`: сопротивление мобов урону.
pub fn set_resistance_effect(id: Option<i32>) {
    RESISTANCE_EFFECT.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// Ids `speed`/`slowness` для `ChargeAttack.dealKnockBack`.
pub fn set_movement_effects(speed: Option<i32>, slowness: Option<i32>) {
    SPEED_EFFECT.store(speed.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
    SLOWNESS_EFFECT.store(slowness.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

pub fn effect_amplifier(m: &Mob, id: i32) -> Option<u8> {
    m.effects.iter().find(|e| e.id == id).map(|e| e.amplifier)
}

pub fn speed_effect_id() -> i32 {
    SPEED_EFFECT.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn slowness_effect_id() -> i32 {
    SLOWNESS_EFFECT.load(std::sync::atomic::Ordering::Relaxed)
}
