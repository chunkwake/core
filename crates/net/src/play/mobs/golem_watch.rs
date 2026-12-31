//! Деревня глазами железного голема: снимок для его целей.

use crate::mobs::{Category, LevelView, Species, VillagerView, dist2};
use crate::play::*;

/// Занятые точки меняются редко — перечитываются раз в секунду.
const POINTS_EVERY: i64 = 20;

/// Репутация, с которой голем берётся за игрока (`DefendVillageTargetGoal`).
const FOE_REPUTATION: i32 = -100;

/// Снимок деревни между тиками.
#[derive(Default)]
pub(in crate::play) struct Watch {
    /// Големы, замеченные прошлым тиком мобов.
    pub(super) golems: Vec<[f64; 3]>,
    /// Ночью есть кому гулять по деревне: зомби, лисы.
    pub(super) wanderers: bool,
    points_at: Option<i64>,
    level: Arc<LevelView>,
}

#[own_unit]
impl PlayPlan {
    /// Уровень для целей мобов. Без големов деревня не считается вовсе.
    pub(super) fn level_view(&self) -> Arc<LevelView> {
        let now = self.game_time();
        let plain = LevelView {
            now,
            universal_anger: self.rule_flag("universal_anger"),
            thunder: self.weather().thunder,
            raining: self.wet_weather(),
            bees_stay_in: self.bees_stay_in(),
            ..LevelView::default()
        };
        let (golems, stale, old) = {
            let watch = self.sim().golem_watch.lock().unwrap();
            if watch.golems.is_empty() && !watch.wanderers {
                return Arc::new(plain);
            }
            let stale = watch
                .points_at
                .is_none_or(|at| !(at..at + POINTS_EVERY).contains(&now));
            (watch.golems.clone(), stale, Arc::clone(&watch.level))
        };
        let points = if stale {
            self.village_points()
        } else {
            old.village_points.clone()
        };
        let mut sections: Vec<[i32; 3]> = points.iter().map(|p| p.map(|v| v >> 4)).collect();
        sections.sort_unstable();
        sections.dedup();
        let near = |p: [f64; 3]| golems.iter().any(|g| dist2(*g, p) < 64.0 * 64.0);
        let villagers = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .values()
            .filter(|v| near(v.pos))
            .map(|v| VillagerView {
                pos: v.pos,
                wants_golem: Self::wants_golem(v, now, &golems),
                foes: v.despised(FOE_REPUTATION),
            })
            .collect();
        let level = Arc::new(LevelView {
            village_sections: sections,
            village_points: points,
            villagers,
            ..plain
        });
        let mut watch = self.sim().golem_watch.lock().unwrap();
        if stale {
            watch.points_at = Some(now);
        }
        watch.level = Arc::clone(&level);
        level
    }

    /// `ServerPlayer.tellNeutralMobsThatIDied`: погибшего прощают.
    pub(in crate::play) fn forgive_the_dead(&self, player: Uuid, pos: [f64; 3]) {
        if !self.rule_flag("forgive_dead_players") {
            return;
        }
        let at = pos.map(f64::floor);
        let who = player.as_u128();
        for e in self.sim().mobs.lock().unwrap().values_mut() {
            let m = &mut e.mob;
            let (w, h) = m.size();
            let near = (0..3).all(|i| {
                let (reach, low, high) = if i == 1 {
                    (10.0, m.pos[1], m.pos[1] + h)
                } else {
                    (32.0, m.pos[i] - w / 2.0, m.pos[i] + w / 2.0)
                };
                low < at[i] + 1.0 + reach && high > at[i] - reach
            });
            if near && m.species.holds_anger() && m.angry_at == Some(who) {
                m.stop_being_angry();
            }
        }
    }

    /// Мак от железного голема встаёт на пустую антенну медного и выпадет с ним.
    pub(super) fn give_flower(&self, taker: u128) {
        let Some(poppy) = self.item_id("minecraft:poppy") else {
            return;
        };
        let id = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let found = mobs
                .iter_mut()
                .find(|(_, e)| e.mob.uuid == taker && e.mob.antenna.is_none());
            let Some((&id, e)) = found else { return };
            e.mob.antenna = Some(Stack::new(poppy, 1));
            id
        };
        let slot = [(7, Some(Stack::new(poppy, 1)))];
        self.hub
            .send_about(id, play::set_equipment(self.ids.set_equipment, id, &slot));
    }

    /// `ResetUniversalAngerTargetGoal`: сородичи в дальности взгляда.
    pub(super) fn spread_universal_anger(&self, id: i32) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((species, pos, range)) = mobs
            .get(&id)
            .map(|e| (e.mob.species, e.mob.pos, e.mob.follow_range()))
        else {
            return;
        };
        for (&other, e) in mobs.iter_mut() {
            let m = &mut e.mob;
            let near = (m.pos[0] - pos[0]).abs() < range + 1.0
                && (m.pos[1] - pos[1]).abs() < 11.0
                && (m.pos[2] - pos[2]).abs() < range + 1.0;
            if other != id && m.species == species && m.alive() && near {
                m.forget_and_stay_angry(rand::random());
            }
        }
    }
}

/// `IronGolem.doPush`: задетый враг (не крипер) с шансом 1/20 — новая цель.
pub(in crate::play) fn golem_takes_on(by: Species, whom: Species, roll: u32) -> bool {
    by == Species::IronGolem
        && whom.category() == Category::Monster
        && whom != Species::Creeper
        && roll.is_multiple_of(20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golem_turns_on_touching_monsters_but_not_creepers() {
        assert!(golem_takes_on(Species::IronGolem, Species::Zombie, 40));
        assert!(!golem_takes_on(Species::IronGolem, Species::Zombie, 41));
        assert!(!golem_takes_on(Species::IronGolem, Species::Creeper, 40));
        assert!(!golem_takes_on(Species::IronGolem, Species::Cow, 40));
        assert!(!golem_takes_on(Species::Zombie, Species::Zombie, 40));
    }
}
