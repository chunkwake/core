//! Патрули разбойников (`PatrolSpawner`).

use super::*;
use crate::mobs::Species;

/// `CAN_PILLAGER_PATROL_SPAWN` (`timeline/early_game.json`): с 120000 тиков.
const FIRST_PATROL: i64 = 120_000;

/// `PatrolSpawner.nextTick`.
#[derive(Default)]
pub(in crate::play) struct PatrolState {
    next_tick: i32,
}

/// `(24 + nextInt(24)) * (nextBoolean() ? -1 : 1)`.
pub(super) fn patrol_offset(roll: i32, negative: bool) -> i32 {
    if negative { -24 - roll } else { 24 + roll }
}

/// `ceil(getEffectiveDifficulty()) + 1` разбойников.
pub(super) fn patrol_size(effective_difficulty: f32) -> i32 {
    effective_difficulty.ceil() as i32 + 1
}

#[own_unit]
impl PlayPlan {
    /// `ServerLevel.isBrightOutside`.
    pub(in crate::play) fn bright_outside(&self) -> bool {
        let weather = self.weather();
        self.sky_darken_now(self.active_dim(), weather.rain, weather.thunder) < 4
    }

    /// `ServerLevel.isSpawningMonsters`.
    pub(super) fn monsters_spawn(&self) -> bool {
        self.difficulty() != survival::Difficulty::Peaceful
            && self.rule_flag("spawn_mobs")
            && self.rule_flag("spawn_monsters")
    }

    /// `PatrolSpawner.tick`: раз в 12000–13199 тиков днём пытается поднять
    /// патруль в 24–47 блоках от случайного игрока вне деревни.
    pub(in crate::play) fn patrol_tick(&self) {
        if !self.monsters_spawn() || !self.rule_flag("spawn_patrols") {
            return;
        }
        {
            let mut patrol = self.patrol.lock().unwrap();
            patrol.next_tick -= 1;
            if patrol.next_tick > 0 {
                return;
            }
            patrol.next_tick += 12_000 + below(1_200);
        }
        if !self.bright_outside() || below(5) != 0 {
            return;
        }
        let players: Vec<([i32; 3], u8)> = self
            .live
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == self.active_dim())
            .map(|p| (block_pos(p.pos), p.game_mode))
            .collect();
        if players.is_empty() {
            return;
        }
        let (feet, mode) = players[below(players.len() as i32) as usize];
        if mode == 3 || self.village().close(feet, 2) {
            return;
        }
        let mut pos = [
            feet[0] + patrol_offset(below(24), rand::random()),
            feet[1],
            feet[2] + patrol_offset(below(24), rand::random()),
        ];
        if !self.chunks_around(pos[0], pos[2])
            || self.game_time() < FIRST_PATROL
            || self.biome_name_at(pos).as_deref() == Some("minecraft:mushroom_fields")
        {
            return;
        }
        let effective =
            crate::mobs::phantom_effective_difficulty(self.difficulty().id(), self.game_time());
        for i in 0..patrol_size(effective) {
            pos[1] = self.heightmap_no_leaves(pos[0], pos[2]);
            if !self.spawn_patrol_member(pos, i == 0) && i == 0 {
                break;
            }
            pos[0] += below(5) - below(5);
            pos[2] += below(5) - below(5);
        }
    }

    /// `Heightmap.MOTION_BLOCKING_NO_LEAVES`: клетка над верхним блоком.
    fn heightmap_no_leaves(&self, x: i32, z: i32) -> i32 {
        let top = self
            .with_world(|w| self.surface_y(w, x, z))
            .unwrap_or(self.min_y());
        (self.min_y()..=top)
            .rev()
            .find(|&y| {
                self.block([x, y, z])
                    .is_some_and(|s| self.heightmap_counts("MOTION_BLOCKING_NO_LEAVES", s))
            })
            .map_or(self.min_y(), |y| y + 1)
    }

    /// `PatrolSpawner.spawnPatrolMember`.
    fn spawn_patrol_member(&self, at: [i32; 3], leader: bool) -> bool {
        // `PatrollingMonster.checkPatrollingMonsterSpawnRules`: свет блоков
        // не выше 8, пол годится для появления.
        if !self.place_fits(Species::Pillager, at)
            || self.with_world(|w| w.block_light_at(at)).unwrap_or(0) > 8
        {
            return false;
        }
        // `PatrollingMonster.findPatrolTarget`.
        let target = leader.then(|| [at[0] - 500 + below(1000), at[1], at[2] - 500 + below(1000)]);
        self.spawn_mob_with(
            Species::Pillager,
            at.map(f64::from),
            0.0,
            false,
            Some("PATROL"),
            |m| {
                m.patrol_leader = leader;
                m.patrol_target = target;
                m.patrolling |= leader;
            },
        )
        .is_some()
    }
}
