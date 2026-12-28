//! Сон.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `SleepInBed.start`: лечь в кровать, занять её и включить позу сна.
    pub(super) fn start_villager_sleep(&self, id: i32, v: &mut Villager) {
        // `SleepInBed.checkExtraStartConditions`: не из транспорта.
        if v.body.vehicle.is_some() {
            return;
        }
        let Some(bed) = v.home else {
            return;
        };
        let Some((head, _foot)) = self.bed_pair(bed) else {
            return;
        };
        let Some(state) = self.block(head) else {
            return;
        };
        if self.survival.placement.prop(state, "occupied") == Some("true") {
            return;
        }
        self.set_bed_occupied(head, true);
        v.home = Some(head);
        v.sleeping = Some(head);
        // `SleepInBed.start`: после удачного `startSleeping` — LAST_SLEPT.
        v.last_slept = self.game_time();
        v.pose = 2;
        v.pos = [
            head[0] as f64 + 0.5,
            head[1] as f64 + 0.6875,
            head[2] as f64 + 0.5,
        ];
        v.move_target = None;
        v.move_speed = 0.0;
        v.walk_deadline = 0;
        v.walk_target_cell = None;
        // `SleepInBed.start` стирает `CANT_REACH_WALK_TARGET_SINCE`.
        v.cant_reach_target = None;
        v.cant_reach_since = 0;
        v.sent_pos = play::quantize(v.pos);
        v.body.settle();
        self.hub.send(
            None,
            chunkwake_protocol::inventory::set_entity_sleeping(
                self.ids.set_entity_data,
                id,
                Some(head),
            ),
        );
        self.hub.send(
            None,
            play::entity_position_sync(self.ids.entity_position_sync, id, v.pos, v.yaw, 0.0, true),
        );
    }

    /// `WakeUp`/`LivingEntity.stopSleeping`: освободить кровать, поставить
    /// `LAST_WOKEN` и позу STANDING. `nextOkStartTime` здесь не меняется.
    /// Возвращает кровать, если житель действительно спал.
    pub(super) fn wake_villager(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
    ) -> Option<[i32; 3]> {
        // `Villager.stopSleeping`: `LAST_WOKEN` = текущий тик.
        v.last_woken = self.game_time();
        let bed = v.sleeping.take();
        if let Some(bed) = bed {
            self.set_bed_occupied(bed, false);
            // `stopSleeping` оставляет позицию на кровати; в симуляции без
            // гравитации встаём на свободную клетку рядом.
            if let Some(pos) = self.find_stand_up(bed, v.yaw, id, others) {
                v.pos = pos;
            } else if let Some(pos) = self.stand_near(bed, v.pos) {
                v.pos = pos;
            }
        }
        v.pose = 0;
        v.sent_pos = play::quantize(v.pos);
        v.body.settle();
        v.move_target = None;
        v.move_speed = 0.0;
        self.hub.send(
            None,
            chunkwake_protocol::inventory::set_entity_sleeping(self.ids.set_entity_data, id, None),
        );
        self.hub.send(
            None,
            play::entity_position_sync(self.ids.entity_position_sync, id, v.pos, v.yaw, 0.0, true),
        );
        bed
    }

    /// `SleepInBed.stop`: `stopSleeping`, `nextOkStartTime = now + 40`.
    pub(super) fn stop_villager_sleep(&self, id: i32, v: &mut Villager, others: &[VillagerRef]) {
        if let Some(bed) = self.wake_villager(id, v, others) {
            // Кровать исчезла: забываем `HOME`, чтобы стек ушёл в `Idle`.
            if self.block(bed).and_then(|s| self.poi_kind(s)) != Some("minecraft:home") {
                self.release_poi(bed);
                v.home = None;
            }
            // `SleepInBed.stop`: nextOkStartTime = timestamp + 40.
            v.sleep_cooldown = self.game_time() + 40;
        }
    }
}
