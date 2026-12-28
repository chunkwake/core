//! `OminousItemSpawner`: предмет над игроком или мобом во время зловещего
//! испытания. Сама сущность и её отсчёт — в [`props`](super::props).

use super::trial_blocks::ominous_seed;
use super::trial_config::weighted;
use super::*;

/// Тиков между звуком-предупреждением и появлением предмета.
pub(super) const WARNING: i64 = 36;

#[own_unit]
impl PlayPlan {
    /// `TrialSpawnerStateData.spawnOminousItemSpawner`; `true` — появился.
    pub(super) fn drop_ominous_item(
        &self,
        pos: [i32; 3],
        table: &str,
        range: i32,
        players: &[u128],
        mobs: &[u128],
    ) -> bool {
        let seed = ominous_seed(self.active_seed(), pos);
        let list: Vec<(i32, Stack)> = self
            .table_loot(table, Some(pos), None, seed)
            .into_iter()
            .map(|s| (s.count, Stack { count: 1, ..s }))
            .collect();
        let Some(&stack) = weighted(&list, rand::random()) else {
            return false;
        };
        let Some(at) = self.ominous_point(pos, range, players, mobs) else {
            return false;
        };
        let spawner = props::Prop {
            uuid: Uuid::from_u128(rand::random()),
            pos: at,
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            kind: props::PropKind::Spawner {
                item: Some(stack),
                after: 60 + i64::from(rand::random::<u8>() % 61),
                age: 0,
            },
        };
        if self.add_prop(spawner).is_none() {
            return false;
        }
        let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
        self.block_sound(
            None,
            "minecraft:block.trial_spawner.spawn_item_begin",
            at.map(|v| v.floor() as i32),
            1.0,
            pitch,
        );
        true
    }

    /// `calculatePositionToSpawnSpawner`.
    fn ominous_point(
        &self,
        pos: [i32; 3],
        range: i32,
        players: &[u128],
        mobs: &[u128],
    ) -> Option<[f64; 3]> {
        let center = pos.map(|v| f64::from(v) + 0.5);
        let near = |at: [f64; 3]| {
            (0..3).map(|a| (at[a] - center[a]).powi(2)).sum::<f64>() <= f64::from(range * range)
        };
        // Позиция и высота.
        let people: Vec<([f64; 3], f64)> = self
            .trial_players()
            .into_iter()
            .filter(|&(u, at, mode)| {
                mode != 1 && mode != 3 && players.contains(&u.as_u128()) && near(at)
            })
            .map(|p| (p.1, 1.8))
            .collect();
        if people.is_empty() {
            return None;
        }
        let list = if rand::random::<bool>() {
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .filter(|e| mobs.contains(&e.mob.uuid) && e.mob.health > 0.0 && near(e.mob.pos))
                .map(|e| (e.mob.pos, e.mob.species.size().1))
                .collect()
        } else {
            people
        };
        if list.is_empty() {
            return None;
        }
        let (at, height) = list[rand::random::<u32>() as usize % list.len()];
        let up = height + 2.0 + f64::from(rand::random::<u8>() % 4);
        let end = [at[0], at[1] + up, at[2]];
        let cell = self
            .visual_clip(at, end)
            .unwrap_or_else(|| end.map(|v| v.floor() as i32));
        let point = [
            f64::from(cell[0]) + 0.5,
            f64::from(cell[1]) - 0.5,
            f64::from(cell[2]) + 0.5,
        ];
        let inside = point.map(|v| v.floor() as i32);
        self.shape_at(self.block(inside), inside)
            .is_empty()
            .then_some(point)
    }

    /// `OminousItemSpawner.spawnItem`: снаряд вниз или просто предмет.
    pub(super) fn release_ominous_item(&self, pos: [f64; 3], stack: Stack) {
        let cell = pos.map(|v| v.floor() as i32);
        if !self.launch_ominous(pos, stack) {
            self.drop_item(pos, [0.0, 0.0, 0.0], stack, Duration::ZERO);
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 3021, cell, 1, false),
        );
        self.emit_game_event(pos, "entity_place");
    }

    /// `OminousItemSpawner.spawnProjectile`: сила, разброс и звук — из
    /// `shoot_projectile` поведения раздатчика. `false` — это не снаряд.
    fn launch_ominous(&self, pos: [f64; 3], stack: Stack) -> bool {
        use crate::dispense::Behavior;
        let name = self.item_name(stack.item);
        let list = self.survival.dispense.for_stack(name, stack.extra);
        let config = list.iter().find_map(|b| match b {
            Behavior::ShootProjectile(shoot) => Some(shoot),
            _ => None,
        });
        // `ShootProjectileDispenseBehavior.DEFAULT`.
        let (power, spread) = config.map_or((1.1, 6.0), |c| (c.power, c.uncertainty));
        let velocity = crate::arrows::shoot([0.0, -1.0, 0.0], power, spread, rand::random());
        let Some(shot) = self.item_shot(stack, pos, velocity) else {
            return false;
        };
        if let Some(c) = config.filter(|c| c.own_sound) {
            self.play_sound(
                None,
                &c.sound,
                crate::sounds::NEUTRAL,
                pos,
                c.volume.sample(rand::random()),
                c.pitch.sample(rand::random()),
            );
        }
        self.launch(self.shot_type(shot.entity_name()), shot);
        true
    }
}
