//! Око Края и брошенные предметы.

use super::*;

/// `EyeOfEnder.DATA_ITEM_STACK`: индекс после данных `Entity`.
pub(super) const EYE_ITEM_META: u8 = 8;

/// Летящий глаз Края.
pub(super) struct EnderEye {
    pub(super) pos: [f64; 3],
    pub(super) vel: [f64; 3],
    /// Цель броска (`signalTo`); у `/summon` её нет.
    pub(super) target: Option<[f64; 3]>,
    pub(super) life: u32,
    /// `surviveAfterDeath`: в конце падает предметом.
    pub(super) survive: bool,
    pub(super) stack: Stack,
}

/// `EyeOfEnder.updateDeltaMovement`.
pub(super) fn eye_motion(old: [f64; 3], pos: [f64; 3], target: [f64; 3]) -> [f64; 3] {
    let (hx, hz) = (target[0] - pos[0], target[2] - pos[2]);
    let length = (hx * hx + hz * hz).sqrt();
    let old_h = (old[0] * old[0] + old[2] * old[2]).sqrt();
    let mut speed = old_h + 0.0025 * (length - old_h);
    let mut y = old[1];
    if length < 1.0 {
        speed *= 0.8;
        y *= 0.8;
    }
    let wanted = if pos[1] - old[1] < target[1] {
        1.0
    } else {
        -1.0
    };
    let scale = if length > 0.0 { speed / length } else { 0.0 };
    [hx * scale, y + (wanted - y) * 0.015, hz * scale]
}

#[own_unit]
impl PlayPlan {
    /// `EnderEyeItem.use`: глаз летит к ближайшей крепости
    /// (`#eye_of_ender_located`). Нет крепости — ничего не бросается.
    pub(super) fn throw_ender_eye(&self, uuid: Uuid, stack: Stack) -> bool {
        let Some((feet, _, _)) = self.player_at(uuid) else {
            return false;
        };
        let block = [
            feet[0].floor() as i32,
            feet[1].floor() as i32,
            feet[2].floor() as i32,
        ];
        let Some(found) = self.locate_structure("#minecraft:eye_of_ender_located", block) else {
            return false;
        };
        {
            let dx = feet[0] - f64::from(found[0]);
            let dz = feet[2] - f64::from(found[2]);
            self.advancement_used_ender_eye(uuid, dx * dx + dz * dz);
        }
        // `player.getY(0.5)`: середина хитбокса высотой 1.8.
        let pos = [feet[0], feet[1] + 0.9, feet[2]];
        let goal = [found[0] as f64, found[1] as f64, found[2] as f64];
        let (dx, dz) = (goal[0] - pos[0], goal[2] - pos[2]);
        let horizontal = (dx * dx + dz * dz).sqrt();
        // `signalTo`: дальше 12 блоков — точка в 12 блоках по направлению и на 8 выше.
        let target = if horizontal > 12.0 {
            [
                pos[0] + dx / horizontal * 12.0,
                pos[1] + 8.0,
                pos[2] + dz / horizontal * 12.0,
            ]
        } else {
            goal
        };
        let eye = EnderEye {
            pos,
            vel: [0.0; 3],
            target: Some(target),
            life: 0,
            survive: !rand::random::<u32>().is_multiple_of(5),
            stack: Stack { count: 1, ..stack },
        };
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().eyes.lock().unwrap().insert(id, eye);
        self.mark_work();
        if let Some(packets) = self.eye_spawn(id) {
            let range = self.tracking_range(self.survival.eye_entity_type);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        let pitch = 0.33 + rand::random::<f32>() * (0.5 - 0.33);
        self.play_sound(
            None,
            "minecraft:entity.ender_eye.launch",
            crate::sounds::NEUTRAL,
            feet,
            1.0,
            pitch,
        );
        true
    }

    /// `/summon minecraft:eye_of_ender`: глаз без цели и с `Motion` из NBT.
    pub(crate) fn summon_eye(
        &self,
        pos: [f64; 3],
        vel: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        let mut stack = self
            .item_id("minecraft:ender_eye")
            .map(|item| Stack::new(item, 1));
        if let Some(nbt) = nbt
            && let Some(Tag::Compound(item)) = nbt.get("Item")
            && let Some(parsed) = crate::stack_nbt::from_nbt(item, |name| self.item_id(name))
        {
            stack = Some(parsed);
        }
        let stack = stack?;
        let eye = EnderEye {
            pos,
            vel,
            target: None,
            life: 0,
            survive: false,
            stack,
        };
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().eyes.lock().unwrap().insert(id, eye);
        self.mark_work();
        if let Some(packets) = self.eye_spawn(id) {
            let range = self.tracking_range(self.survival.eye_entity_type);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        Some(id)
    }

    /// `EyeOfEnder.tick`: два шага `updateDeltaMovement` за тик, через 80
    /// тиков глаз падает предметом (4 из 5) или лопается (событие 2003).
    pub(super) fn tick_eyes(&self) {
        let mut done = Vec::new();
        let mut moved = Vec::new();
        let simulated = self.simulated_set();
        {
            let mut eyes = self.sim().eyes.lock().unwrap();
            if eyes.is_empty() {
                return;
            }
            for (&id, e) in eyes.iter_mut() {
                if !self.mob_is_simulated(&simulated, e.pos) {
                    continue;
                }
                let next = [
                    e.pos[0] + e.vel[0],
                    e.pos[1] + e.vel[1],
                    e.pos[2] + e.vel[2],
                ];
                if let Some(target) = e.target {
                    e.vel = eye_motion(eye_motion(e.vel, next, target), next, target);
                }
                e.pos = next;
                e.life += 1;
                if e.life > 80 {
                    done.push((id, e.pos, e.survive, e.stack));
                } else {
                    moved.push((id, e.pos, e.vel, e.life % 4 == 0));
                }
            }
            for (id, ..) in &done {
                eyes.remove(id);
            }
        }
        for (id, pos, vel, sync) in moved {
            if sync {
                self.hub.send_about(
                    id,
                    play::entity_position_sync(
                        self.ids.entity_position_sync,
                        id,
                        pos,
                        0.0,
                        0.0,
                        false,
                    ),
                );
            }
            self.hub.send_about(
                id,
                play::set_entity_motion(self.ids.set_entity_motion, id, vel),
            );
        }
        for (id, pos, survive, stack) in done {
            self.play_sound(
                None,
                "minecraft:entity.ender_eye.death",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
            self.hub.remove_tracked(&[id]);
            if survive {
                self.drop_item(pos, [0.0; 3], stack, Duration::ZERO);
            } else {
                let at = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 2003, at, 0, false),
                );
            }
        }
    }

    /// Первый непустой блок по взгляду игрока в пределах `reach`.
    pub(super) fn looked_block(&self, uuid: Uuid, reach: f64) -> Option<[i32; 3]> {
        let (feet, yaw, pitch) = self.player_at(uuid)?;
        let eye = eye_of(feet);
        let dir = crate::arrows::aim(yaw as f64, pitch as f64, 0.0);
        let mut t = 0.0;
        while t <= reach {
            let p = [
                (eye[0] + dir[0] * t).floor() as i32,
                (eye[1] + dir[1] * t).floor() as i32,
                (eye[2] + dir[2] * t).floor() as i32,
            ];
            if let Some(s) = self.block(p)
                && !self.state_name(s).ends_with(":air")
                && crate::fluids::state_fluid(&self.survival.placement, s).is_none()
            {
                return Some(p);
            }
            t += 0.05;
        }
        None
    }
}
