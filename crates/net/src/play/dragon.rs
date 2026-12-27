//! Дракон Края: дыхание (`dragon_breath`) и лечение кристаллами.
//!
//! Дыхание — настоящее `AreaEffectCloud` (радиус 5, 200 тиков, частица
//! `minecraft:dragon_breath`, эффект `instant_damage`), из которого флакон
//! набирает `minecraft:dragon_breath`. Ближайший кристалл Края в 32 блоках
//! лечит дракона на 1 HP раз в 10 тиков.

use super::*;
use crate::mobs::dist2;

const HEAL_RANGE: f64 = 32.0;
const HEAL_TICKS: u32 = 10;
const HEAL_AMOUNT: f32 = 1.0;

/// Ближайший кристалл, чья коробка задевает `getBoundingBox().inflate(32)`.
fn nearest_crystal(dragon: [f64; 3], crystals: &[(i32, [f64; 3])]) -> Option<i32> {
    // Дракон 16×8, кристалл 2×2.
    let near = |c: &[f64; 3]| {
        (c[0] - dragon[0]).abs() < 8.0 + HEAL_RANGE + 1.0
            && (c[2] - dragon[2]).abs() < 8.0 + HEAL_RANGE + 1.0
            && c[1] + 2.0 > dragon[1] - HEAL_RANGE
            && c[1] < dragon[1] + 8.0 + HEAL_RANGE
    };
    crystals
        .iter()
        .filter(|(_, at)| near(at))
        .min_by(|a, b| dist2(a.1, dragon).total_cmp(&dist2(b.1, dragon)))
        .map(|c| c.0)
}

#[own_unit]
impl PlayPlan {
    /// Дыхание дракона в точке цели (`DragonSittingFlamingPhase`).
    pub(super) fn spawn_dragon_breath(&self, target: Uuid) {
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        self.spawn_dragon_breath_cloud(feet);
        self.play_sound(
            None,
            "minecraft:entity.dragon_fireball.explode",
            crate::sounds::HOSTILE,
            feet,
            1.0,
            1.0,
        );
    }

    /// Тик дыхания (облака) и лечения кристаллами.
    pub(super) fn tick_dragons(&self) {
        self.tick_dragon_crystals();
    }

