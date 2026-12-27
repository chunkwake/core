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

/// `ProjectileItem.DispenseConfig`: сила и разброс.
fn launch_config(name: &str) -> Option<(f64, f64)> {
    Some(match name {
        "minecraft:arrow"
        | "minecraft:tipped_arrow"
        | "minecraft:spectral_arrow"
        | "minecraft:snowball"
        | "minecraft:ice_ball"
        | "minecraft:egg" => (1.1, 6.0),
        "minecraft:splash_potion"
        | "minecraft:lingering_potion"
        | "minecraft:experience_bottle" => (1.375, 3.0),
        "minecraft:fire_charge" | "minecraft:wind_charge" => (1.0, 6.666_666_5),
        _ => return None,
    })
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
        let name = self.item_name(item.stack.item);
        let cell = item.pos.map(|v| v.floor() as i32);
        if let Some((power, spread)) = launch_config(name) {
            self.launch_ominous(item, name, power, spread);
            let event = match name {
                "minecraft:fire_charge" => Some(1018),
                "minecraft:wind_charge" => Some(1051),
                _ => None,
            };
            if let Some(event) = event {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, event, cell, 0, false),
                );
            }
        } else {
            self.drop_item(item.pos, [0.0, 0.0, 0.0], item.stack, Duration::ZERO);
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 3021, cell, 1, false),
        );
        self.emit_game_event(item.pos, "entity_place");
        self.hub.remove_tracked(&[item.id]);
    }

    fn launch_ominous(&self, item: &ItemSpawner, name: &str, power: f64, spread: f64) {
        use crate::arrows::ThrownKind;
        let survival = &self.survival;
        let entity =
            |key: &str, fallback: i32| survival.entity_types.get(key).copied().unwrap_or(fallback);
        let arrow = survival.arrow_entity_type;
        let (ty, kind) = match name {
            "minecraft:snowball" => (survival.snowball_entity_type, Some(ThrownKind::Snowball)),
            "minecraft:ice_ball" => (self.ice_ball_type(), Some(ThrownKind::IceBall)),
            "minecraft:egg" => (survival.egg_entity_type, Some(ThrownKind::Egg)),
            "minecraft:splash_potion" => (survival.potion_entity_type, Some(ThrownKind::Potion)),
            "minecraft:lingering_potion" => {
                (survival.lingering_entity_type, Some(ThrownKind::Lingering))
            }
            "minecraft:experience_bottle" => (
                entity("minecraft:experience_bottle", arrow),
                Some(ThrownKind::Experience),
            ),
            "minecraft:fire_charge" => (
                entity("minecraft:small_fireball", arrow),
                Some(ThrownKind::SmallFireball),
            ),
            "minecraft:wind_charge" => (
                entity("minecraft:wind_charge", arrow),
                Some(ThrownKind::WindCharge),
            ),
            "minecraft:spectral_arrow" => (entity("minecraft:spectral_arrow", arrow), None),
            _ => (arrow, None),
        };
        let velocity = crate::arrows::shoot([0.0, -1.0, 0.0], power, spread, rand::random());
        let mut shot = crate::arrows::Arrow::flight(item.pos, velocity, kind.is_some());
        shot.thrown_kind = kind;
        shot.potion_extra = item.stack.extra;
        self.launch(ty, shot);
    }
}
