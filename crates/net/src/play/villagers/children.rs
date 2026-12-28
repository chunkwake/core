//! Игры детей: салки и прыжки на кровати.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `JumpOnBed`: малыш идёт к `NEAREST_BED`, прыгает `3 + nextInt(4)` раз
    /// с кулдауном 5 тиков и бросает это после 100 тиков ходьбы.
    pub(super) fn jump_on_bed_step(&self, id: i32, v: &mut Villager) -> Option<([f64; 3], f32)> {
        // `checkExtraStartConditions`: `Mob.isBaby() && nearBed`.
        if v.age >= 0 {
            return None;
        }
        if v.jump_target.is_none() {
            // `start`: `targetBed = NEAREST_BED`, 100 тиков на дорогу,
            // `remainingJumps = 3 + nextInt(4)`, `WalkTarget(bed, speed, 0)`.
            let bed = v.nearest_bed?;
            v.jump_target = Some(bed);
            v.jump_reach = JUMP_ON_BED_REACH;
            v.jump_left = initial_bed_jumps(rand::random());
            v.jump_cooldown = 0;
        }
        let bed = v.jump_target?;
        // `canStillUse`: цель всё ещё `#minecraft:beds`.
        if !self.jumpable_bed_at(bed) {
            self.stop_jump_on_bed(id, v);
            return None;
        }
        let on_bed = self.on_or_over_bed(v.pos);
        // `tiredOfWalking` / `tiredOfJumping`.
        if jump_on_bed_tired(on_bed, v.jump_reach, v.jump_left) {
            self.stop_jump_on_bed(id, v);
            return None;
        }
        // `tick`: на кровати кулдаун тикает и во время прыжка (5 тиков от
        // `JumpControl.jump()`); `onOrOverBed` истинно, пока под ногами кровать.
        if on_bed && v.jump_cooldown > 0 {
            v.jump_cooldown -= 1;
        }
        if v.jump_phase > 0 {
            // Тик прыжка: `LivingEntity.travel` — смещение и гравитация.
            v.jump_phase += 1;
            if v.jump_phase >= bed_jump_land_tick() {
                v.pos[1] = v.jump_base_y;
                v.jump_phase = 0;
                v.airborne = false;
                v.body.settle();
            } else {
                v.pos[1] = v.jump_base_y + bed_jump_offset(v.jump_phase);
                v.airborne = true;
            }
            return Some((v.pos, v.yaw));
        }
        if on_bed {
            if v.jump_cooldown > 0 || !self.on_bed_surface(v.pos) {
                return Some((v.pos, v.yaw));
            }
            // `JumpControl.jump()`: `remainingJumps--`, `cooldown = 5`.
            v.jump_left -= 1;
            v.jump_cooldown = JUMP_ON_BED_COOLDOWN;
            v.jump_base_y = v.pos[1];
            v.jump_phase = 1;
            v.pos[1] = v.jump_base_y + bed_jump_offset(1);
            v.airborne = true;
            return Some((v.pos, v.yaw));
        }
        // `!onOrOverBed`: `remainingTimeToReachBed--` и шаг к кровати
        // (`WalkTarget(bed, speed, close 0)`).
        v.jump_reach -= 1;
        let center = [bed[0] as f64 + 0.5, bed[1] as f64, bed[2] as f64 + 0.5];
        let xz = ((v.pos[0] - center[0]).powi(2) + (v.pos[2] - center[2]).powi(2)).sqrt();
        // В нашей ходьбе кровать непроходима: у самой цели поднимаемся на
        // поверхность, как это делает pathfinder ванили.
        let level = v.body.on_ground && (v.pos[1] - center[1]).abs() < 1.2;
        if xz <= 0.85 && level {
            v.pos = [center[0], center[1] + 0.5625, center[2]];
            v.airborne = false;
            v.body.settle();
            return Some((v.pos, v.yaw));
        }
        self.walk_step(v, [center[0], v.pos[1], center[2]], 0.5)
    }

    /// `JumpOnBed.stop`: сбросить цель и счётчики; в симуляции без физики
    /// ещё и сойти с кровати на свободное место.
    pub(super) fn stop_jump_on_bed(&self, id: i32, v: &mut Villager) {
        if v.jump_phase > 0 {
            v.pos[1] = v.jump_base_y;
            v.jump_phase = 0;
            v.airborne = false;
            v.body.settle();
        }
        if self.on_or_over_bed(v.pos) {
            let feet = [
                v.pos[0].floor() as i32,
                v.pos[1].floor() as i32,
                v.pos[2].floor() as i32,
            ];
            let bed = if self.jumpable_bed_at(feet) {
                feet
            } else {
                [feet[0], feet[1] - 1, feet[2]]
            };
            if let Some(pos) = self.find_stand_up(bed, v.yaw, -1, &[]) {
                v.pos = pos;
            } else if let Some(pos) = self.stand_near(bed, v.pos) {
                v.pos = pos;
            }
            v.sent_pos = play::quantize(v.pos);
            self.hub.send(
                None,
                play::entity_position_sync(
                    self.ids.entity_position_sync,
                    id,
                    v.pos,
                    v.yaw,
                    0.0,
                    true,
                ),
            );
        }
        v.jump_target = None;
        v.jump_reach = 0;
        v.jump_left = 0;
        v.jump_cooldown = 0;
        v.move_target = None;
        v.move_speed = 0.0;
    }

    /// `JumpOnBed.isJumpable`: блок в
    /// `#minecraft:villager_babies_can_jump_on_bed` (`#minecraft:beds`).
    pub(super) fn jumpable_bed_at(&self, p: [i32; 3]) -> bool {
        self.block(p)
            .is_some_and(|s| self.state_name(s).ends_with("_bed"))
    }

    /// `JumpOnBed.onOrOverBed`: блок ног или блок под ногами — кровать.
    pub(super) fn on_or_over_bed(&self, pos: [f64; 3]) -> bool {
        let feet = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.jumpable_bed_at(feet) || self.jumpable_bed_at([feet[0], feet[1] - 1, feet[2]])
    }

    /// `JumpOnBed.onBedSurface`: блок ног — кровать.
    pub(super) fn on_bed_surface(&self, pos: [f64; 3]) -> bool {
        let feet = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.jumpable_bed_at(feet)
    }

    /// `PlayTagWithOtherKids`: раз в 10 тиков малыш либо убегает от того,
    /// кто его догоняет, либо сам догоняет другого малыша (0.6 modifier).
    pub(super) fn play_tag_step(
        &self,
        id: i32,
        v: &mut Villager,
        babies: &[(i32, u128, [f64; 3], Option<u128>)],
    ) -> Option<([f64; 3], f32)> {
        let me = v.uuid.as_u128();
        // `level.getRandom().nextInt(10) != 0` — продолжаем текущую погоню.
        if !rand::random::<u32>().is_multiple_of(10) {
            let target = v.tag_target?;
            let (_, _, pos, _) = babies.iter().find(|(_, u, _, _)| *u == target)?;
            v.yaw = look_yaw(v.pos, *pos);
            return self.walk_step(v, [pos[0], v.pos[1], pos[2]], 0.17);
        }
        // Кто-то гонится за мной — убегаем (`LandRandomPos` 20 x 8).
        let chased = babies
            .iter()
            .any(|(other, _, _, target)| *other != id && *target == Some(me));
        if chased {
            v.tag_target = None;
            if v.move_target.is_none() || v.wander_timer <= 0 {
                v.move_target = self.flee_point(v.pos);
                v.wander_timer = 40;
            }
            v.wander_timer -= 1;
            return self.walk_step(v, v.move_target?, 0.17);
        }
        // Ищем, кого уже догоняют (1..=5 преследователей), иначе любого.
        let mut counts: Vec<(u128, i32)> = Vec::new();
        for (_, _, _, target) in babies {
            if let Some(target) = target {
                match counts.iter_mut().find(|(u, _)| u == target) {
                    Some(entry) => entry.1 += 1,
                    None => counts.push((*target, 1)),
                }
            }
        }
        let candidate = counts
            .iter()
            .filter(|(_, n)| (1..=5).contains(n))
            .min_by_key(|(_, n)| *n)
            .map(|(u, _)| *u)
            .or_else(|| {
                babies
                    .iter()
                    .find(|(other, _, _, _)| *other != id)
                    .map(|(_, u, _, _)| *u)
            })?;
        let (_, _, pos, _) = babies.iter().find(|(_, u, _, _)| *u == candidate)?;
        v.tag_target = Some(candidate);
        v.yaw = look_yaw(v.pos, *pos);
        self.walk_step(v, [pos[0], v.pos[1], pos[2]], 0.17)
    }
}