    /// `EnderDragon.checkCrystals`: лечит только ближайший кристалл, а
    /// выбирается он заново в среднем раз в 10 тиков. Луч к дракону клиент
    /// рисует сам, `DATA_BEAM_TARGET` для этого не нужен.
    fn tick_dragon_crystals(&self) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if !mobs
            .values()
            .any(|e| e.mob.species == crate::mobs::Species::EnderDragon)
        {
            return;
        }
        let crystals: Vec<(i32, [f64; 3])> = mobs
            .iter()
            .filter(|(_, e)| e.mob.species == crate::mobs::Species::EndCrystal && e.mob.alive())
            .map(|(&id, e)| (id, e.mob.pos))
            .collect();
        for e in mobs.values_mut() {
            let m = &mut e.mob;
            if m.species != crate::mobs::Species::EnderDragon || !m.alive() {
                continue;
            }
            if m.dragon_crystal
                .is_some_and(|id| !crystals.iter().any(|c| c.0 == id))
            {
                m.dragon_crystal = None;
            } else if m.dragon_crystal.is_some()
                && m.tick_count.is_multiple_of(HEAL_TICKS)
                && m.health < m.max_health()
            {
                m.health = (m.health + HEAL_AMOUNT).min(m.max_health());
            }
            if rand::random::<u32>().is_multiple_of(10) {
                m.dragon_crystal = nearest_crystal(m.pos, &crystals);
            }
        }
    }

    /// `EnderDragonFight.setDragonKilled`: активный выходной портал и
    /// драконье яйцо после первого убийства.
    pub(super) fn dragon_killed(&self) {
        if self.active_dim() != Dimension::End {
            return;
        }
        let first = {
            let mut fight = self.dragon_fight.lock().unwrap();
            if fight.killed {
                return;
            }
            fight.killed = true;
            let first = !fight.has_previously_killed;
            fight.has_previously_killed = true;
            first
        };
        self.save_dragon_fight();
        let pos = self.exit_portal_pos();
        self.end_podium(pos, true);
        if first {
            let at = [pos[0], pos[1] + 4, pos[2]];
            // `DragonEggFormEvent`: отмена оставляет подиум без яйца.
            if !self.wants(Event::DragonEggForm)
                || !self.entity_cancelled(Event::DragonEggForm, || {
                    format!("{} {} {}", at[0], at[1], at[2])
                })
            {
                self.named_block(at, "minecraft:dragon_egg");
            }
        }
    }

    /// `EnderDragonFight.spawnExitPortal`: подиум на высоте (0, 0),
    /// над бедроком не выше 63 и не ниже дна мира.
    pub(super) fn exit_portal_pos(&self) -> [i32; 3] {
        let mut y = self.motion_blocking_top(0, 0).unwrap_or(self.min_y() + 1) - 1;
        while y > 63
            && self
                .block([0, y, 0])
                .is_some_and(|s| self.state_name(s) == "minecraft:bedrock")
        {
            y -= 1;
        }
        [0, y.max(self.min_y() + 1), 0]
    }

    /// `EndPodiumFeature.place`: сфера из бедрока/эндер-камня с колонной,
    /// активный центр — `end_portal`, по бокам настенные факелы.
    pub(super) fn end_podium(&self, [x, y, z]: [i32; 3], active: bool) {
        for dy in -1..=32 {
            for dx in -4..=4 {
                for dz in -4..=4 {
                    let d2 = (dx * dx + dy * dy + dz * dz) as f64;
                    let inner = d2 < 2.5 * 2.5;
                    let outer = d2 < 3.5 * 3.5;
                    if !inner && !outer {
                        continue;
                    }
                    let p = [x + dx, y + dy, z + dz];
                    let name = if p[1] < y {
                        if inner {
                            "minecraft:bedrock"
                        } else {
                            "minecraft:end_stone"
                        }
                    } else if p[1] > y {
                        "minecraft:air"
                    } else if !inner {
                        "minecraft:bedrock"
                    } else if active {
                        "minecraft:end_portal"
                    } else {
                        "minecraft:air"
                    };
                    self.named_block(p, name);
                }
            }
        }
        // Колонна 4 блока в центре (перекрывает центральный портал).
        for i in 0..4 {
            self.named_block([x, y + i, z], "minecraft:bedrock");
        }
        // Настенные факелы на `pos.above(2)` смотрят наружу.
        for (dx, dz, facing) in [
            (0, -1, "north"),
            (0, 1, "south"),
            (-1, 0, "west"),
            (1, 0, "east"),
        ] {
            let Some(&base) = self.survival.block_defaults.get("minecraft:wall_torch") else {
                continue;
            };
            let state = self
                .survival
                .placement
                .with_prop(base, "facing", facing)
                .unwrap_or(base);
            self.set_block([x + dx, y + 2, z + dz], state);
        }
    }

    /// Поставить блок по имени, если состояние уже такое — не трогать.
    fn named_block(&self, pos: [i32; 3], name: &str) {
        let Some(&state) = self.survival.block_defaults.get(name) else {
            return;
        };
        if self.block(pos) == Some(state) {
            return;
        }
        self.set_block(pos, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_nearest_crystal_in_reach_heals() {
        let dragon = [0.0, 80.0, 0.0];
        let near = (1, [20.0, 80.0, 0.0]);
        let far = (2, [39.0, 80.0, 0.0]);
        assert_eq!(nearest_crystal(dragon, &[far, near]), Some(1));
        assert_eq!(nearest_crystal(dragon, &[far]), Some(2));
        assert_eq!(nearest_crystal(dragon, &[(3, [42.0, 80.0, 0.0])]), None);
        assert_eq!(nearest_crystal(dragon, &[(4, [0.0, 125.0, 0.0])]), None);
    }
}
