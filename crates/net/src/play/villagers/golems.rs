//! Железный голем деревни и рабочие места.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `SecondaryPoiSensor`: грядки в ±4 по XZ и ±2 по Y вокруг жителя.
    pub(super) fn secondary_job_sites(&self, pos: [f64; 3]) -> Vec<[i32; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let mut out = Vec::new();
        for dx in -4..=4 {
            for dy in -2..=2 {
                for dz in -4..=4 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    if self
                        .block(p)
                        .is_some_and(|s| self.state_name(s).ends_with("farmland"))
                    {
                        out.push(p);
                    }
                }
            }
        }
        out
    }

    /// `Villager.wantsToSpawnGolem`: спал за последние 24000 тиков и не
    /// видел голема (`GOLEM_DETECTED_RECENTLY`, 599 тиков).
    pub(in crate::play) fn wants_golem(v: &Villager, now: i64, golems: &[[f64; 3]]) -> bool {
        let slept = golem_spawn_conditions_met(v.last_slept, now);
        let seen = now < v.golem_seen
            || golems
                .iter()
                .any(|g| crate::mobs::dist2(*g, v.pos) <= 48.0 * 48.0);
        slept && !seen
    }

    /// `Villager.spawnGolemIfNeeded`: согласие 5 соседей в 10 блоках
    /// (3 в панике `VillagerPanicTrigger`), затем `trySpawnMob`.
    pub(super) fn spawn_golem_if_needed(&self, id: i32, needed: usize, golems: &[[f64; 3]]) {
        let now = self.game_time();
        let (origin, wanters) = {
            let villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get(&id) else { return };
            if !Self::wants_golem(v, now, golems) {
                return;
            }
            let origin = v.pos;
            let mut wanters = Vec::new();
            for (&other, o) in villagers.iter() {
                if crate::mobs::dist2(o.pos, origin) > 10.0 * 10.0 {
                    continue;
                }
                if Self::wants_golem(o, now, golems) {
                    wanters.push(other);
                    if wanters.len() >= 5 {
                        break;
                    }
                }
            }
            (origin, wanters)
        };
        if wanters.len() < needed {
            return;
        }
        if !self.spawn_village_golem(origin) {
            return;
        }
        let mut villagers = self.sim().villagers.lock().unwrap();
        for other in wanters {
            if let Some(v) = villagers.get_mut(&other) {
                v.golem_seen = now + 599;
            }
        }
    }

    /// `SpawnUtil.trySpawnMob(..., LEGACY_IRON_GOLEM)`: до 10 попыток в
    /// радиусе ±10 по XZ и ±6 по Y, нужны твёрдая земля и 2 воздуха.
    pub(super) fn spawn_village_golem(&self, origin: [f64; 3]) -> bool {
        let base = [
            origin[0].floor() as i32,
            origin[1].floor() as i32,
            origin[2].floor() as i32,
        ];
        for _ in 0..10 {
            let dx = i32::try_from(rand::random::<u32>() % 21).unwrap_or(10) - 10;
            let dz = i32::try_from(rand::random::<u32>() % 21).unwrap_or(10) - 10;
            let dy = i32::try_from(rand::random::<u32>() % 13).unwrap_or(6) - 6;
            let feet = [base[0] + dx, base[1] + dy, base[2] + dz];
            if self.walk_blocked(feet)
                || self.walk_blocked([feet[0], feet[1] + 1, feet[2]])
                || !self.walk_blocked([feet[0], feet[1] - 1, feet[2]])
            {
                continue;
            }
            let pos = [feet[0] as f64 + 0.5, feet[1] as f64, feet[2] as f64 + 0.5];
            if self
                .spawn_mob(
                    crate::mobs::Species::IronGolem,
                    pos,
                    0.0,
                    false,
                    Some("MOB_SUMMONED"),
                )
                .is_some()
            {
                return true;
            }
        }
        false
    }
}
