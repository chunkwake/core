//! Рост растений, почва, костная мука.

use super::*;

/// Итог случайного тика дёрна или мицелия.
pub(super) enum Soil {
    /// Света нет: блок становится землёй.
    Dirt,
    Keep,
    /// Куда распространиться: клетка и блок над ней.
    Spread([Option<([i32; 3], u32)>; 4]),
}

pub(super) fn spreads_as_soil(name: &str) -> bool {
    matches!(name, "minecraft:grass_block" | "minecraft:mycelium")
}

#[own_unit]
impl PlayPlan {
    pub(super) fn tick_plant(&self, pos: [i32; 3], state: u32) {
        let name = self.state_name(state);
        let pl = &self.survival.placement;
        if matches!(
            name,
            "minecraft:open_eyeblossom" | "minecraft:closed_eyeblossom"
        ) {
            self.eyeblossom_tick(pos, state, true);
            return;
        }
        if matches!(name, "minecraft:snow" | "minecraft:ice") {
            let block_light = self.with_world(|w| w.block_light_at(pos).unwrap_or(0));
            if block_light > 11 {
                if name == "minecraft:snow" {
                    self.fade_block(pos, AIR);
                } else if let Some(&water) = self.survival.block_defaults.get("minecraft:water") {
                    self.fade_block(pos, water);
                }
            }
            return;
        }
        if matches!(
            name,
            "minecraft:farmland" | "minecraft:grass_block" | "minecraft:mycelium"
        ) {
            self.tick_soil(pos, state);
            return;
        }
        if let Some(wood) = crate::plants::tree_wood(name) {
            if rand::random::<u8>().is_multiple_of(7) {
                self.tick_sapling(pos, state, wood);
            }
            return;
        }
        if matches!(name, "minecraft:cave_vines" | "minecraft:cave_vines_plant")
            && pl.prop(state, "berries") == Some("false")
            && rand::random::<u32>().is_multiple_of(11)
        {
            if let Some(ripe) = pl.with_prop(state, "berries", "true") {
                self.grow_block(pos, ripe);
            }
            return;
        }
        if name == "minecraft:cave_vines_plant" {
            return;
        }
        if let Some((stem, dy)) = crate::plants::climbing_tip(name) {
            self.tick_climbing_plant(pos, state, stem, dy);
            return;
        }
        if matches!(name, "minecraft:bamboo" | "minecraft:bamboo_sapling") {
            self.tick_bamboo(pos, state);
            return;
        }
        if matches!(name, "minecraft:brown_mushroom" | "minecraft:red_mushroom") {
            self.tick_mushroom(pos, state);
            return;
        }
        if name == "minecraft:vine" {
            self.tick_vine(pos, state);
            return;
        }
        if name == "minecraft:chorus_flower" {
            self.tick_chorus_flower(pos, state);
            return;
        }
        if name == "minecraft:pointed_dripstone" {
            self.tick_pointed_dripstone(pos, state);
            return;
        }
        if matches!(name, "minecraft:crimson_nylium" | "minecraft:warped_nylium") {
            self.tick_nylium(pos);
            return;
        }
        let Some(max_age) = crate::plants::age_limit(name) else {
            return;
        };
        let age = pl
            .prop(state, "age")
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or(0);
        let above = [pos[0], pos[1] + 1, pos[2]];
        if matches!(name, "minecraft:cactus" | "minecraft:sugar_cane") {
            if !self
                .block(above)
                .is_some_and(|block| self.state_name(block).ends_with("air"))
            {
                return;
            }
            let mut height = 1;
            while height < 4
                && self
                    .block([pos[0], pos[1] - height, pos[2]])
                    .is_some_and(|block| self.state_name(block) == name)
            {
                height += 1;
            }
            // Высокий кактус не растёт, но доживает до цветка; тростник стоит.
            let cactus = name == "minecraft:cactus";
            if height >= 3 && (!cactus || age == max_age) {
                return;
            }
            if cactus && age == 8 {
                let sup = &pl.support;
                let at = |q: [i32; 3]| self.block(q).unwrap_or(AIR);
                let chance = if height >= 3 { 0.25 } else { 0.1 };
                if sup.survives(pl, state, above, &at)
                    && rand::random::<f64>() <= chance
                    && let Some(&flower) =
                        self.survival.block_defaults.get("minecraft:cactus_flower")
                {
                    self.grow_block(above, flower);
                }
            }
            if age == max_age {
                if let Some(&new) = self.survival.block_defaults.get(name) {
                    if !self.grow_block(above, new) {
                        return;
                    }
                    if let Some(reset) = pl.with_prop(state, "age", "0") {
                        self.set_block(pos, reset);
                    }
                }
            } else if let Some(next) = pl.with_prop(state, "age", &(age + 1).to_string()) {
                self.grow_block(pos, next);
            }
            return;
        }
        // `TorchflowerCropBlock.randomTick`: треть тиков пропускает.
        if name == "minecraft:torchflower_crop" && rand::random::<u32>().is_multiple_of(3) {
            return;
        }
        let light = self.with_world(|world| world.max_light_at(above));
        if !matches!(name, "minecraft:nether_wart" | "minecraft:cocoa") && light < 9 {
            return;
        }
        if matches!(name, "minecraft:pumpkin_stem" | "minecraft:melon_stem") && age == max_age {
            if !rand::random::<u32>().is_multiple_of(self.crop_growth_denominator(pos)) {
                return;
            }
            let direction = rand::random::<u8>() % 4;
            let target = offset(pos, direction);
            let below = [target[0], target[1] - 1, target[2]];
            if self
                .block(target)
                .is_some_and(|block| self.state_name(block) == "minecraft:air")
                && self.block(below).is_some_and(|block| {
                    matches!(
                        self.state_name(block),
                        "minecraft:farmland"
                            | "minecraft:dirt"
                            | "minecraft:grass_block"
                            | "minecraft:coarse_dirt"
                    )
                })
            {
                let fruit = if name == "minecraft:pumpkin_stem" {
                    "minecraft:pumpkin"
                } else {
                    "minecraft:melon"
                };
                if let Some(&new) = self.survival.block_defaults.get(fruit)
                    && !self.grow_block(target, new)
                {
                    return;
                }
                let attached = if name == "minecraft:pumpkin_stem" {
                    "minecraft:attached_pumpkin_stem"
                } else {
                    "minecraft:attached_melon_stem"
                };
                if let Some(&new) = self.survival.block_defaults.get(attached) {
                    let face = ["north", "east", "south", "west"][direction as usize];
                    self.set_block(pos, pl.with_prop(new, "facing", face).unwrap_or(new));
                }
            }
            return;
        }
        if age >= max_age {
            return;
        }
        let chance = match name {
            "minecraft:beetroots" => self.crop_growth_denominator(pos) * 3,
            "minecraft:nether_wart" => 10,
            "minecraft:sweet_berry_bush" | "minecraft:cocoa" => 5,
            _ => self.crop_growth_denominator(pos),
        };
        if name == "minecraft:torchflower_crop" && age + 1 == max_age {
            // `getStateForAge(2)`: вырос в сам цветок.
            if rand::random::<u32>().is_multiple_of(chance)
                && let Some(&flower) = self.survival.block_defaults.get("minecraft:torchflower")
            {
                self.grow_block(pos, flower);
            }
            return;
        }
        if rand::random::<u32>().is_multiple_of(chance)
            && let Some(next) = pl.with_prop(state, "age", &(age + 1).to_string())
        {
            self.grow_block(pos, next);
        }
    }

