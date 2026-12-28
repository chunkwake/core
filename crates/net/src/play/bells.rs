//! `BellBlockEntity`: колокол, рядом с которым рейдеры, гудит и через две
//! секунды подсвечивает их (`BellResonateEvent`, `BellRevealRaiderEvent`).

use super::entity_events::mob_token;
use super::*;
use crate::mobs::Species;

/// Колокол качается столько тиков.
const SHAKE: u32 = 50;
/// Гудеть начинает на этом тике качания.
const RESONATE_AT: u32 = 5;
/// `MAX_RESONATION_TICKS`.
const RESONATION: u32 = 40;
/// Гудит, если рейдер ближе этого; светятся все ближе `GLOW_RANGE`.
const HEAR_RANGE: f64 = 32.0;
const GLOW_RANGE: f64 = 48.0;
/// `glow`: эффект свечения на 60 тиков.
const GLOW_TICKS: i32 = 60;

/// Качающийся колокол.
pub(super) struct Bell {
    pos: [i32; 3],
    ticks: u32,
    resonation: u32,
    resonating: bool,
    shaking: bool,
    /// Ударили только что: жители услышат в ближайший тик. Сразу нельзя —
    /// колокол звонит и от сигнала, который подал сам житель.
    struck: bool,
}

/// Что сделал колокол за тик.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Toll {
    Nothing,
    Hum,
    Reveal,
}

#[own_unit]
impl Bell {
    pub(super) fn new(pos: [i32; 3]) -> Self {
        Bell {
            pos,
            ticks: 0,
            resonation: 0,
            resonating: false,
            shaking: true,
            struck: true,
        }
    }

    /// `BellBlockEntity.triggerEvent`: новый удар.
    fn strike(&mut self) {
        self.ticks = 0;
        self.resonation = 0;
        self.shaking = true;
        self.struck = true;
    }

    /// `BellBlockEntity.tick`; `raiders` — есть ли рейдер ближе 32 блоков.
    pub(super) fn tick(&mut self, raiders: impl FnOnce() -> bool) -> Toll {
        if self.shaking {
            self.ticks += 1;
        }
        if self.ticks >= SHAKE {
            self.shaking = false;
            self.ticks = 0;
        }
        let mut toll = Toll::Nothing;
        if self.ticks >= RESONATE_AT && self.resonation == 0 && raiders() {
            self.resonating = true;
            toll = Toll::Hum;
        }
        if self.resonating {
            if self.resonation < RESONATION {
                self.resonation += 1;
            } else {
                self.resonating = false;
                return Toll::Reveal;
            }
        }
        toll
    }

    fn idle(&self) -> bool {
        !self.shaking && !self.resonating
    }
}

/// Ноги в `range` блоках от середины блока (`closerToCenterThan`).
fn within(bell: [i32; 3], feet: [f64; 3], range: f64) -> bool {
    (0..3)
        .map(|i| (f64::from(bell[i]) + 0.5 - feet[i]).powi(2))
        .sum::<f64>()
        < range * range
}

#[own_unit]
impl PlayPlan {
    /// Колокол ударили (игрок или житель).
    pub(super) fn start_bell(&self, pos: [i32; 3]) {
        let mut bells = self.sim().bells.lock().unwrap();
        match bells.iter_mut().find(|b| b.pos == pos) {
            Some(b) => b.strike(),
            None => bells.push(Bell::new(pos)),
        }
    }

    /// `Bell.isShaking/getShakingTicks/isResonating/getResonatingTicks`.
    pub(super) fn bell_status(&self, pos: [i32; 3]) -> String {
        let bells = self.sim().bells.lock().unwrap();
        bells.iter().find(|b| b.pos == pos).map_or_else(
            || "0 0 0 0".into(),
            |b| {
                format!(
                    "{} {} {} {}",
                    u8::from(b.shaking),
                    b.ticks,
                    u8::from(b.resonating),
                    b.resonation
                )
            },
        )
    }

    fn raiders_near(&self, bell: [i32; 3], range: f64) -> Vec<(i32, Species)> {
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| {
                e.mob.species.is_raider() && e.mob.alive() && within(bell, e.mob.pos, range)
            })
            .map(|(&id, e)| (id, e.mob.species))
            .collect()
    }

    pub(super) fn tick_bells(&self) {
        let mut hums = Vec::new();
        let mut reveals = Vec::new();
        let mut struck = Vec::new();
        {
            let mut bells = self.sim().bells.lock().unwrap();
            if bells.is_empty() {
                return;
            }
            bells.retain_mut(|b| {
                let pos = b.pos;
                if std::mem::take(&mut b.struck) {
                    struck.push(pos);
                }
                match b.tick(|| !self.raiders_near(pos, HEAR_RANGE).is_empty()) {
                    Toll::Hum => hums.push(pos),
                    Toll::Reveal => reveals.push(pos),
                    Toll::Nothing => {}
                }
                !b.idle()
            });
        }
        for pos in struck {
            self.alert_villagers_bell(pos);
        }
        for pos in hums {
            self.block_sound(None, "minecraft:block.bell.resonate", pos, 1.0, 1.0);
        }
        for pos in reveals {
            self.reveal_raiders(pos);
        }
    }

    /// `makeRaidersGlow`.
    fn reveal_raiders(&self, bell: [i32; 3]) {
        let mut raiders = self.raiders_near(bell, GLOW_RANGE);
        // `BellResonateEvent`: ответ — кого оставить (список можно править).
        if self.wants(Event::BellResonate) {
            let reply = self.sync_event(Event::BellResonate, || {
                let list: Vec<String> = raiders.iter().map(|&(id, s)| mob_token(id, s)).collect();
                format!("{}\n{}", world_events::xyz(bell), list.join(";"))
            });
            if let Some(r) = reply.as_deref().filter(|r| !r.is_empty()) {
                raiders.retain(|&(id, s)| r.split(';').any(|t| t == mob_token(id, s)));
            }
        }
        let Some(&glowing) = self.survival.effects.get("minecraft:glowing") else {
            return;
        };
        for (id, species) in raiders {
            if self.wants(Event::BellRevealRaider)
                && self.entity_cancelled(Event::BellRevealRaider, || {
                    format!("{} {}", world_events::xyz(bell), mob_token(id, species))
                })
            {
                continue;
            }
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                e.mob
                    .add_effect(crate::survival::Effect::plain(glowing, 0, GLOW_TICKS));
            }
            self.refresh_mob_effects(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bell_hums_then_reveals_raiders() {
        let mut bell = Bell::new([0, 64, 0]);
        let tolls: Vec<Toll> = (0..60).map(|_| bell.tick(|| true)).collect();
        assert_eq!(tolls.iter().position(|t| *t == Toll::Hum), Some(4));
        assert_eq!(tolls.iter().position(|t| *t == Toll::Reveal), Some(44));
        assert_eq!(tolls.iter().filter(|t| **t == Toll::Reveal).count(), 1);
        assert!(bell.idle());
    }

    #[test]
    fn quiet_bell_without_raiders_stops_swinging() {
        let mut bell = Bell::new([0, 64, 0]);
        assert!((0..50).all(|_| bell.tick(|| false) == Toll::Nothing));
        assert!(bell.idle());
        assert!(within([0, 64, 0], [31.0, 64.5, 0.5], HEAR_RANGE));
        assert!(!within([0, 64, 0], [33.0, 64.5, 0.5], HEAR_RANGE));
    }
}
