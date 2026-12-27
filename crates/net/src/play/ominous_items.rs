//! `OminousItemSpawner`: предмет над игроком или мобом во время зловещего
//! испытания. Сущность живёт до 6 секунд и на диск не пишется.

use super::trial_blocks::ominous_seed;
use super::trial_config::weighted;
use super::*;
use chunkwake_protocol::inventory as protocol_inv;

/// Тиков между звуком-предупреждением и появлением предмета.
const WARNING: u32 = 36;

pub(super) struct ItemSpawner {
    id: i32,
    pos: [f64; 3],
    stack: Stack,
    age: u32,
    after: u32,
}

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
        let Some(&kind) = self
            .survival
            .entity_types
            .get("minecraft:ominous_item_spawner")
        else {
            return false;
        };
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.hub.spawn_tracked(
            crate::play::hub::Tracked {
                id,
                pos: at,
                range: self.tracking_range(kind),
            },
            [
                play::add_entity_moving(
                    self.ids.add_entity,
                    id,
                    crate::play::hub::entity_uuid(id),
                    kind,
                    at,
                    [0.0; 3],
                    0.0,
                    0.0,
                    0,
                ),
                protocol_inv::set_entity_item(self.ids.set_entity_data, id, Some(stack)),
            ],
        );
        let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
        self.block_sound(
            None,
            "minecraft:block.trial_spawner.spawn_item_begin",
            at.map(|v| v.floor() as i32),
            1.0,
            pitch,
        );
        self.sim().trials.lock().unwrap().items.push(ItemSpawner {
            id,
            pos: at,
            stack,
            age: 0,
            after: 60 + u32::from(rand::random::<u8>() % 61),
        });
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

    pub(super) fn tick_ominous_items(&self, items: Vec<ItemSpawner>) {
        let simulated = self.block_ticking_set();
        let mut left = Vec::with_capacity(items.len());
        for mut item in items {
            let cell = item.pos.map(|v| v.floor() as i32);
            if !simulated.is_empty() && !simulated.contains(&(cell[0] >> 4, cell[2] >> 4)) {
                left.push(item);
                continue;
            }
            item.age += 1;
            if item.age + WARNING == item.after {
                self.play_sound(
                    None,
                    "minecraft:block.trial_spawner.about_to_spawn_item",
                    crate::sounds::NEUTRAL,
                    cell.map(|v| f64::from(v) + 0.5),
                    1.0,
                    1.0,
                );
            }
            if item.age < item.after {
                left.push(item);
                continue;
            }
            self.release_ominous_item(&item);
        }
        self.sim().trials.lock().unwrap().items.append(&mut left);
    }

    /// `OminousItemSpawner.spawnItem`: снаряд вниз или просто предмет.
    fn release_ominous_item(&self, item: &ItemSpawner) {
        let cell = item.pos.map(|v| v.floor() as i32);
        if !self.launch_ominous(item) {
            self.drop_item(item.pos, [0.0, 0.0, 0.0], item.stack, Duration::ZERO);
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 3021, cell, 1, false),
        );
        self.emit_game_event(item.pos, "entity_place");
        self.hub.remove_tracked(&[item.id]);
    }

    /// `OminousItemSpawner.spawnProjectile`: сила, разброс и звук — из
    /// `shoot_projectile` поведения раздатчика. `false` — это не снаряд.
    fn launch_ominous(&self, item: &ItemSpawner) -> bool {
        use crate::dispense::Behavior;
        let name = self.item_name(item.stack.item);
        let list = self.survival.dispense.for_stack(name, item.stack.extra);
        let config = list.iter().find_map(|b| match b {
            Behavior::ShootProjectile(shoot) => Some(shoot),
            _ => None,
        });
        // `ShootProjectileDispenseBehavior.DEFAULT`.
        let (power, spread) = config.map_or((1.1, 6.0), |c| (c.power, c.uncertainty));
        let velocity = crate::arrows::shoot([0.0, -1.0, 0.0], power, spread, rand::random());
        let Some(shot) = self.item_shot(item.stack, item.pos, velocity) else {
            return false;
        };
        if let Some(c) = config.filter(|c| c.own_sound) {
            self.play_sound(
                None,
                &c.sound,
                crate::sounds::NEUTRAL,
                item.pos,
                c.volume.sample(rand::random()),
                c.pitch.sample(rand::random()),
            );
        }
        self.launch(self.shot_type(shot.entity_name()), shot);
        true
    }
}
