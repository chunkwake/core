//! Медный голем носит предметы.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `TransportItemsBetweenContainers`: перенос предметов медным големом.
    pub(super) fn copper_golem_transport_tick(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
        viewed_chests: &FastSet<[i32; 3]>,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) {
        // `Mob.isEffectiveAi`: без ИИ (`NoAI`, наездник, смерть) мозг не
        // тикает — поведение транспорта тоже.
        if m.no_ai || m.ridden || !m.alive() {
            return;
        }
        // `CountDownCooldownTicks` для `TRANSPORT_ITEMS_COOLDOWN_TICKS`.
        if let Some(c) = m.transport_cooldown {
            if c > 0 {
                m.transport_cooldown = Some(c - 1);
            } else {
                m.transport_cooldown = None;
            }
        }
        // `canStillUse`: вне активности поведение остановлено (`stop`).
        if !m.transport_active() {
            self.transport_on_start_travelling(m);
            m.nav.can_path_to_targets_below_surface = false;
            return;
        }
        // `start()`: путь ищется без `findSurfacePosition`.
        m.nav.can_path_to_targets_below_surface = true;
        let changed =
            self.transport_update_invalid_target(m, w, world, senses.difficulty, sitting_cats);
        if m.transport_target.is_none() {
            self.transport_on_start_travelling(m);
            m.nav.can_path_to_targets_below_surface = false;
            return;
        }
        if changed {
            return;
        }
        if m.transport_state == mb::TRANSPORT_QUEUING {
            self.transport_on_queuing_for_target(m, w, world, senses, viewed_chests);
        }
        if m.transport_state == mb::TRANSPORT_TRAVELLING {
            self.transport_on_travel_to_target(m, w, world, senses, viewed_chests);
        }
        if m.transport_state == mb::TRANSPORT_INTERACTING {
            self.transport_on_reached_target(m, w);
        }
    }

    pub(super) fn transport_on_start_travelling(&self, m: &mut Mob) {
        self.transport_clear_opened_chest(m);
        m.golem_state = mb::GOLEM_STATE_IDLE;
        m.transport_state = mb::TRANSPORT_TRAVELLING;
        m.transport_interaction = mb::TRANSPORT_INTERACT_NONE;
        m.transport_ticks = 0;
    }

    pub(super) fn transport_clear_opened_chest(&self, m: &mut Mob) {
        if let Some(pos) = m.opened_chest_pos.take() {
            m.transport_ops
                .push(mb::TransportOp::Close { uuid: m.uuid, pos });
        }
    }

    pub(super) fn transport_stop_targeting_current_target(&self, m: &mut Mob) {
        m.transport_ticks = 0;
        m.transport_target = None;
        m.nav.stop();
    }

    pub(super) fn transport_clear_memories_after_matching_target_found(&self, m: &mut Mob) {
        self.transport_stop_targeting_current_target(m);
        m.transport_visited = None;
        m.transport_unreachable = None;
    }

    pub(super) fn transport_enter_cooldown(&self, m: &mut Mob) {
        self.transport_stop_targeting_current_target(m);
        m.transport_cooldown = Some(TRANSPORT_IDLE_COOLDOWN);
        m.transport_visited = None;
        m.transport_unreachable = None;
    }

    pub(super) fn transport_live_memory(
        memory: &Option<(Vec<[i32; 3]>, u32)>,
        tick: u32,
    ) -> Vec<[i32; 3]> {
        match memory {
            Some((positions, expiry)) if tick.wrapping_sub(*expiry) as i32 <= 0 => {
                positions.clone()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn transport_set_visited_block_pos(&self, m: &mut Mob, pos: [i32; 3]) {
        let tick = m.tick_count;
        let mut visited = Self::transport_live_memory(&m.transport_visited, tick);
        if !visited.contains(&pos) {
            visited.push(pos);
        }
        if visited.len() > TRANSPORT_MAX_VISITED {
            self.transport_enter_cooldown(m);
        } else {
            let expiry = tick.wrapping_add(TRANSPORT_MEMORY_TIME);
            m.transport_visited = Some((visited, expiry));
        }
    }

    pub(super) fn transport_mark_visited_unreachable(&self, m: &mut Mob, pos: [i32; 3]) {
        let tick = m.tick_count;
        let mut visited = Self::transport_live_memory(&m.transport_visited, tick);
        visited.retain(|p| *p != pos);
        let mut unreachable = Self::transport_live_memory(&m.transport_unreachable, tick);
        if !unreachable.contains(&pos) {
            unreachable.push(pos);
        }
        if unreachable.len() > TRANSPORT_MAX_UNREACHABLE {
            self.transport_enter_cooldown(m);
        } else {
            let expiry = tick.wrapping_add(TRANSPORT_MEMORY_TIME);
            m.transport_visited = Some((visited, expiry));
            m.transport_unreachable = Some((unreachable, expiry));
        }
    }

    pub(super) fn transport_chest_at(
        &self,
        w: &WorldView<'_>,
        pos: [i32; 3],
    ) -> Option<ChestState> {
        self.survival.chests.get(&w.block(pos)?).copied()
    }

    pub(super) fn transport_chest_partner(
        &self,
        w: &WorldView<'_>,
        pos: [i32; 3],
    ) -> Option<([i32; 3], bool)> {
        let c = self
            .transport_chest_at(w, pos)
            .filter(|c| c.kind != CHEST_SINGLE)?;
        let other = offset(pos, c.connected());
        let o = self.transport_chest_at(w, other)?;
        (o.same_family(c) && o.facing == c.facing && o.kind == 3 - c.kind)
            .then_some((other, c.kind == CHEST_RIGHT))
    }

    pub(super) fn transport_container_positions(
        &self,
        w: &WorldView<'_>,
        pos: [i32; 3],
    ) -> Vec<[i32; 3]> {
        match self.transport_chest_partner(w, pos) {
            Some((partner, clicked_right)) => {
                if clicked_right {
                    vec![pos, partner]
                } else {
                    vec![partner, pos]
                }
            }
            None => vec![pos],
        }
    }

    pub(super) fn transport_container_items(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Vec<Slot> {
        let size = w
            .block(pos)
            .map_or(27, |s| container_size(self.state_name(s)));
        let mut slots = vec![None; size];
        let Some(be) = w.block_entity_at(pos) else {
            return slots;
        };
        for t in be.nbt.get("Items").and_then(Tag::as_list).unwrap_or(&[]) {
            let Some(c) = t.as_compound() else { continue };
            let slot = c.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
            if let Some(dst) = slots.get_mut(slot.max(0) as usize).filter(|_| slot >= 0) {
                *dst = crate::stack_nbt::from_nbt(c, |n| self.item_id(n));
            }
        }
        slots
    }

    pub(super) fn transport_container_slots(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Vec<Slot> {
        self.transport_container_positions(w, pos)
            .into_iter()
            .flat_map(|part| self.transport_container_items(w, part))
            .collect()
    }

    pub(super) fn transport_try_create_target(
        &self,
        w: &WorldView<'_>,
        pos: [i32; 3],
    ) -> Option<mb::TransportTarget> {
        let state = w.block(pos)?;
        let be = w.block_entity_at(pos)?;
        if container_entity(self.state_name(state)) != Some(be.id.as_str()) {
            return None;
        }
        if let Some(c) = self.survival.chests.get(&state).copied()
            && c.kind != CHEST_SINGLE
        {
            let partner = self.transport_chest_partner(w, pos)?;
            let other_be = w.block_entity_at(partner.0)?;
            let other_state = w.block(partner.0)?;
            if container_entity(self.state_name(other_state)) != Some(other_be.id.as_str()) {
                return None;
            }
        }
        Some(mb::TransportTarget { pos, state })
    }

    pub(super) fn transport_is_wanted_block(&self, m: &Mob, state: u32) -> bool {
        let name = self.state_name(state);
        if m.item(0).is_none() {
            is_copper_chest(name)
        } else {
            matches!(name, "minecraft:chest" | "minecraft:trapped_chest")
        }
    }

    pub(super) fn transport_target_has_not_changed(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) -> bool {
        let Some(be) = w.block_entity_at(target.pos) else {
            return false;
        };
        container_entity(self.state_name(target.state)) == Some(be.id.as_str())
    }

    pub(super) fn transport_is_container_locked(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) -> bool {
        w.block_entity_at(target.pos)
            .and_then(|be| be.nbt.get("lock"))
            .and_then(Tag::as_compound)
            .is_some()
    }

    pub(super) fn transport_is_target_blocked(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        let above = [target.pos[0], target.pos[1] + 1, target.pos[2]];
        if w.block(above)
            .is_some_and(|s| mb::full_block(self.shape_at(Some(s), above)))
        {
            return true;
        }
        Self::transport_cat_blocks(target.pos, sitting_cats)
    }

    pub(super) fn transport_connected_targets(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) -> Vec<mb::TransportTarget> {
        let mut out = vec![*target];
        if let Some(c) = self.survival.chests.get(&target.state).copied()
            && c.kind != CHEST_SINGLE
            && let Some(other) =
                self.transport_try_create_target(w, offset(target.pos, c.connected()))
        {
            out.push(other);
        }
        out
    }

    pub(super) fn transport_is_position_already_visited(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
        visited: &[[i32; 3]],
        unreachable: &[[i32; 3]],
    ) -> bool {
        self.transport_connected_targets(w, target)
            .iter()
            .any(|t| visited.contains(&t.pos) || unreachable.contains(&t.pos))
    }

    pub(super) fn transport_get_target(
        &self,
        m: &Mob,
        w: &WorldView<'_>,
    ) -> Option<mb::TransportTarget> {
        let horizontal = if m.passenger {
            1
        } else {
            TRANSPORT_SEARCH_HORIZONTAL
        };
        let vertical = if m.passenger {
            1
        } else {
            TRANSPORT_SEARCH_VERTICAL
        };
        let base = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let lo = [
            f64::from(base[0] - horizontal),
            f64::from(base[1] - vertical),
            f64::from(base[2] - horizontal),
        ];
        let hi = [
            f64::from(base[0] + 1 + horizontal),
            f64::from(base[1] + 1 + vertical),
            f64::from(base[2] + 1 + horizontal),
        ];
        let in_area = |p: [i32; 3]| {
            let x = f64::from(p[0]);
            let y = f64::from(p[1]);
            let z = f64::from(p[2]);
            x >= lo[0] && x < hi[0] && y >= lo[1] && y < hi[1] && z >= lo[2] && z < hi[2]
        };
        let tick = m.tick_count;
        let visited = Self::transport_live_memory(&m.transport_visited, tick);
        let unreachable = Self::transport_live_memory(&m.transport_unreachable, tick);
        let chunk_x = base[0] >> 4;
        let chunk_z = base[2] >> 4;
        let radius = horizontal.div_euclid(16) + 1;
        let mut best: Option<(mb::TransportTarget, f64)> = None;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                w.for_each_block_entity_in_chunk(chunk_x + dx, chunk_z + dz, |pos, be| {
                    if be.id != "minecraft:chest" && be.id != "minecraft:trapped_chest" {
                        return;
                    }
                    let d = (f64::from(pos[0]) + 0.5 - m.pos[0]).powi(2)
                        + (f64::from(pos[1]) + 0.5 - m.pos[1]).powi(2)
                        + (f64::from(pos[2]) + 0.5 - m.pos[2]).powi(2);
                    if best.as_ref().is_some_and(|(_, bd)| d >= *bd) || !in_area(pos) {
                        return;
                    }
                    let Some(target) = self.transport_try_create_target(w, pos) else {
                        return;
                    };
                    if !self.transport_is_wanted_block(m, target.state)
                        || self.transport_is_position_already_visited(
                            w,
                            &target,
                            &visited,
                            &unreachable,
                        )
                        || self.transport_is_container_locked(w, &target)
                    {
                        return;
                    }
                    best = Some((target, d));
                });
            }
        }
        best.map(|(t, _)| t)
    }

    pub(super) fn transport_update_invalid_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        difficulty: u8,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        if self.transport_has_valid_target(m, w, world, difficulty, sitting_cats) {
            return false;
        }
        self.transport_stop_targeting_current_target(m);
        if let Some(target) = self.transport_get_target(m, w) {
            m.transport_target = Some(target);
            self.transport_on_start_travelling(m);
            self.transport_set_visited_block_pos(m, target.pos);
            true
        } else {
            self.transport_enter_cooldown(m);
            true
        }
    }

    pub(super) fn transport_has_valid_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        difficulty: u8,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        let Some(target) = m.transport_target else {
            return false;
        };
        let valid = self.transport_is_wanted_block(m, target.state)
            && self.transport_target_has_not_changed(w, &target);
        if !valid {
            return false;
        }
        if self.transport_is_target_blocked(w, &target, sitting_cats) {
            return false;
        }
        if m.transport_state != mb::TRANSPORT_TRAVELLING {
            return true;
        }
        if self.transport_has_valid_travelling_path(m, w, world, difficulty, &target) {
            return true;
        }
        self.transport_mark_visited_unreachable(m, target.pos);
        false
    }

    pub(super) fn transport_position_to_reach(m: &Mob, path: Option<&mb::path::Path>) -> [f64; 3] {
        let base = path.and_then(|p| p.end()).map_or(m.pos, |e| {
            [
                f64::from(e[0]) + 0.5,
                f64::from(e[1]),
                f64::from(e[2]) + 0.5,
            ]
        });
        [base[0], base[1] + m.size().1 / 2.0, base[2]]
    }

    pub(super) fn transport_interaction_range(m: &Mob) -> f64 {
        if m.nav.path.as_ref().is_some_and(|p| p.is_done()) {
            TRANSPORT_INTERACT_PATH_DISTANCE
        } else {
            TRANSPORT_INTERACT_DISTANCE
        }
    }

    pub(super) fn transport_has_valid_travelling_path(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        difficulty: u8,
        target: &mb::TransportTarget,
    ) -> bool {
        let path = if m.nav.path.is_some() {
            m.nav.path.clone()
        } else {
            let in_water = (world.water)([
                m.pos[0].floor() as i32,
                (m.pos[1] + 0.1).floor() as i32,
                m.pos[2].floor() as i32,
            ]);
            let follow = m.species.follow_range();
            let walk = mb::walker(m, world, difficulty, in_water);
            m.nav.create_path(world, &walk, target.pos, 0, follow)
        };
        let reach = Self::transport_position_to_reach(m, path.as_ref());
        let within = self.transport_is_within_target_distance(
            Self::transport_interaction_range(m),
            target,
            m,
            reach,
        );
        (path.is_none() && !within)
            || (within && self.transport_can_see_any_target_side(target, w, reach))
    }

    pub(super) fn transport_shape_bounds(boxes: &[[f64; 6]]) -> [f64; 6] {
        if boxes.is_empty() {
            return [0.0; 6];
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for b in boxes {
            for i in 0..3 {
                lo[i] = lo[i].min(b[i]);
                hi[i] = hi[i].max(b[i + 3]);
            }
        }
        [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
    }

    pub(super) fn transport_is_within_target_distance(
        &self,
        d: f64,
        target: &mb::TransportTarget,
        m: &Mob,
        center: [f64; 3],
    ) -> bool {
        let (width, height) = m.size();
        let mob_lo = [
            center[0] - width / 2.0,
            center[1] - height / 2.0,
            center[2] - width / 2.0,
        ];
        let mob_hi = [
            center[0] + width / 2.0,
            center[1] + height / 2.0,
            center[2] + width / 2.0,
        ];
        let bounds = Self::transport_shape_bounds(self.shape_at(Some(target.state), target.pos));
        let tx = f64::from(target.pos[0]);
        let ty = f64::from(target.pos[1]);
        let tz = f64::from(target.pos[2]);
        let tgt_lo = [bounds[0] - d + tx, bounds[1] - 0.5 + ty, bounds[2] - d + tz];
        let tgt_hi = [bounds[3] + d + tx, bounds[4] + 0.5 + ty, bounds[5] + d + tz];
        mob_lo[0] < tgt_hi[0]
            && mob_hi[0] > tgt_lo[0]
            && mob_lo[1] < tgt_hi[1]
            && mob_hi[1] > tgt_lo[1]
            && mob_lo[2] < tgt_hi[2]
            && mob_hi[2] > tgt_lo[2]
    }

    pub(super) fn transport_ray_box(
        from: [f64; 3],
        dir: [f64; 3],
        min: [f64; 3],
        max: [f64; 3],
    ) -> bool {
        let mut tmin = 0.0f64;
        let mut tmax = 1.0f64;
        for axis in 0..3 {
            if dir[axis].abs() < 1e-12 {
                if from[axis] < min[axis] || from[axis] > max[axis] {
                    return false;
                }
            } else {
                let inv = 1.0 / dir[axis];
                let mut t1 = (min[axis] - from[axis]) * inv;
                let mut t2 = (max[axis] - from[axis]) * inv;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax + 1e-9 {
                    return false;
                }
            }
        }
        tmax >= -1e-9 && tmin <= 1.0 + 1e-9
    }

    pub(super) fn transport_can_see_any_target_side(
        &self,
        target: &mb::TransportTarget,
        w: &WorldView<'_>,
        from: [f64; 3],
    ) -> bool {
        const DIRS: [[i32; 3]; 6] = [
            [0, -1, 0],
            [0, 1, 0],
            [0, 0, -1],
            [0, 0, 1],
            [-1, 0, 0],
            [1, 0, 0],
        ];
        let center = [
            f64::from(target.pos[0]) + 0.5,
            f64::from(target.pos[1]) + 0.5,
            f64::from(target.pos[2]) + 0.5,
        ];
        for d in DIRS {
            let to = [
                center[0] + 0.5 * f64::from(d[0]),
                center[1] + 0.5 * f64::from(d[1]),
                center[2] + 0.5 * f64::from(d[2]),
            ];
            if self.transport_clip(w, from, to) == Some(target.pos) {
                return true;
            }
        }
        false
    }

    pub(super) fn transport_clip(
        &self,
        w: &WorldView<'_>,
        from: [f64; 3],
        to: [f64; 3],
    ) -> Option<[i32; 3]> {
        let dir = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        if dir.iter().all(|v| v.abs() < 1e-12) {
            return None;
        }
        let hit = |cell: [i32; 3]| {
            self.shape_at(w.block(cell), cell).iter().any(|b| {
                let min = [
                    f64::from(cell[0]) + b[0],
                    f64::from(cell[1]) + b[1],
                    f64::from(cell[2]) + b[2],
                ];
                let max = [
                    f64::from(cell[0]) + b[3],
                    f64::from(cell[1]) + b[4],
                    f64::from(cell[2]) + b[5],
                ];
                Self::transport_ray_box(from, dir, min, max)
            })
        };
        crate::fluids::trace(from, dir, 1.0 + 1e-9, hit).map(|(p, _)| p)
    }

    pub(super) fn transport_is_another_mob_interacting_with_target(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
        viewed_chests: &FastSet<[i32; 3]>,
    ) -> bool {
        self.transport_connected_targets(w, target).iter().any(|t| {
            w.block_entity_at(t.pos).is_some_and(|be| {
                matches!(
                    be.id.as_str(),
                    "minecraft:chest" | "minecraft:trapped_chest"
                ) && viewed_chests.contains(&t.pos)
            })
        })
    }

    pub(super) fn transport_center_pos(m: &Mob) -> [f64; 3] {
        [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]]
    }

    pub(super) fn transport_stop_in_place(m: &mut Mob) {
        m.nav.stop();
        m.xxa = 0.0;
        m.yya = 0.0;
        m.set_speed(0.0);
        m.vel[0] = 0.0;
        m.vel[2] = 0.0;
    }

    pub(super) fn transport_walk_towards_target(
        &self,
        m: &mut Mob,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
    ) {
        let Some(target) = m.transport_target else {
            return;
        };
        let center = [
            f64::from(target.pos[0]) + 0.5,
            f64::from(target.pos[1]) + 0.5,
            f64::from(target.pos[2]) + 0.5,
        ];
        {
            let mut ctx = mb::goals::Ctx {
                w: world,
                s: senses,
            };
            mb::goals::move_to(m, &mut ctx, center, 0, 1.0);
        }
        m.look_ctl.look(center);
    }

    pub(super) fn transport_on_queuing_for_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
        viewed_chests: &FastSet<[i32; 3]>,
    ) {
        let Some(target) = m.transport_target else {
            return;
        };
        if !self.transport_is_another_mob_interacting_with_target(w, &target, viewed_chests) {
            m.transport_state = mb::TRANSPORT_TRAVELLING;
            self.transport_walk_towards_target(m, world, senses);
        }
    }

    pub(super) fn transport_on_travel_to_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
        viewed_chests: &FastSet<[i32; 3]>,
    ) {
        let Some(target) = m.transport_target else {
            return;
        };
        let center = Self::transport_center_pos(m);
        if self.transport_is_within_target_distance(TRANSPORT_QUEUING_DISTANCE, &target, m, center)
            && self.transport_is_another_mob_interacting_with_target(w, &target, viewed_chests)
        {
            Self::transport_stop_in_place(m);
            m.transport_state = mb::TRANSPORT_QUEUING;
        } else if self.transport_is_within_target_distance(
            Self::transport_interaction_range(m),
            &target,
            m,
            center,
        ) {
            self.transport_start_on_reached_target_interaction(m, w, &target);
        } else {
            self.transport_walk_towards_target(m, world, senses);
        }
    }

    pub(super) fn transport_interaction_for(hand: Option<Stack>, slots: &[Slot]) -> u8 {
        if hand.is_none() {
            if slots.iter().any(Option::is_some) {
                mb::TRANSPORT_INTERACT_PICKUP_ITEM
            } else {
                mb::TRANSPORT_INTERACT_PICKUP_NO_ITEM
            }
        } else if slots.iter().all(Option::is_none)
            || slots
                .iter()
                .flatten()
                .any(|s| hand.is_some_and(|h| s.item == h.item))
        {
            mb::TRANSPORT_INTERACT_PLACE_ITEM
        } else {
            mb::TRANSPORT_INTERACT_PLACE_NO_ITEM
        }
    }

    pub(super) fn transport_pick_first(slots: &mut [Slot]) -> Option<Stack> {
        let (index, stack) = slots
            .iter()
            .enumerate()
            .find_map(|(i, s)| s.map(|s| (i, s)))?;
        let n = stack.count.min(TRANSPORT_MAX_STACK);
        let rest = stack.count - n;
        slots[index] = (rest > 0).then_some(Stack {
            count: rest,
            ..stack
        });
        Some(Stack { count: n, ..stack })
    }

    pub(super) fn transport_put_hand_in_slots(
        slots: &mut [Slot],
        hand: Stack,
        max_stack: impl Fn(i32) -> i32,
    ) -> Option<Stack> {
        let mut hand = hand;
        for slot in slots.iter_mut() {
            if slot.is_none() {
                *slot = Some(hand);
                return None;
            }
            if let Some(existing) = slot.as_mut()
                && existing.same_kind(&hand)
            {
                let max = max_stack(existing.item);
                if existing.count < max {
                    let space = max - existing.count;
                    let take = space.min(hand.count);
                    existing.count += take;
                    hand.count -= take;
                    if hand.count <= 0 {
                        return None;
                    }
                }
            }
        }
        Some(hand)
    }

    pub(super) fn transport_cat_blocks(
        pos: [i32; 3],
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        let lo = [
            f64::from(pos[0]),
            f64::from(pos[1]) + 1.0,
            f64::from(pos[2]),
        ];
        let hi = [lo[0] + 1.0, lo[1] + 1.0, lo[2] + 1.0];
        sitting_cats.iter().any(|&(cat, width, height)| {
            let clo = [cat[0] - width / 2.0, cat[1], cat[2] - width / 2.0];
            let chi = [cat[0] + width / 2.0, cat[1] + height, cat[2] + width / 2.0];
            clo[0] < hi[0]
                && chi[0] > lo[0]
                && clo[1] < hi[1]
                && chi[1] > lo[1]
                && clo[2] < hi[2]
                && chi[2] > lo[2]
        })
    }

    pub(super) fn transport_start_on_reached_target_interaction(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) {
        let slots = self.transport_container_slots(w, target.pos);
        m.transport_interaction = Self::transport_interaction_for(m.item(0), &slots);
        m.transport_state = mb::TRANSPORT_INTERACTING;
    }

    pub(super) fn transport_on_reached_target(&self, m: &mut Mob, w: &WorldView<'_>) {
        let Some(target) = m.transport_target else {
            return;
        };
        let center = Self::transport_center_pos(m);
        if !self.transport_is_within_target_distance(
            TRANSPORT_CONTINUE_INTERACT_DISTANCE,
            &target,
            m,
            center,
        ) {
            self.transport_on_start_travelling(m);
            return;
        }
        m.transport_ticks += 1;
        self.transport_on_target_interaction(m, &target);
        if m.transport_ticks >= TRANSPORT_TARGET_INTERACTION_TIME {
            self.transport_do_reached_target_interaction(m, w, &target);
            self.transport_on_start_travelling(m);
        }
    }

    pub(super) fn transport_on_target_interaction(
        &self,
        m: &mut Mob,
        target: &mb::TransportTarget,
    ) {
        let center = [
            f64::from(target.pos[0]) + 0.5,
            f64::from(target.pos[1]) + 0.5,
            f64::from(target.pos[2]) + 0.5,
        ];
        m.look_ctl.look(center);
        Self::transport_stop_in_place(m);
        if m.transport_interaction == mb::TRANSPORT_INTERACT_NONE {
            return;
        }
        let (golem_state, sound) = match m.transport_interaction {
            mb::TRANSPORT_INTERACT_PICKUP_ITEM => (
                mb::GOLEM_STATE_GETTING_ITEM,
                "minecraft:entity.copper_golem.no_item_get",
            ),
            mb::TRANSPORT_INTERACT_PICKUP_NO_ITEM => (
                mb::GOLEM_STATE_GETTING_NO_ITEM,
                "minecraft:entity.copper_golem.no_item_no_get",
            ),
            mb::TRANSPORT_INTERACT_PLACE_ITEM => (
                mb::GOLEM_STATE_DROPPING_ITEM,
                "minecraft:entity.copper_golem.item_drop",
            ),
            mb::TRANSPORT_INTERACT_PLACE_NO_ITEM => (
                mb::GOLEM_STATE_DROPPING_NO_ITEM,
                "minecraft:entity.copper_golem.item_no_drop",
            ),
            _ => return,
        };
        if m.transport_ticks == 1 {
            m.transport_ops.push(mb::TransportOp::Open {
                uuid: m.uuid,
                pos: target.pos,
            });
            m.opened_chest_pos = Some(target.pos);
            m.golem_state = golem_state;
        }
        if m.transport_ticks == 9 {
            m.transport_ops
                .push(mb::TransportOp::Sound { sound, pos: m.pos });
        }
        if m.transport_ticks == 60 {
            self.transport_clear_opened_chest(m);
        }
    }

    pub(super) fn transport_do_reached_target_interaction(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) {
        let slots = self.transport_container_slots(w, target.pos);
        match Self::transport_interaction_for(m.item(0), &slots) {
            mb::TRANSPORT_INTERACT_PICKUP_ITEM => {
                self.transport_pick_up_items(m, target, slots);
            }
            mb::TRANSPORT_INTERACT_PLACE_ITEM => {
                self.transport_put_down_item(m, target, slots);
            }
            _ => self.transport_stop_targeting_current_target(m),
        }
    }

    pub(super) fn transport_pick_up_items(
        &self,
        m: &mut Mob,
        target: &mb::TransportTarget,
        mut slots: Vec<Slot>,
    ) {
        let Some(picked) = Self::transport_pick_first(&mut slots) else {
            return;
        };
        m.set_item(0, Some(picked));
        m.drop_chances[0] = 2.0;
        m.transport_ops.push(mb::TransportOp::Save {
            pos: target.pos,
            slots,
        });
        self.transport_clear_memories_after_matching_target_found(m);
    }

    pub(super) fn transport_put_down_item(
        &self,
        m: &mut Mob,
        target: &mb::TransportTarget,
        mut slots: Vec<Slot>,
    ) {
        let Some(hand) = m.item(0) else {
            self.transport_stop_targeting_current_target(m);
            return;
        };
        let remainder =
            Self::transport_put_hand_in_slots(&mut slots, hand, |item| self.max_stack(item));
        m.set_item(0, remainder);
        m.transport_ops.push(mb::TransportOp::Save {
            pos: target.pos,
            slots,
        });
        if remainder.is_none() {
            self.transport_clear_memories_after_matching_target_found(m);
        } else {
            self.transport_stop_targeting_current_target(m);
        }
    }

    /// Применяет накопленные `TransportOp` после выхода из `with_world`.
    pub(super) fn apply_copper_transport_ops(&self, ops: Vec<mb::TransportOp>) {
        for op in ops {
            match op {
                mb::TransportOp::Open { uuid, pos } => {
                    let positions = self.container_positions(pos);
                    for (part, n) in self.container_viewers(Uuid::from_u128(uuid), &positions, true)
                    {
                        self.show_container(part, n, true);
                    }
                }
                mb::TransportOp::Close { uuid, .. } => {
                    self.release_viewer(Uuid::from_u128(uuid));
                }
                mb::TransportOp::Save { pos, slots } => {
                    self.set_container_slots_for_block(pos, &slots);
                }
                mb::TransportOp::Sound { sound, pos } => {
                    self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                }
            }
        }
    }
}

pub(super) const TRANSPORT_TARGET_INTERACTION_TIME: i32 = 60;

pub(super) const TRANSPORT_MEMORY_TIME: u32 = 6000;

pub(super) const TRANSPORT_MAX_STACK: i32 = 16;

pub(super) const TRANSPORT_MAX_VISITED: usize = 10;

pub(super) const TRANSPORT_MAX_UNREACHABLE: usize = 50;

pub(super) const TRANSPORT_IDLE_COOLDOWN: i32 = 140;

pub(super) const TRANSPORT_QUEUING_DISTANCE: f64 = 3.0;

pub(super) const TRANSPORT_INTERACT_DISTANCE: f64 = 0.5;

pub(super) const TRANSPORT_INTERACT_PATH_DISTANCE: f64 = 1.0;

pub(super) const TRANSPORT_CONTINUE_INTERACT_DISTANCE: f64 = 2.0;

pub(super) const TRANSPORT_SEARCH_HORIZONTAL: i32 = 32;

pub(super) const TRANSPORT_SEARCH_VERTICAL: i32 = 8;
