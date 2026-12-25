//! Двери и поиск места, где встать.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Коллизия для ходьбы: открытые двери/калитки проходимы.
    pub(super) fn walk_blocked(&self, p: [i32; 3]) -> bool {
        self.block(p).is_some_and(|s| {
            let name = self.state_name(s);
            let open = self.survival.placement.prop(s, "open") == Some("true");
            let gate = name.ends_with("_door") || name.ends_with("_fence_gate");
            !(gate && open) && self.survival.placement.solid(s)
        })
    }

    /// `EntityType.isBlockDangerous`: огонь/лава/магма/костёр и колючие
    /// блоки, на которые житель не встаёт.
    pub(super) fn dangerous_block(&self, p: [i32; 3]) -> bool {
        let Some(state) = self.block(p) else {
            return false;
        };
        let name = self.state_name(state);
        if matches!(
            name,
            "minecraft:fire"
                | "minecraft:soul_fire"
                | "minecraft:lava"
                | "minecraft:magma_block"
                | "minecraft:lava_cauldron"
                | "minecraft:wither_rose"
                | "minecraft:sweet_berry_bush"
                | "minecraft:cactus"
                | "minecraft:powder_snow"
        ) {
            return true;
        }
        name.ends_with("campfire") && self.survival.placement.prop(state, "lit") == Some("true")
    }

    /// `AbstractBedBlock.findStandUpPosition`: свободное место у изголовья
    /// по направлению кровати (`bedSurroundStandUpOffsets` + `above`).
    pub(super) fn find_stand_up(
        &self,
        head: [i32; 3],
        yaw: f32,
        id: i32,
        others: &[VillagerRef],
    ) -> Option<[f64; 3]> {
        let state = self.block(head)?;
        let name = self.state_name(state);
        if !name.ends_with("_bed") {
            return None;
        }
        let facing = self.survival.placement.prop(state, "facing")?;
        let (fx, fz) = match facing {
            "north" => (0, -1),
            "south" => (0, 1),
            "west" => (-1, 0),
            "east" => (1, 0),
            _ => return None,
        };
        // `Direction.getClockWise`.
        let (mut sx, mut sz) = (-fz, fx);
        let angle = match (sx, sz) {
            (0, -1) => 180.0,
            (0, 1) => 0.0,
            (-1, 0) => 90.0,
            _ => -90.0,
        };
        let delta = (yaw - angle + 180.0).rem_euclid(360.0) - 180.0;
        if delta.abs() < 45.0 {
            sx = -sx;
            sz = -sz;
        }
        let mut offsets = vec![
            (sx, sz),
            (sx - fx, sz - fz),
            (sx - 2 * fx, sz - 2 * fz),
            (-2 * fx, -2 * fz),
            (-sx - 2 * fx, -sz - 2 * fz),
            (-sx - fx, -sz - fz),
            (-sx, -sz),
            (-sx + fx, -sz + fz),
            (fx, fz),
            (sx + fx, sz + fz),
        ];
        offsets.push((0, 0));
        offsets.push((-fx, -fz));
        let solid = |p: [i32; 3]| self.walk_blocked(p);
        for (dx, dz) in offsets {
            let feet = [head[0] + dx, head[1], head[2] + dz];
            if solid(feet) || solid([feet[0], feet[1] + 1, feet[2]]) {
                continue;
            }
            if !solid([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            if self.entity_at(feet)
                || others.iter().any(|(other, _, p)| {
                    *other != id
                        && p[0].floor() as i32 == feet[0]
                        && p[1].floor() as i32 == feet[1]
                        && p[2].floor() as i32 == feet[2]
                })
            {
                continue;
            }
            // `findSafeDismountLocation(checkDangerous=true)`.
            if self.dangerous_block(feet) || self.dangerous_block([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            return Some([feet[0] as f64 + 0.5, feet[1] as f64, feet[2] as f64 + 0.5]);
        }
        None
    }

    /// Есть ли игрок или моб в блоке (жители проверяются отдельно).
    pub(super) fn entity_at(&self, pos: [i32; 3]) -> bool {
        let inside = |p: [f64; 3]| {
            p[0].floor() as i32 == pos[0]
                && p[1].floor() as i32 == pos[1]
                && p[2].floor() as i32 == pos[2]
        };
        if self.live.lock().unwrap().values().any(|l| inside(l.pos)) {
            return true;
        }
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .any(|e| e.mob.alive() && inside(e.mob.pos))
    }

    /// `DoorBlock.setOpen`: обе половины двери со звуком.
    pub(super) fn set_door_open(&self, pos: [i32; 3], open: bool) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state);
        if !name.ends_with("_door") || name.contains("iron") {
            return;
        }
        let want = if open { "true" } else { "false" };
        if self.survival.placement.prop(state, "open") == Some(want) {
            return;
        }
        if let Some(partner) = self.survival.placement.partner(state) {
            let other = [
                pos[0] + partner[0],
                pos[1] + partner[1],
                pos[2] + partner[2],
            ];
            if let Some(os) = self.block(other)
                && self.state_name(os) == name
                && let Some(next) = self.survival.placement.with_prop(os, "open", want)
            {
                self.set_block(other, next);
            }
        }
        if let Some(next) = self.survival.placement.with_prop(state, "open", want) {
            self.set_block(pos, next);
        }
        let sound = if open {
            "minecraft:block.wooden_door.open"
        } else {
            "minecraft:block.wooden_door.close"
        };
        self.play_sound(
            None,
            sound,
            crate::sounds::NEUTRAL,
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            1.0,
            1.0,
        );
    }

    /// `InteractWithDoor`: открыть дверь на пути и запомнить её.
    pub(super) fn open_door_on_path(&self, v: &mut Villager, pos: [i32; 3]) {
        // `InteractWithDoor` cooldown для той же двери.
        if v.door_node == Some(pos) && self.game_time() < v.door_cooldown {
            return;
        }
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state);
        if !name.ends_with("_door") || name.contains("iron") {
            return;
        }
        self.set_door_open(pos, true);
        if !v.doors_to_close.contains(&pos) {
            v.doors_to_close.push(pos);
        }
    }

    /// Идёт ли другой житель через дверь (`areOtherMobsComingThroughDoor`).
    /// `closeDoorsThatIHaveOpenedOrPassedThrough`: закрыть дверь, если
    /// житель отошёл, рядом никого нет и она ещё открыта.
    pub(super) fn close_villager_doors(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        paths: &[VillagerPath],
    ) {
        for door in std::mem::take(&mut v.doors_to_close) {
            let center = [door[0] as f64 + 0.5, door[1] as f64, door[2] as f64 + 0.5];
            let dist = crate::mobs::dist2(v.pos, center);
            if dist > 3.0 * 3.0 {
                continue;
            }
            // Узлы `from`/`to` текущего пути не закрываем (vanilla пропускает
            // их), даже если житель уже рядом.
            if v.path_from == Some(door) || v.path_to == Some(door) {
                v.doors_to_close.push(door);
                continue;
            }
            // Другой житель идёт через эту дверь — не закрываем.
            if other_villager_on_door(id, door, center, paths) {
                continue;
            }
            let Some(state) = self.block(door) else {
                continue;
            };
            if !self.state_name(state).ends_with("_door")
                || self.survival.placement.prop(state, "open") != Some("true")
            {
                continue;
            }
            if self.entity_at([door[0], door[1], door[2]])
                || others.iter().any(|(other, _, p)| {
                    *other != id
                        && p[0].floor() as i32 == door[0]
                        && p[1].floor() as i32 == door[1]
                        && p[2].floor() as i32 == door[2]
                })
            {
                continue;
            }
            self.set_door_open(door, false);
            v.door_node = Some(door);
            v.door_cooldown = self.game_time() + 20;
        }
    }
}
