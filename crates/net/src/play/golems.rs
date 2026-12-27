//! Големы и визер из блоков.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `CarvedPumpkinBlock.trySpawnGolem`: сначала снежный голем, затем
    /// железный (медный не реализован).
    pub(super) fn try_spawn_golem(&self, pos: [i32; 3]) {
        if self.try_spawn_snow_golem(pos) {
            return;
        }
        if self.try_spawn_iron_golem(pos) {
            return;
        }
        self.try_spawn_copper_golem(pos);
    }

    /// `CarvedPumpkinBlock.canSpawnGolem`: шаблон голема без установки тыквы.
    pub(super) fn can_spawn_golem(&self, pos: [i32; 3]) -> bool {
        self.can_spawn_snow_golem(pos)
            || self.can_spawn_iron_golem(pos)
            || self.can_spawn_copper_golem(pos)
    }

    /// Снежный голем: тыква на двух блоках снега (`"^"`, `"#"`, `"#"`).
    pub(super) fn can_spawn_snow_golem(&self, [x, y, z]: [i32; 3]) -> bool {
        let at = |p: [i32; 3]| self.block(p).map(|s| self.state_name(s).to_owned());
        let is = |p: [i32; 3], name: &str| at(p).as_deref() == Some(name);
        is([x, y - 1, z], "minecraft:snow_block") && is([x, y - 2, z], "minecraft:snow_block")
    }

    pub(super) fn try_spawn_snow_golem(&self, [x, y, z]: [i32; 3]) -> bool {
        if !self.can_spawn_snow_golem([x, y, z]) {
            return false;
        }
        let cells = [[x, y, z], [x, y - 1, z], [x, y - 2, z]];
        if !self.construct_allowed(crate::mobs::Species::SnowGolem, &cells) {
            return true;
        }
        for p in cells {
            self.set_block(p, AIR);
        }
        let pos = [x as f64 + 0.5, f64::from(y - 2) + 0.05, z as f64 + 0.5];
        if self
            .spawn_mob(
                crate::mobs::Species::SnowGolem,
                pos,
                0.0,
                false,
                Some("TRIGGERED"),
            )
            .is_none()
        {
            return true;
        }
        self.trigger_summoned_entity(pos, crate::mobs::Species::SnowGolem, 5.0);
        true
    }

    /// `CarvedPumpkinBlock.trySpawnGolem`: железный голем из тыквы и блоков
    /// железа. Шаблон `ironGolemFull`: `"~^~"`, `"###"`, `"~#~"` (верхний
    /// центр - тыква, средний ряд из трёх блоков железа и центр снизу).
    pub(super) fn can_spawn_iron_golem(&self, [x, y, z]: [i32; 3]) -> bool {
        let at = |p: [i32; 3]| self.block(p).map(|s| self.state_name(s).to_owned());
        let is = |p: [i32; 3], name: &str| at(p).as_deref() == Some(name);
        let air = |p: [i32; 3]| is(p, "minecraft:air");
        air([x - 1, y, z])
            && air([x + 1, y, z])
            && [[x - 1, y - 1, z], [x, y - 1, z], [x + 1, y - 1, z]]
                .iter()
                .all(|&p| is(p, "minecraft:iron_block"))
            && air([x - 1, y - 2, z])
            && air([x + 1, y - 2, z])
            && is([x, y - 2, z], "minecraft:iron_block")
    }

    pub(super) fn try_spawn_iron_golem(&self, [x, y, z]: [i32; 3]) -> bool {
        if !self.can_spawn_iron_golem([x, y, z]) {
            return false;
        }
        let middle = [[x - 1, y - 1, z], [x, y - 1, z], [x + 1, y - 1, z]];
        let bottom = [x, y - 2, z];
        // `getMatchingBlocks`: весь короб шаблона 3×3.
        let cells: Vec<[i32; 3]> = (0..3)
            .flat_map(|dy| (-1..=1).map(move |dx| [x + dx, y - dy, z]))
            .collect();
        if !self.construct_allowed(crate::mobs::Species::IronGolem, &cells) {
            return true;
        }
        // `clearPatternBlocks`: тыква, средний ряд и нижний центр.
        for p in [[x, y, z], middle[0], middle[1], middle[2], bottom] {
            self.set_block(p, AIR);
        }
        let pos = [x as f64 + 0.5, f64::from(bottom[1]) + 0.05, z as f64 + 0.5];
        if self
            .spawn_mob_with(
                crate::mobs::Species::IronGolem,
                pos,
                0.0,
                false,
                Some("TRIGGERED"),
                |m| m.player_created = true,
            )
            .is_none()
        {
            return true;
        }
        self.trigger_summoned_entity(pos, crate::mobs::Species::IronGolem, 5.0);
        true
    }

    /// Медный голем: тыква на блоке из `#minecraft:copper`; блок заменяется
    /// медным сундуком той же окисленности (`replaceCopperBlockWithChest`).
    pub(super) fn can_spawn_copper_golem(&self, [x, y, z]: [i32; 3]) -> bool {
        self.block([x, y - 1, z])
            .is_some_and(|s| copper_chest_of(self.state_name(s)).is_some())
    }

    pub(super) fn try_spawn_copper_golem(&self, [x, y, z]: [i32; 3]) -> bool {
        let at = |p: [i32; 3]| self.block(p).map(|s| self.state_name(s).to_owned());
        if !self.can_spawn_copper_golem([x, y, z]) {
            return false;
        }
        let Some(chest) = at([x, y - 1, z]).as_deref().and_then(copper_chest_of) else {
            return false;
        };
        let facing = self
            .block([x, y, z])
            .and_then(|s| self.survival.placement.prop(s, "facing"))
            .unwrap_or("north")
            .to_owned();
        if !self.construct_allowed(
            crate::mobs::Species::CopperGolem,
            &[[x, y, z], [x, y - 1, z]],
        ) {
            return true;
        }
        self.set_block([x, y, z], AIR);
        self.set_block([x, y - 1, z], AIR);
        let pos = [x as f64 + 0.5, f64::from(y) + 0.05, z as f64 + 0.5];
        if self
            .spawn_mob(
                crate::mobs::Species::CopperGolem,
                pos,
                0.0,
                false,
                Some("TRIGGERED"),
            )
            .is_none()
        {
            return true;
        }
        self.trigger_summoned_entity(pos, crate::mobs::Species::CopperGolem, 5.0);
        // `CopperChestBlock.getFromCopperBlock`: сундук склеивается с соседним
        // медным сундуком (`type`/`facing`) и берёт меньшую окисленность
        // (`getLeastOxidizedChestOfConnectedBlocks`).
        let base = self
            .survival
            .placement
            .default_state(chest)
            .and_then(|state| self.survival.chests.get(&state).copied());
        let chest_pos = [x, y - 1, z];
        if let Some(base) = base {
            // `chest_placement` выводит `facing` из взгляда: подбираем yaw так,
            // чтобы получить facing тыквы.
            let index = match facing.as_str() {
                "north" => 0.0,
                "east" => 1.0,
                "south" => 2.0,
                _ => 3.0,
            };
            let yaw = index * 90.0;
            let state = self.chest_placement(chest_pos, base, yaw, 1, false);
            if state != 0 {
                self.set_block(chest_pos, state);
                self.link_chest(chest_pos, state);
                return true;
            }
        }
        if let Some(state) = self.survival.placement.default_state(chest) {
            let state = self
                .survival
                .placement
                .with_prop(state, "facing", &facing)
                .unwrap_or(state);
            let state = self
                .survival
                .placement
                .with_prop(state, "type", "single")
                .unwrap_or(state);
            self.set_block([x, y - 1, z], state);
        }
        true
    }

    /// `WitherSkullBlock.canSpawnMob`: под передней клеткой уже лежит основа
    /// ритуала (`###` из `#wither_summon_base_blocks`), сложность не мирная и
    /// до низа мира хватает места. Череп тогда кладётся блоком, а не на голову.
    pub(super) fn can_spawn_wither(&self, [x, y, z]: [i32; 3]) -> bool {
        if self.difficulty() == crate::survival::Difficulty::Peaceful || y < self.min_y() + 2 {
            return false;
        }
        let base = |p: [i32; 3]| {
            matches!(
                self.block(p).map(|s| self.state_name(s)),
                Some("minecraft:soul_sand" | "minecraft:soul_soil")
            )
        };
        let y = y - 1;
        (base([x - 1, y, z]) && base([x, y, z]) && base([x + 1, y, z]))
            || (base([x, y, z - 1]) && base([x, y, z]) && base([x, y, z + 1]))
    }

    /// `WitherSkullBlock.checkSpawn`: три черепа визер-скелета на
    /// `#wither_summon_base_blocks`. Ваниль вызывает проверку при установке
    /// черепа игроком, поэтому хук стоит в ветке размещения блока.
    pub(super) fn try_spawn_wither(&self, pos: [i32; 3]) {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let center = [pos[0] + dx, pos[1], pos[2] + dz];
                if self.wither_pattern(center, [1, 0]) || self.wither_pattern(center, [0, 1]) {
                    return;
                }
            }
        }
    }

    /// Шаблон `"^^^"`, `"###"`, `"~#~"` вдоль оси `axis` (`[1,0]` - x, `[0,1]` - z).
    pub(super) fn wither_pattern(&self, [x, y, z]: [i32; 3], axis: [i32; 2]) -> bool {
        if self.difficulty() == crate::survival::Difficulty::Peaceful {
            return false;
        }
        let at = |p: [i32; 3]| self.block(p).map(|s| self.state_name(s).to_owned());
        let is_skull = |p: [i32; 3]| {
            matches!(
                at(p).as_deref(),
                Some("minecraft:wither_skeleton_skull" | "minecraft:wither_skeleton_wall_skull")
            )
        };
        let is_base = |p: [i32; 3]| {
            matches!(
                at(p).as_deref(),
                Some("minecraft:soul_sand" | "minecraft:soul_soil")
            )
        };
        let air = |p: [i32; 3]| at(p).as_deref() == Some("minecraft:air");
        let step = |k: i32| [x + axis[0] * k, y, z + axis[1] * k];
        if !(is_skull(step(-1)) && is_skull(step(0)) && is_skull(step(1))) {
            return false;
        }
        for k in -1..=1 {
            if !is_base([step(k)[0], y - 1, step(k)[2]]) {
                return false;
            }
        }
        if !air([step(-1)[0], y - 2, step(-1)[2]])
            || !is_base([step(0)[0], y - 2, step(0)[2]])
            || !air([step(1)[0], y - 2, step(1)[2]])
        {
            return false;
        }
        let cells: Vec<[i32; 3]> = (0..3)
            .flat_map(|dy| (-1..=1).map(move |k| [step(k)[0], y - dy, step(k)[2]]))
            .collect();
        if !self.construct_allowed(crate::mobs::Species::Wither, &cells) {
            return true;
        }
        // `clearPatternBlocks`: 3 черепа, 3 основания и центр снизу.
        for k in -1..=1 {
            self.set_block(step(k), AIR);
            self.set_block([step(k)[0], y - 1, step(k)[2]], AIR);
        }
        self.set_block([step(0)[0], y - 2, step(0)[2]], AIR);
        let bottom = [step(0)[0], y - 2, step(0)[2]];
        let pos = [
            f64::from(bottom[0]) + 0.5,
            f64::from(bottom[1]) + 0.55,
            f64::from(bottom[2]) + 0.5,
        ];
        let yaw = if axis[0] != 0 { 0.0 } else { 90.0 };
        let Some(id) = self.spawn_mob(
            crate::mobs::Species::Wither,
            pos,
            yaw,
            false,
            Some("TRIGGERED"),
        ) else {
            return true;
        };
        // `WitherBoss.makeInvulnerable`: 220 тиков с третью здоровья.
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.wither_invul = crate::mobs::WITHER_SPAWN_TICKS;
            e.mob.health = e.mob.max_health() / 3.0;
        }
        self.trigger_summoned_entity(pos, crate::mobs::Species::Wither, 50.0);
        true
    }

    /// `SummonedEntityTrigger`: игроки в кубе 5 блоков вокруг призванной
    /// сущности (`getEntitiesOfClass(ServerPlayer.class, box.inflate(5.0))`).
    pub(super) fn trigger_summoned_entity(
        &self,
        pos: [f64; 3],
        species: crate::mobs::Species,
        radius: f64,
    ) {
        let (width, height) = species.size();
        let dim = self.active_dim();
        let players: Vec<(Uuid, [f64; 3])> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects && p.dimension == dim)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        let target_equipment = |_: &str| -> Option<(String, i32)> { None };
        for (uuid, ppos) in players {
            let overlap = |a0: f64, a1: f64, b0: f64, b1: f64| a0 <= b1 && a1 >= b0;
            let inflate = radius;
            let (gx0, gx1) = (
                pos[0] - width / 2.0 - inflate,
                pos[0] + width / 2.0 + inflate,
            );
            let (gz0, gz1) = (
                pos[2] - width / 2.0 - inflate,
                pos[2] + width / 2.0 + inflate,
            );
            let (gy0, gy1) = (pos[1] - inflate, pos[1] + height + inflate);
            let (px0, px1) = (ppos[0] - 0.3, ppos[0] + 0.3);
            let (pz0, pz1) = (ppos[2] - 0.3, ppos[2] + 0.3);
            let (py0, py1) = (ppos[1], ppos[1] + 1.8);
            if !(overlap(px0, px1, gx0, gx1)
                && overlap(py0, py1, gy0, gy1)
                && overlap(pz0, pz1, gz0, gz1))
            {
                continue;
            }
            let live = self.live.lock().unwrap().get(&uuid).cloned();
            let (slots, selected) = match &live {
                Some(l) => (&l.slots[..], l.selected),
                None => (&[][..], 0),
            };
            self.advancement_summoned_entity(
                uuid,
                species.name(),
                &target_equipment,
                slots,
                selected,
            );
        }
    }
}
