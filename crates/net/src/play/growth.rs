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
            // `IceBlock` вычитает своё ослабление света, снег — нет.
            let ice = name == "minecraft:ice";
            let limit = 11 - if ice { self.light.dampening(state) } else { 0 };
            if self.with_world(|w| w.block_light_at(pos).unwrap_or(0)) > limit {
                if !ice {
                    let loot = self.block_loot_at(state, None, None, Some(pos), false);
                    if self.fade_block(pos, AIR) {
                        for stack in loot {
                            self.pop_resource(pos, stack);
                        }
                    }
                } else if self.active_dim() == Dimension::Nether {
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
            // Висячий росток мангра прибавляет стадию каждым тиком.
            if pl.prop(state, "hanging") == Some("true")
                || rand::Rng::gen_range(&mut rand::thread_rng(), 0..7) == 0
            {
                self.tick_sapling(pos, state, wood);
            }
            return;
        }
        if matches!(
            name,
            "minecraft:potted_open_eyeblossom" | "minecraft:potted_closed_eyeblossom"
        ) {
            self.eyeblossom_tick(pos, state, true);
            return;
        }
        if name == "minecraft:pitcher_crop" {
            if pl.prop(state, "half") == Some("lower")
                && rand::random::<u32>().is_multiple_of(self.crop_growth_denominator(pos))
            {
                let mut g = bonemeal::Growth::new(self);
                if self.grow_pitcher(&mut g, pos) {
                    let next = g.writes[&pos];
                    if self.grow_block(pos, next) {
                        self.write_growth(g);
                    }
                }
            }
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
        // `BeetrootBlock` и `TorchflowerCropBlock.randomTick`: треть тиков
        // пропускают.
        if matches!(name, "minecraft:torchflower_crop" | "minecraft:beetroots")
            && rand::random::<u32>().is_multiple_of(3)
        {
            return;
        }
        // `getRawBrightness(pos, 0)`; куст ягод смотрит над собой.
        let lit = if name == "minecraft:sweet_berry_bush" {
            above
        } else {
            pos
        };
        let light = self.with_world(|world| world.max_light_at(lit));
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
                    let tag = if name == "minecraft:pumpkin_stem" {
                        "minecraft:supports_pumpkin_stem_fruit"
                    } else {
                        "minecraft:supports_melon_stem_fruit"
                    };
                    self.survival
                        .block_tags
                        .get(tag)
                        .is_some_and(|t| t.contains(self.state_name(block)))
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
        let above = [pos[0], pos[1] + 1, pos[2]];
        // `getMaxLocalRawBrightness`; росток мангра растёт и в темноте.
        if wood != "mangrove" && self.raw_brightness_at(above).unwrap_or(0) < 9 {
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

    /// `TreeGrower.findTwoByTwoSaplingPos`: угол квадрата 2×2 с этим саженцем.
    pub(super) fn sapling_square(&self, pos: [i32; 3], state: u32) -> Option<[i32; 3]> {
        let name = self.state_name(state);
        [(0, 0), (0, -1), (-1, 0), (-1, -1)]
            .into_iter()
            .map(|(dx, dz)| [pos[0] + dx, pos[1], pos[2] + dz])
            .find(|&[x, y, z]| {
                [(0, 0), (1, 0), (0, 1), (1, 1)].iter().all(|&(dx, dz)| {
                    self.block([x + dx, y, z + dz])
                        .is_some_and(|s| self.state_name(s) == name)
                })
            })
    }

    /// `TreeGrower.hasFlowers`: рядом с цветком дерево бывает с ульем.
    fn flowers_near(&self, pos: [i32; 3]) -> bool {
        let Some(flowers) = self.survival.block_tags.get("minecraft:flowers") else {
            return false;
        };
        (-2..=2).any(|dx| {
            (-1..=1).any(|dy| {
                (-2..=2).any(|dz| {
                    self.block([pos[0] + dx, pos[1] + dy, pos[2] + dz])
                        .is_some_and(|s| flowers.contains(self.state_name(s)))
                })
            })
        })
    }

    /// `TreeGrower.growTree`.
    pub(super) fn grow_tree(&self, pos: [i32; 3], state: u32, wood: &str) -> bool {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let square = matches!(wood, "spruce" | "jungle" | "dark_oak" | "pale_oak")
            .then(|| self.sapling_square(pos, state))
            .flatten();
        let big = square.is_some();
        let origin = square.unwrap_or(pos);
        let bees = matches!(wood, "oak" | "birch" | "cherry") && self.flowers_near(pos);
        let feature = match (wood, big) {
            ("oak", _) => match (rng.gen_range(0..10) == 0, bees) {
                (true, true) => "fancy_oak_bees_005",
                (true, false) => "fancy_oak",
                (false, true) => "oak_bees_005",
                (false, false) => "oak",
            },
            ("spruce", true) if rng.r#gen() => "mega_spruce",
            ("spruce", true) => "mega_pine",
            ("spruce", false) => "spruce",
            ("jungle", true) => "mega_jungle_tree",
            ("jungle", false) => "jungle_tree_no_vine",
            ("acacia", _) => "acacia",
            ("azalea", _) => "azalea_tree",
            ("birch", _) if bees => "birch_bees_005",
            ("birch", _) => "birch",
            ("dark_oak", true) => "dark_oak",
            ("cherry", _) if bees => "cherry_bees_005",
            ("cherry", _) => "cherry",
            ("pale_oak", true) => "pale_oak_bonemeal",
            ("mangrove", _) if rng.gen_range(0..100) < 85 => "tall_mangrove",
            ("mangrove", _) => "mangrove",
            ("poplar", _) => ["red_poplar", "orange_poplar", "yellow_poplar"][rng.gen_range(0..3)],
            _ => return false,
        };
        let mut level = bonemeal::Growth::new(self);
        // Саженец уходит раньше дерева; в воде на его месте остаётся вода.
        let wet = self.survival.placement.prop(state, "waterlogged") == Some("true");
        let water = self.survival.block_defaults.get("minecraft:water").copied();
        let rest = water.filter(|_| wet).unwrap_or(AIR);
        let side = if big { 2 } else { 1 };
        for dx in 0..side {
            for dz in 0..side {
                level
                    .writes
                    .insert([origin[0] + dx, origin[1], origin[2] + dz], rest);
            }
        }
        let grown = self.trees.place(feature, &mut level, origin, rng.r#gen());
        if !grown || level.writes.keys().any(|&at| self.block(at).is_none()) {
            return false;
        }
        if !self.structure_grow_event(origin, feature, &level.writes) {
            return false;
        }
        self.write_growth(level);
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
        let darken = self.sky_dimming();
        let decision = self.with_world(|w| self.soil_decision(w, pos, darken));
        self.apply_soil(pos, state, decision);
    }

    /// `SpreadingSnowyDirtBlock.randomTick`: решение по одному виду мира, без
    /// записи. Четыре попытки распространения в ванили пишут сразу, но запись
    /// дёрна поверх земли не меняет ни свет, ни покров других попыток (оба
    /// блока непрозрачны), поэтому итог тот же.
    pub(super) fn soil_decision(&self, w: &WorldView<'_>, pos: [i32; 3], darken: i32) -> Soil {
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
        // `getMaxLocalRawBrightness`: ночью и в грозу дёрн не расползается.
        let above = [pos[0], pos[1] + 1, pos[2]];
        let sky = i32::from(w.sky_light_at(above).unwrap_or(0)) - darken;
        let lit = sky.max(i32::from(w.block_light_at(above).unwrap_or(0)));
        if lit < 9 || dirt.is_none() {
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
        let vines = name == "minecraft:cave_vines";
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
        let mut tip = pl.with_prop(tip, "age", &next_age).unwrap_or(tip);
        // `CaveVinesBlock.getGrowIntoState`: ягоды бывают только у новой верхушки.
        if vines && rand::random::<f32>() < 0.11 {
            tip = pl.with_prop(tip, "berries", "true").unwrap_or(tip);
        }
        let stem = if vines {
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

    /// `BambooStalkBlock.randomTick` и `BambooSaplingBlock.randomTick`.
    pub(super) fn tick_bamboo(&self, pos: [i32; 3], state: u32) {
        let above = [pos[0], pos[1] + 1, pos[2]];
        if self.survival.placement.prop(state, "stage") == Some("1")
            || !rand::random::<u32>().is_multiple_of(3)
            || !self.vine_is_air(above)
            || self.with_world(|w| w.max_light_at(above)) < 9
        {
            return;
        }
        let mut g = bonemeal::Growth::new(self);
        if self.state_name(state) == "minecraft:bamboo_sapling" {
            if self.sprout_bamboo(&mut g, pos).is_none() {
                return;
            }
        } else {
            let height = 1
                + (1..=16)
                    .take_while(|n| {
                        self.block([pos[0], pos[1] - n, pos[2]])
                            .is_some_and(|s| self.state_name(s) == "minecraft:bamboo")
                    })
                    .count() as i32;
            if height >= 16 {
                return;
            }
            self.grow_bamboo(&mut g, pos, height);
        }
        let Some(&top) = g.writes.get(&above) else {
            return;
        };
        let Some(top) = self.state_event(Event::BlockSpread, above, top, || world_events::xyz(pos))
        else {
            return;
        };
        g.writes.insert(above, top);
        self.write_growth(g);
    }

    /// `MushroomBlock.randomTick`: гриб бредёт четыре шага и садится там,
    /// куда дошёл.
    pub(super) fn tick_mushroom(&self, pos: [i32; 3], state: u32) {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        if rng.gen_range(0..25) != 0 {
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
        let fits = |at: [i32; 3]| {
            let below = [at[0], at[1] - 1, at[2]];
            self.vine_is_air(at)
                && self.block(below).is_some_and(|s| {
                    let soil = self.state_name(s);
                    self.survival
                        .block_tags
                        .get("minecraft:overrides_mushroom_light_requirement")
                        .is_some_and(|t| t.contains(soil))
                        || self.with_world(|w| w.max_light_at(at)) < 13
                            && self.light.dampening(s) >= 15
                })
        };
        let mut from = pos;
        let mut step = |from: [i32; 3]| {
            [
                from[0] + rng.gen_range(-1..=1),
                from[1] + rng.gen_range(0..2) - rng.gen_range(0..2),
                from[2] + rng.gen_range(-1..=1),
            ]
        };
        let mut target = step(from);
        for _ in 0..4 {
            if fits(target) {
                from = target;
            }
            target = step(from);
        }
        if fits(target) {
            self.spread_block(target, state, pos);
        }
    }

    /// `CropBlock.getGrowthSpeed` в виде `25 / скорость + 1`.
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
        // Соседи своего вида по обеим осям или хоть один по диагонали.
        let diagonal = || {
            [(-1, -1), (-1, 1), (1, -1), (1, 1)]
                .iter()
                .any(|(dx, dz)| same([pos[0] + dx, pos[1], pos[2] + dz]))
        };
        if x && z || diagonal() {
            fertility *= 0.5;
        }
        ((25.0 / fertility).floor() as u32).saturating_add(1).max(1)
    }
}
