//! ID эффектов, которые нужны движению.

use super::*;

/// `AbstractNautilus.canBeAffected` → `MobEffects.POISON`: эффект задаётся при
/// загрузке реестра, чтобы не сравнивать имя при каждом `add_effect`.
pub(super) static POISON_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub(super) static SPEED_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub(super) static RESISTANCE_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub(super) static SLOWNESS_EFFECT: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub fn set_poison_effect(id: Option<i32>) {
    POISON_EFFECT.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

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