    /// Имя свойства грани `VineBlock` (0 — низ, у лианы такой грани нет).
    pub(super) fn vine_face(dir: usize) -> &'static str {
        match dir {
            1 => "up",
            2 => "north",
            3 => "south",
            4 => "west",
            _ => "east",
        }
    }

    /// `Direction.getClockWise` для горизонтальных граней.
    pub(super) fn vine_clockwise(dir: usize) -> usize {
        match dir {
            2 => 5,
            5 => 3,
            3 => 4,
            _ => 2,
        }
    }

    pub(super) fn vine_counter_clockwise(dir: usize) -> usize {
        match dir {
            2 => 4,
            4 => 3,
            3 => 5,
            _ => 2,
        }
    }

    pub(super) fn vine_is_air(&self, pos: [i32; 3]) -> bool {
        self.block(pos)
            .is_some_and(|s| self.state_name(s).ends_with(":air"))
    }

    /// `VineBlock.isAcceptableNeighbour`: сосед держит грань `dir`.
    pub(super) fn vine_acceptable(&self, pos: [i32; 3], dir: usize) -> bool {
        self.block(crate::redstone::step(pos, dir))
            .is_some_and(|s| self.survival.placement.sturdy(s, dir ^ 1))
    }

    /// `VineBlock.canSupportAtFace`: грань `dir` из клетки `pos`.
    pub(super) fn vine_supports(&self, pos: [i32; 3], dir: usize) -> bool {
        if dir == 0 {
            return false;
        }
        if self.vine_acceptable(pos, dir) {
            return true;
        }
        if dir >= 2 {
            let above = [pos[0], pos[1] + 1, pos[2]];
            if let Some(state) = self.block(above)
                && self.state_name(state) == "minecraft:vine"
                && self.survival.placement.prop(state, Self::vine_face(dir)) == Some("true")
            {
                return true;
            }
        }
        false
    }

    pub(super) fn vine_has_horizontal(&self, state: u32) -> bool {
        [2, 3, 4, 5]
            .iter()
            .any(|dir| self.survival.placement.prop(state, Self::vine_face(*dir)) == Some("true"))
    }

    /// `VineBlock.canSpread`: в кубе 9×3×9 не больше четырёх лиан.
    pub(super) fn vine_can_spread(&self, pos: [i32; 3]) -> bool {
        let mut count = 0;
        for dx in -4..=4 {
            for dy in -1..=1 {
                for dz in -4..=4 {
                    if self
                        .block([pos[0] + dx, pos[1] + dy, pos[2] + dz])
                        .is_some_and(|s| self.state_name(s) == "minecraft:vine")
                    {
                        count += 1;
                        if count > 4 {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    pub(super) fn vine_base(&self, fallback: u32) -> u32 {
        self.survival
            .block_defaults
            .get("minecraft:vine")
            .copied()
            .unwrap_or(fallback)
    }

    pub(super) fn vine_with_face(&self, state: u32, dir: usize, value: &str) -> Option<u32> {
        self.survival
            .placement
            .with_prop(state, Self::vine_face(dir), value)
    }

    /// `VineBlock.copyRandomFaces`: случайные горизонтальные грани снизу.
    pub(super) fn vine_copy_random_faces(&self, from: u32, mut to: u32) -> u32 {
        for dir in [2, 3, 4, 5] {
            if rand::random::<bool>()
                && self.survival.placement.prop(from, Self::vine_face(dir)) == Some("true")
                && let Some(next) = self.vine_with_face(to, dir, "true")
            {
                to = next;
            }
        }
        to
    }

    /// `VineBlock.randomTick`: рост вверх, в стороны и вниз.
    pub(super) fn tick_vine(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        if !self.vars.flag("spread_vines") || !rand::random::<u8>().is_multiple_of(4) {
            return;
        }
        let dir = (rand::random::<u8>() % 6) as usize;
        let above = [pos[0], pos[1] + 1, pos[2]];
        if (2..=5).contains(&dir) && pl.prop(state, Self::vine_face(dir)) != Some("true") {
            if !self.vine_can_spread(pos) {
                return;
            }
            let spread = crate::redstone::step(pos, dir);
            if self.vine_is_air(spread) {
                let cw = Self::vine_clockwise(dir);
                let ccw = Self::vine_counter_clockwise(dir);
                let has_cw = pl.prop(state, Self::vine_face(cw)) == Some("true");
                let has_ccw = pl.prop(state, Self::vine_face(ccw)) == Some("true");
                let cw_pos = crate::redstone::step(spread, cw);
                let ccw_pos = crate::redstone::step(spread, ccw);
                let base = self.vine_base(state);
                if has_cw && self.vine_acceptable(cw_pos, cw) {
                    if let Some(next) = self.vine_with_face(base, cw, "true") {
                        self.spread_block(spread, next, pos);
                    }
                    return;
                }
                if has_ccw && self.vine_acceptable(ccw_pos, ccw) {
                    if let Some(next) = self.vine_with_face(base, ccw, "true") {
                        self.spread_block(spread, next, pos);
                    }
                    return;
                }
                let opposite = dir ^ 1;
                if has_cw
                    && self.vine_is_air(cw_pos)
                    && self.vine_acceptable(crate::redstone::step(pos, cw), opposite)
                {
                    if let Some(next) = self.vine_with_face(base, opposite, "true") {
                        self.spread_block(cw_pos, next, pos);
                    }
                    return;
                }
                if has_ccw
                    && self.vine_is_air(ccw_pos)
                    && self.vine_acceptable(crate::redstone::step(pos, ccw), opposite)
                {
                    if let Some(next) = self.vine_with_face(base, opposite, "true") {
                        self.spread_block(ccw_pos, next, pos);
                    }
                    return;
                }
                if rand::random::<f32>() < 0.05
                    && self.vine_acceptable([spread[0], spread[1] + 1, spread[2]], 1)
                    && let Some(next) = self.vine_with_face(base, 1, "true")
                {
                    self.spread_block([spread[0], spread[1] + 1, spread[2]], next, pos);
                }
                return;
            }
            if self.vine_acceptable(spread, dir)
                && let Some(next) = self.vine_with_face(state, dir, "true")
            {
                self.set_block(pos, next);
            }
            return;
        }
        let max_y = self.min_y() + self.template().height() as i32;
        if dir == 1 && pos[1] < max_y {
            if self.vine_supports(pos, 1) {
                if let Some(next) = self.vine_with_face(state, 1, "true") {
                    self.set_block(pos, next);
                }
                return;
            }
            if self.vine_is_air(above) {
                if !self.vine_can_spread(pos) {
                    return;
                }
                let mut next = state;
                for face in [2, 3, 4, 5] {
                    if !rand::random::<bool>()
                        && !self.vine_acceptable(crate::redstone::step(above, face), face)
                        && let Some(cleared) = self.vine_with_face(next, face, "false")
                    {
                        next = cleared;
                    }
                }
                if self.vine_has_horizontal(next) {
                    self.spread_block(above, next, pos);
                }
                return;
            }
        }
        if pos[1] > self.min_y() {
            let below = [pos[0], pos[1] - 1, pos[2]];
            let Some(below_state) = self.block(below) else {
                return;
            };
            let below_name = self.state_name(below_state);
            if below_name.ends_with(":air") || below_name == "minecraft:vine" {
                let candidate = if below_name.ends_with(":air") {
                    self.vine_base(state)
                } else {
                    below_state
                };
                let next = self.vine_copy_random_faces(state, candidate);
                if candidate != next && self.vine_has_horizontal(next) {
                    self.spread_block(below, next, pos);
                }
            }
        }
    }

    /// `BlockTags.supports_chorus_flower`/`supports_chorus_plant`.
    pub(super) fn chorus_support(&self, name: &str, tag: &str) -> bool {
        self.survival
            .block_tags
            .get(tag)
            .is_some_and(|blocks| blocks.contains(name))
            || name == "minecraft:end_stone"
    }

    pub(super) fn chorus_is_air(&self, pos: [i32; 3]) -> bool {
        self.block(pos)
            .is_some_and(|state| self.state_name(state).ends_with(":air"))
    }

    /// `ChorusFlowerBlock.allNeighborsEmpty`.
    pub(super) fn chorus_all_neighbors_empty(&self, pos: [i32; 3], except: Option<usize>) -> bool {
        [2, 3, 4, 5]
            .iter()
            .all(|dir| Some(*dir) == except || self.chorus_is_air(crate::redstone::step(pos, *dir)))
    }

    /// `ChorusPlantBlock.getStateWithConnections`.
    pub(super) fn chorus_plant_state(&self, pos: [i32; 3]) -> u32 {
        let Some(&base) = self.survival.block_defaults.get("minecraft:chorus_plant") else {
            return AIR;
        };
        let pl = &self.survival.placement;
        let mut out = base;
        let neighbor = |dir: usize| {
            self.block(crate::redstone::step(pos, dir))
                .map(|state| self.state_name(state))
                .unwrap_or("")
        };
        let connects =
            |name: &str| name == "minecraft:chorus_plant" || name == "minecraft:chorus_flower";
        let below = neighbor(0);
        if (connects(below) || self.chorus_support(below, "minecraft:supports_chorus_plant"))
            && let Some(next) = pl.with_prop(out, "down", "true")
        {
            out = next;
        }
        for (dir, prop) in [
            (1, "up"),
            (2, "north"),
            (3, "south"),
            (4, "west"),
            (5, "east"),
        ] {
            if connects(neighbor(dir))
                && let Some(next) = pl.with_prop(out, prop, "true")
            {
                out = next;
            }
        }
        out
    }

    /// `ChorusFlowerBlock.placeGrownFlower`: цветок возраста `age` + событие 1033.
    pub(super) fn chorus_place_grown(&self, pos: [i32; 3], age: u8) {
        let Some(&base) = self.survival.block_defaults.get("minecraft:chorus_flower") else {
            return;
        };
        let Some(state) = self
            .survival
            .placement
            .with_prop(base, "age", &age.to_string())
        else {
            return;
        };
        let source = [pos[0], pos[1] - 1, pos[2]];
        if !self.spread_block(pos, state, source) {
            return;
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1033, pos, 0, false),
        );
    }

    /// `ChorusFlowerBlock.placeDeadFlower`: возраст 5 + событие 1034.
    pub(super) fn chorus_place_dead(&self, pos: [i32; 3]) {
        let Some(&base) = self.survival.block_defaults.get("minecraft:chorus_flower") else {
            return;
        };
        let Some(state) = self.survival.placement.with_prop(base, "age", "5") else {
            return;
        };
        self.set_block(pos, state);
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1034, pos, 0, false),
        );
    }

    /// `ChorusFlowerBlock.randomTick`: рост столба и ветвей в Краю.
    pub(super) fn tick_chorus_flower(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        let above = [pos[0], pos[1] + 1, pos[2]];
        let max_y = self.min_y() + self.template().height() as i32;
        if !self.chorus_is_air(above) || above[1] > max_y {
            return;
        }
        let age = pl
            .prop(state, "age")
            .and_then(|age| age.parse::<u8>().ok())
            .unwrap_or(0);
        if age >= 5 {
            return;
        }
        let mut can_survive = false;
        let mut has_support_below = false;
        let below_name = self
            .block([pos[0], pos[1] - 1, pos[2]])
            .map(|state| self.state_name(state))
            .unwrap_or("");
        if self.chorus_support(below_name, "minecraft:supports_chorus_flower") {
            can_survive = true;
        } else if below_name == "minecraft:chorus_plant" {
            let mut height = 1;
            for _ in 0..4 {
                let name = self
                    .block([pos[0], pos[1] - height - 1, pos[2]])
                    .map(|state| self.state_name(state))
                    .unwrap_or("");
                if name == "minecraft:chorus_plant" {
                    height += 1;
                } else if self.chorus_support(name, "minecraft:supports_chorus_flower") {
                    has_support_below = true;
                    break;
                } else {
                    break;
                }
            }
            if height >= 2 {
                let limit = if has_support_below { 5 } else { 4 };
                if height <= (rand::random::<u32>() % limit) as i32 {
                    can_survive = true;
                }
            }
        } else if below_name.ends_with(":air") {
            can_survive = true;
        }
        if can_survive
            && self.chorus_all_neighbors_empty(above, None)
            && self.chorus_is_air([pos[0], pos[1] + 2, pos[2]])
        {
            self.set_block(pos, self.chorus_plant_state(pos));
            self.chorus_place_grown(above, age);
            return;
        }
        if age < 4 {
            let mut count = rand::random::<u32>() % 4;
            if has_support_below {
                count += 1;
            }
            let mut branches = 0;
            for _ in 0..count {
                let dir = [2, 3, 4, 5][rand::random::<u8>() as usize % 4];
                let target = crate::redstone::step(pos, dir);
                if self.chorus_is_air(target)
                    && self.chorus_is_air([target[0], target[1] - 1, target[2]])
                    && self.chorus_all_neighbors_empty(target, Some(dir ^ 1))
                {
                    self.chorus_place_grown(target, age + 1);
                    branches += 1;
                }
            }
            if branches > 0 {
                self.set_block(pos, self.chorus_plant_state(pos));
            } else {
                self.chorus_place_dead(pos);
            }
        } else {
            self.chorus_place_dead(pos);
        }
    }

    pub(super) fn dripstone_state(
        &self,
        direction: &str,
        thickness: &str,
        waterlogged: bool,
    ) -> Option<u32> {
        let mut state = *self
            .survival
            .block_defaults
            .get("minecraft:pointed_dripstone")?;
        let pl = &self.survival.placement;
        state = pl.with_prop(state, "vertical_direction", direction)?;
        state = pl.with_prop(state, "thickness", thickness)?;
        if waterlogged {
            state = pl.with_prop(state, "waterlogged", "true")?;
        } else {
            state = pl.with_prop(state, "waterlogged", "false").unwrap_or(state);
        }
        Some(state)
    }

    pub(super) fn dripstone_tip(
        &self,
        start: [i32; 3],
        direction: usize,
        max: i32,
    ) -> Option<[i32; 3]> {
        let pl = &self.survival.placement;
        let want = if direction == 1 { "up" } else { "down" };
        let mut pos = start;
        for _ in 0..max {
            let state = self.block(pos)?;
            if self.state_name(state) != "minecraft:pointed_dripstone" {
                return None;
            }
            if pl.prop(state, "thickness") == Some("tip") {
                return Some(pos);
            }
            if pl.prop(state, "vertical_direction") != Some(want) {
                return None;
            }
            pos = crate::redstone::step(pos, direction);
        }
        None
    }

    pub(super) fn dripstone_free_hanging(&self, pos: [i32; 3]) -> bool {
        let Some(state) = self.block(pos) else {
            return false;
        };
        let pl = &self.survival.placement;
        self.state_name(state) == "minecraft:pointed_dripstone"
            && pl.prop(state, "vertical_direction") == Some("down")
            && pl.prop(state, "thickness") == Some("tip")
            && pl.prop(state, "waterlogged") != Some("true")
    }

    pub(super) fn dripstone_can_grow(&self, tip: [i32; 3], direction: usize) -> bool {
        let next = crate::redstone::step(tip, direction);
        self.block(next).is_some_and(|state| {
            let name = self.state_name(state);
            name.ends_with(":air") || name == "minecraft:water"
        })
    }

    pub(super) fn grow_dripstone(&self, tip: [i32; 3], direction: usize) {
        let next = crate::redstone::step(tip, direction);
        let water = self
            .block(next)
            .is_some_and(|state| self.state_name(state) == "minecraft:water");
        let Some(created) =
            self.dripstone_state(if direction == 1 { "up" } else { "down" }, "tip", water)
        else {
            return;
        };
        if let Some(old) = self.block(tip)
            && let Some(frustum) = self
                .survival
                .placement
                .with_prop(old, "thickness", "frustum")
        {
            self.set_block(tip, frustum);
        }
        self.spread_block(next, created, tip);
    }

    pub(super) fn try_grow_stalagmite(&self, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let mut at = [pos[0], pos[1] - 1, pos[2]];
        for _ in 0..10 {
            let Some(state) = self.block(at) else {
                return;
            };
            let name = self.state_name(state);
            if name == "minecraft:water" {
                return;
            }
            if name.ends_with(":air") {
                if let Some(below) = self.block([at[0], at[1] - 1, at[2]])
                    && !self.state_name(below).ends_with(":air")
                    && self.state_name(below) != "minecraft:water"
                    && pl.sturdy(below, 1)
                    && let Some(created) = self.dripstone_state("up", "tip", false)
                {
                    self.spread_block(at, created, pos);
                    return;
                }
            } else if name == "minecraft:pointed_dripstone"
                && pl.prop(state, "vertical_direction") == Some("up")
                && pl.prop(state, "thickness") == Some("tip")
                && self.dripstone_can_grow(at, 1)
            {
                self.grow_dripstone(at, 1);
                return;
            }
            at = [at[0], at[1] - 1, at[2]];
        }
    }

    /// `SpeleothemBlock.randomTick` + `PointedDripstoneBlock.randomTick`.
    pub(super) fn tick_pointed_dripstone(&self, pos: [i32; 3], state: u32) {
        if rand::random::<f32>() >= 0.011_377_778 {
            return;
        }
        let pl = &self.survival.placement;
        if pl.prop(state, "vertical_direction") != Some("down") {
            return;
        }
        let above = self.block([pos[0], pos[1] + 1, pos[2]]);
        if above.is_none_or(|s| self.state_name(s) != "minecraft:dripstone_block") {
            return;
        }
        if let Some(tip) = self.dripstone_tip(pos, 0, 7)
            && self.dripstone_free_hanging(tip)
            && self.dripstone_can_grow(tip, 0)
        {
            self.grow_dripstone(tip, 0);
            return;
        }
        self.try_grow_stalagmite(pos);
    }

    /// `NyliumBlock.randomTick`: если верх полностью перекрывает свет — в
    /// нетерак.
    pub(super) fn tick_nylium(&self, pos: [i32; 3]) {
        let above = self.block([pos[0], pos[1] + 1, pos[2]]);
        if above.is_some_and(|state| {
            !self.state_name(state).ends_with(":air") && self.survival.placement.sturdy(state, 0)
        }) && let Some(&netherrack) = self.survival.block_defaults.get("minecraft:netherrack")
        {
            self.fade_block(pos, netherrack);
        }
    }

    pub(super) fn tick_sapling(&self, pos: [i32; 3], state: u32, wood: &str) -> bool {
        let pl = &self.survival.placement;
        let above = [pos[0], pos[1] + 1, pos[2]];
        let light = self.with_world(|w| w.max_light_at(above));
        if pl.prop(state, "hanging") == Some("true") {
            return self.advance_sapling(pos, state, wood);
        }
        if light < 9 {
            return false;
        }
        self.advance_sapling(pos, state, wood)
    }

    pub(super) fn advance_sapling(&self, pos: [i32; 3], state: u32, wood: &str) -> bool {
        let pl = &self.survival.placement;
        if pl.prop(state, "hanging") == Some("true") {
            let age = pl
                .prop(state, "age")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(4);
            if age >= 4 {
                return false;
            }
            if let Some(next) = pl.with_prop(state, "age", &(age + 1).to_string()) {
                self.set_block(pos, next);
                return true;
            }
            return false;
        }
        if pl.prop(state, "stage") == Some("0")
            && let Some(next) = pl.with_prop(state, "stage", "1")
        {
            self.set_block(pos, next);
            return true;
        }
        self.grow_tree(pos, state, wood)
    }

    pub(super) fn bonemeal_at(&self, pos: [i32; 3]) -> bool {
        let Some(state) = self.block(pos) else {
            return false;
        };
        let name = self.state_name(state);
        if let Some(wood) = crate::plants::tree_wood(name) {
            if self.survival.placement.prop(state, "hanging") == Some("true")
                || rand::random::<f32>() < 0.45
            {
                self.advance_sapling(pos, state, wood);
            }
            return true;
        }
        if !matches!(
            name,
            "minecraft:wheat"
                | "minecraft:carrots"
                | "minecraft:potatoes"
                | "minecraft:beetroots"
                | "minecraft:pumpkin_stem"
                | "minecraft:melon_stem"
                | "minecraft:sweet_berry_bush"
                | "minecraft:cocoa"
        ) {
            return false;
        }
        let pl = &self.survival.placement;
        let Some(age) = pl.prop(state, "age").and_then(|v| v.parse::<u8>().ok()) else {
            return false;
        };
        let Some(max_age) = crate::plants::age_limit(name) else {
            return false;
        };
        if age >= max_age {
            return false;
        }
        let add = if matches!(name, "minecraft:sweet_berry_bush" | "minecraft:cocoa") {
            1
        } else {
            2 + rand::random::<u8>() % 4
        };
        if let Some(next) = pl.with_prop(state, "age", &(age + add).min(max_age).to_string()) {
            if self.fertilize_event(&[(pos, next)]) {
                self.grow_block(pos, next);
            }
            return true;
        }
        false
    }

    pub(super) fn grow_tree(&self, pos: [i32; 3], state: u32, wood: &str) -> bool {
        let mut origin = pos;
        let square = matches!(wood, "spruce" | "jungle" | "dark_oak" | "pale_oak");
        let mut big = false;
        if square {
            for dx in [-1, 0] {
                for dz in [-1, 0] {
                    let base = [pos[0] + dx, pos[1], pos[2] + dz];
                    if (0..2).all(|x| {
                        (0..2).all(|z| {
                            self.block([base[0] + x, base[1], base[2] + z])
                                .is_some_and(|s| self.state_name(s) == self.state_name(state))
                        })
                    }) {
                        origin = base;
                        big = true;
                        break;
                    }
                }
                if big {
                    break;
                }
            }
        }
        if matches!(wood, "dark_oak" | "pale_oak") && !big {
            return false;
        }
        let feature = match (wood, big) {
            ("oak", _) if rand::random::<u8>().is_multiple_of(10) => "fancy_oak",
            ("oak", _) => "oak",
            ("spruce", true) if rand::random::<bool>() => "mega_spruce",
            ("spruce", true) => "mega_pine",
            ("spruce", false) => "spruce",
            ("jungle", true) => "mega_jungle_tree",
            ("jungle", false) => "jungle_tree",
            ("acacia", _) => "acacia",
            ("birch", _) => "birch",
            ("dark_oak", _) => "dark_oak",
            ("cherry", _) => "cherry",
            ("pale_oak", _) => "pale_oak_bonemeal",
            ("mangrove", _) if rand::random::<u8>() % 100 < 15 => "tall_mangrove",
            ("mangrove", _) => "mangrove",
            ("poplar", _) => {
                ["red_poplar", "orange_poplar", "yellow_poplar"][rand::random::<usize>() % 3]
            }
            _ => return false,
        };
        struct LiveLevel<'a> {
            plan: &'a PlayPlan,
            writes: FastMap<[i32; 3], u32>,
        }
        impl chunkwake_worldgen::feature::Level for LiveLevel<'_> {
            fn min_y(&self) -> i32 {
                self.plan.min_y()
            }
            fn height(&self) -> i32 {
                self.plan.template().height() as i32
            }
            fn get(&self, x: i32, y: i32, z: i32) -> u32 {
                let pos = [x, y, z];
                self.writes
                    .get(&pos)
                    .copied()
                    .or_else(|| self.plan.block(pos))
                    .unwrap_or(AIR)
            }
            fn set(&mut self, x: i32, y: i32, z: i32, state: u32) {
                self.writes.insert([x, y, z], state);
            }
            fn can_write(&self, x: i32, z: i32) -> bool {
                self.plan.block([x, self.plan.min_y(), z]).is_some()
            }
            fn surface(&self, kind: chunkwake_worldgen::feature::Heightmap, x: i32, z: i32) -> i32 {
                for y in (self.min_y()..self.min_y() + self.height()).rev() {
                    let state = self.get(x, y, z);
                    if self.plan.state_name(state).ends_with(":air") {
                        continue;
                    }
                    if matches!(
                        kind,
                        chunkwake_worldgen::feature::Heightmap::MotionBlockingNoLeaves
                    ) && self.plan.state_name(state).ends_with("_leaves")
                    {
                        continue;
                    }
                    return y + 1;
                }
                self.min_y()
            }
            fn sea_level(&self) -> i32 {
                self.plan.login.spawn.sea_level
            }
            fn biome(&self, x: i32, y: i32, z: i32) -> u32 {
                let cx = x.div_euclid(16);
                let cz = z.div_euclid(16);
                let world = self.plan.dim_state().edited.read().unwrap();
                let column = world
                    .get(&(cx, cz))
                    .map(|(column, _)| column)
                    .unwrap_or(self.plan.template());
                let ry = (y - self.plan.min_y()).clamp(0, column.height() as i32 - 1) as usize;
                column.sections[ry / 16].biome_at(
                    x.rem_euclid(16) as usize / 4,
                    ry % 16 / 4,
                    z.rem_euclid(16) as usize / 4,
                )
            }
        }
        let mut level = LiveLevel {
            plan: self,
            writes: FastMap::default(),
        };
        for dx in 0..if big { 2 } else { 1 } {
            for dz in 0..if big { 2 } else { 1 } {
                level
                    .writes
                    .insert([origin[0] + dx, origin[1], origin[2] + dz], AIR);
            }
        }
        let grown = self
            .trees
            .place(feature, &mut level, origin, rand::random());
        if !grown || level.writes.keys().any(|&at| self.block(at).is_none()) {
            return false;
        }
        if !self.structure_grow_event(origin, feature, &level.writes) {
            return false;
        }
        for (at, state) in level.writes {
            self.set_block(at, state);
        }
        true
    }

    pub(super) fn tick_soil(&self, pos: [i32; 3], state: u32) {
        let name = self.state_name(state);
        let above = [pos[0], pos[1] + 1, pos[2]];
        let pl = &self.survival.placement;
        let cells = self.mob_cells();
        if name == "minecraft:farmland" {
            // 162 клетки вокруг грядки — под одним замком мира и по таблице
            // воды, а не замок и разбор свойств на каждую.
            let raining = self.fire_rained_on(above);
            let wet = self.with_world(|w| {
                crate::soil::hydrated(pos, raining, |p| {
                    w.block(p)
                        .is_some_and(|s| cells.get(s as usize).is_some_and(|c| c.water))
                })
            });
            let moisture = pl
                .prop(state, "moisture")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if wet {
                if moisture < 7
                    && let Some(next) = pl.with_prop(state, "moisture", "7")
                {
                    self.set_with_event(Event::MoistureChange, pos, next, String::new);
                }
            } else if moisture > 0 {
                if let Some(next) = pl.with_prop(state, "moisture", &(moisture - 1).to_string()) {
                    self.set_with_event(Event::MoistureChange, pos, next, String::new);
                }
            } else if !self
                .block(above)
                .is_some_and(|s| crate::soil::maintains_farmland(self.state_name(s)))
                && let Some(&dirt) = self.survival.block_defaults.get("minecraft:dirt")
            {
                self.fade_block(pos, dirt);
            }
            return;
        }
        let decision = self.with_world(|w| self.soil_decision(w, pos));
        self.apply_soil(pos, state, decision);
    }

    /// `SpreadingSnowyDirtBlock.randomTick`: решение по одному виду мира, без
    /// записи. Четыре попытки распространения в ванили пишут сразу, но запись
    /// дёрна поверх земли не меняет ни свет, ни покров других попыток (оба
    /// блока непрозрачны), поэтому итог тот же.
    pub(super) fn soil_decision(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Soil {
        use rand::Rng;
        let dirt = self.survival.block_defaults.get("minecraft:dirt").copied();
        let cells = self.mob_cells();
        // `canStayAlive`: свет сюда не смотрят, только покров сверху.
        let suitable = |at: [i32; 3]| {
            let cover = w.block([at[0], at[1] + 1, at[2]])?;
            let smothered = self.light.dampening(cover) >= 15
                || cells.get(cover as usize).is_some_and(|c| c.smothers);
            (!smothered).then_some(cover)
        };
        if suitable(pos).is_none() {
            return Soil::Dirt;
        }
        if w.max_light_at([pos[0], pos[1] + 1, pos[2]]) < 9 || dirt.is_none() {
            return Soil::Keep;
        }
        let mut rng = rand::thread_rng();
        let mut spread = [None; 4];
        for slot in &mut spread {
            let target = [
                pos[0] + rng.r#gen::<i32>().rem_euclid(3) - 1,
                pos[1] + rng.r#gen::<i32>().rem_euclid(5) - 3,
                pos[2] + rng.r#gen::<i32>().rem_euclid(3) - 1,
            ];
            if w.block(target) == dirt
                && let Some(cover) = suitable(target)
                // `canPropagate`: под водой не расползается.
                && !cells.get(cover as usize).is_some_and(|c| c.water)
            {
                *slot = Some((target, cover));
            }
        }
        if spread.iter().all(Option::is_none) {
            return Soil::Keep;
        }
        Soil::Spread(spread)
    }

    /// Запись решения [`Self::soil_decision`]: события и блоки.
    pub(super) fn apply_soil(&self, pos: [i32; 3], state: u32, decision: Soil) {
        let Some(&dirt) = self.survival.block_defaults.get("minecraft:dirt") else {
            return;
        };
        match decision {
            Soil::Keep => {}
            Soil::Dirt => {
                self.fade_block(pos, dirt);
            }
            Soil::Spread(spread) => {
                let Some(&base) = self.survival.block_defaults.get(self.state_name(state)) else {
                    return;
                };
                for (target, cover) in spread.into_iter().flatten() {
                    // Соседняя клетка могла зарасти в этом же тике.
                    if self.block(target) != Some(dirt) {
                        continue;
                    }
                    let snowy = matches!(
                        self.state_name(cover),
                        "minecraft:snow" | "minecraft:snow_block"
                    );
                    let next = self
                        .survival
                        .placement
                        .with_prop(base, "snowy", if snowy { "true" } else { "false" })
                        .unwrap_or(base);
                    self.spread_block(target, next, pos);
                }
            }
        }
    }

    pub(super) fn trample_farmland(&self, feet: [f64; 3]) {
        let pos = [
            feet[0].floor() as i32,
            (feet[1] - 0.2).floor() as i32,
            feet[2].floor() as i32,
        ];
        if !self
            .block(pos)
            .is_some_and(|s| self.state_name(s) == "minecraft:farmland")
        {
            return;
        }
        let Some(&dirt) = self.survival.block_defaults.get("minecraft:dirt") else {
            return;
        };
        self.set_block(pos, dirt);
        let above = [pos[0], pos[1] + 1, pos[2]];
        if let Some(crop) = self
            .block(above)
            .filter(|s| crate::soil::needs_farmland_support(self.state_name(*s)))
        {
            self.pop_block(above, crop);
        }
    }

    pub(super) fn tick_climbing_plant(&self, pos: [i32; 3], state: u32, stem_name: &str, dy: i32) {
        let pl = &self.survival.placement;
        let age = pl
            .prop(state, "age")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(25);
        if age >= 25 {
            return;
        }
        let name = self.state_name(state);
        let kelp = name == "minecraft:kelp";
        if (kelp && rand::random::<u32>() % 100 >= 14)
            || (!kelp && !rand::random::<u32>().is_multiple_of(10))
        {
            return;
        }
        let target = [pos[0], pos[1] + dy, pos[2]];
        let Some(target_state) = self.block(target) else {
            return;
        };
        if kelp {
            if self.state_name(target_state) != "minecraft:water"
                || pl.prop(target_state, "level") != Some("0")
            {
                return;
            }
        } else if self.state_name(target_state) != "minecraft:air" {
            return;
        }
        let Some(&stem) = self.survival.block_defaults.get(stem_name) else {
            return;
        };
        let Some(&tip) = self.survival.block_defaults.get(name) else {
            return;
        };
        let next_age = (age + 1).to_string();
        let tip = pl.with_prop(tip, "age", &next_age).unwrap_or(tip);
        let stem = if name == "minecraft:cave_vines" {
            pl.with_prop(
                stem,
                "berries",
                pl.prop(state, "berries").unwrap_or("false"),
            )
            .unwrap_or(stem)
        } else {
            stem
        };
        if self.spread_block(target, tip, pos) {
            self.set_block(pos, stem);
        }
    }

    pub(super) fn tick_bamboo(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        if pl.prop(state, "stage") == Some("1") {
            return;
        }
        let above = [pos[0], pos[1] + 1, pos[2]];
        if !self
            .block(above)
            .is_some_and(|s| self.state_name(s) == "minecraft:air")
            || self.with_world(|w| w.max_light_at(above)) < 9
            || !rand::random::<u32>().is_multiple_of(3)
        {
            return;
        }
        let mut height = 1;
        while height < 16
            && self
                .block([pos[0], pos[1] - height, pos[2]])
                .is_some_and(|s| {
                    matches!(
                        self.state_name(s),
                        "minecraft:bamboo" | "minecraft:bamboo_sapling"
                    )
                })
        {
            height += 1;
        }
        if height >= 16 {
            return;
        }
        let Some(&base) = self.survival.block_defaults.get("minecraft:bamboo") else {
            return;
        };
        let mut top = pl
            .with_prop(base, "leaves", if height >= 2 { "large" } else { "small" })
            .unwrap_or(base);
        top = pl
            .with_prop(top, "age", if height >= 11 { "1" } else { "0" })
            .unwrap_or(top);
        top = pl
            .with_prop(top, "stage", if height == 15 { "1" } else { "0" })
            .unwrap_or(top);
        let Some(top) = self.state_event(Event::BlockSpread, above, top, || world_events::xyz(pos))
        else {
            return;
        };
        if self.state_name(state) == "minecraft:bamboo_sapling" {
            self.set_block(pos, pl.with_prop(base, "leaves", "none").unwrap_or(base));
        } else {
            let old_leaves = if height >= 2 { "small" } else { "none" };
            if let Some(old) = pl.with_prop(state, "leaves", old_leaves) {
                self.set_block(pos, old);
            }
        }
        self.set_block(above, top);
    }

    pub(super) fn tick_mushroom(&self, pos: [i32; 3], state: u32) {
        if !rand::random::<u32>().is_multiple_of(25) {
            return;
        }
        let name = self.state_name(state);
        let mut nearby = 0;
        for dx in -4..=4 {
            for dy in -1..=1 {
                for dz in -4..=4 {
                    let at = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    if self.block(at).is_some_and(|s| self.state_name(s) == name) {
                        nearby += 1;
                        if nearby >= 5 {
                            return;
                        }
                    }
                }
            }
        }
        for _ in 0..4 {
            let target = [
                pos[0] + rand::random::<i32>().rem_euclid(3) - 1,
                pos[1] + rand::random::<i32>().rem_euclid(3) - 1,
                pos[2] + rand::random::<i32>().rem_euclid(3) - 1,
            ];
            if !self
                .block(target)
                .is_some_and(|s| self.state_name(s) == "minecraft:air")
            {
                continue;
            }
            let below = [target[0], target[1] - 1, target[2]];
            let Some(support) = self.block(below) else {
                continue;
            };
            let substrate = self.state_name(support);
            let fertile = matches!(
                substrate,
                "minecraft:mycelium"
                    | "minecraft:podzol"
                    | "minecraft:crimson_nylium"
                    | "minecraft:warped_nylium"
            );
            let light = self.with_world(|w| w.max_light_at(target));
            if (fertile || light < 13) && self.survival.placement.sturdy(support, 1) {
                self.spread_block(target, state, pos);
                return;
            }
        }
    }

    pub(super) fn crop_growth_denominator(&self, pos: [i32; 3]) -> u32 {
        let mut fertility = 1.0f32;
        for dx in -1..=1 {
            for dz in -1..=1 {
                let at = [pos[0] + dx, pos[1] - 1, pos[2] + dz];
                let Some(state) = self.block(at) else {
                    continue;
                };
                if self.state_name(state) != "minecraft:farmland" {
                    continue;
                }
                let wet = self.survival.placement.prop(state, "moisture") != Some("0");
                let contribution = if wet { 3.0 } else { 1.0 };
                fertility += if dx == 0 && dz == 0 {
                    contribution
                } else {
                    contribution / 4.0
                };
            }
        }
        // CropBlock.getGrowthSpeed: adjacent plants of the same type halve fertility.
        let name = self.block(pos).map_or("", |state| self.state_name(state));
        let same = |at| {
            self.block(at)
                .is_some_and(|state| self.state_name(state) == name)
        };
        let x = same([pos[0] - 1, pos[1], pos[2]]) || same([pos[0] + 1, pos[1], pos[2]]);
        let z = same([pos[0], pos[1], pos[2] - 1]) || same([pos[0], pos[1], pos[2] + 1]);
        if x && z {
            fertility *= 0.5;
        }
        ((25.0 / fertility).floor() as u32).saturating_add(1).max(1)
    }
}
