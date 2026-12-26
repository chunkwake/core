//! Костная мука: `BoneMealItem` и правила всех `BonemealableBlock`.

use super::*;

/// Бамбук выше шестнадцати не растёт.
const BAMBOO_MAX: i32 = 16;
/// Наибольший возраст растущей верхушки (`GrowingPlantHeadBlock.MAX_AGE`).
const TIP_AGE: u32 = 25;

/// Мир вместе с ещё не записанными блоками роста: правило ванили видит свои
/// правки сразу, а игра получает их одним удобрением, которое можно отменить.
pub(super) struct Growth<'a> {
    pub(super) plan: &'a PlayPlan,
    pub(super) writes: FastMap<[i32; 3], u32>,
    pub(super) tiles: Vec<([i32; 3], BlockEntity)>,
}

impl<'a> Growth<'a> {
    pub(super) fn new(plan: &'a PlayPlan) -> Self {
        Self {
            plan,
            writes: FastMap::default(),
            tiles: Vec::new(),
        }
    }

    fn at(&self, pos: [i32; 3]) -> u32 {
        self.writes
            .get(&pos)
            .copied()
            .or_else(|| self.plan.block(pos))
            .unwrap_or(AIR)
    }

    fn name(&self, pos: [i32; 3]) -> &'a str {
        self.plan.state_name(self.at(pos))
    }

    fn put(&mut self, pos: [i32; 3], state: u32) {
        self.writes.insert(pos, state);
    }

    fn prop(&self, state: u32, key: &str) -> Option<&'a str> {
        self.plan.survival.placement.prop(state, key)
    }

    fn number(&self, state: u32, key: &str) -> u32 {
        self.prop(state, key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    /// Состояние с новыми свойствами; чужие свойства пропускаются.
    fn with(&self, state: u32, props: &[(&str, &str)]) -> u32 {
        let pl = &self.plan.survival.placement;
        props
            .iter()
            .fold(state, |s, (k, v)| pl.with_prop(s, k, v).unwrap_or(s))
    }

    fn default_of(&self, name: &str) -> Option<u32> {
        self.plan.survival.block_defaults.get(name).copied()
    }

    /// `isEmptyBlock` внутри высоты мира.
    fn free(&self, pos: [i32; 3]) -> bool {
        self.inside(pos) && is_air(self.name(pos))
    }

    fn inside(&self, pos: [i32; 3]) -> bool {
        let min = self.plan.min_y();
        (min..min + self.plan.template().height() as i32).contains(&pos[1])
    }

    /// `getFluidState().isSourceOfType(WATER)`.
    fn water_source(&self, pos: [i32; 3]) -> bool {
        crate::fluids::state_fluid(&self.plan.survival.placement, self.at(pos))
            .is_some_and(|f| f.source && f.kind == crate::fluids::Kind::Water)
    }

    fn tagged(&self, pos: [i32; 3], tag: &str) -> bool {
        self.plan
            .survival
            .block_tags
            .get(tag)
            .is_some_and(|t| t.contains(self.name(pos)))
    }

    fn survives(&self, state: u32, pos: [i32; 3]) -> bool {
        let pl = &self.plan.survival.placement;
        pl.support.survives(pl, state, pos, &|q| self.at(q))
    }
}

impl chunkwake_worldgen::feature::Level for Growth<'_> {
    fn min_y(&self) -> i32 {
        self.plan.min_y()
    }
    fn height(&self) -> i32 {
        self.plan.template().height() as i32
    }
    fn get(&self, x: i32, y: i32, z: i32) -> u32 {
        self.at([x, y, z])
    }
    fn set(&mut self, x: i32, y: i32, z: i32, state: u32) {
        self.put([x, y, z], state);
    }
    fn can_write(&self, x: i32, z: i32) -> bool {
        self.plan.block([x, self.plan.min_y(), z]).is_some()
    }
    fn surface(&self, kind: chunkwake_worldgen::feature::Heightmap, x: i32, z: i32) -> i32 {
        use chunkwake_worldgen::feature::Heightmap;
        let min = self.plan.min_y();
        for y in (min..min + self.plan.template().height() as i32).rev() {
            let name = self.name([x, y, z]);
            let leaves =
                matches!(kind, Heightmap::MotionBlockingNoLeaves) && name.ends_with("_leaves");
            if !name.ends_with(":air") && !leaves {
                return y + 1;
            }
        }
        min
    }
    fn sea_level(&self) -> i32 {
        self.plan.login.spawn.sea_level
    }
    fn biome(&self, x: i32, y: i32, z: i32) -> u32 {
        let world = self.plan.dim_state().edited.read().unwrap();
        let column = world
            .get(&(x.div_euclid(16), z.div_euclid(16)))
            .map_or(self.plan.template(), |(column, _)| column);
        let ry = (y - self.plan.min_y()).clamp(0, column.height() as i32 - 1) as usize;
        column.sections[ry / 16].biome_at(
            x.rem_euclid(16) as usize / 4,
            ry % 16 / 4,
            z.rem_euclid(16) as usize / 4,
        )
    }
    fn set_block_entity(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        id: &str,
        nbt: chunkwake_world::nbt::Compound,
    ) {
        self.tiles.push((
            [x, y, z],
            BlockEntity {
                id: id.to_owned(),
                nbt,
            },
        ));
    }
}

fn is_air(name: &str) -> bool {
    matches!(
        name,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    )
}

fn up([x, y, z]: [i32; 3], by: i32) -> [i32; 3] {
    [x, y + by, z]
}

fn roll(n: u32) -> u32 {
    rand::Rng::gen_range(&mut rand::thread_rng(), 0..n)
}

/// На сколько стадий мука растит посев (`getBonemealAgeIncrease`): 2–5, у
/// свёклы втрое меньше с отбросом дроби, у факельника ровно одна.
pub(super) fn crop_increase(name: &str, r4: u32) -> u32 {
    match name {
        "minecraft:beetroots" => (r4 % 4).div_ceil(3),
        "minecraft:torchflower_crop" => 1,
        _ => 2 + r4 % 4,
    }
}

/// Верхушка и направление роста по стеблю (`GrowingPlantBodyBlock`).
fn tip_of(body: &str) -> Option<(&'static str, i32)> {
    match body {
        "minecraft:kelp_plant" => Some(("minecraft:kelp", 1)),
        "minecraft:twisting_vines_plant" => Some(("minecraft:twisting_vines", 1)),
        "minecraft:weeping_vines_plant" => Some(("minecraft:weeping_vines", -1)),
        _ => None,
    }
}

#[own_unit]
impl PlayPlan {
    /// `BoneMealItem.growCrop`: `true` — мука потрачена, даже если случай
    /// не дал роста.
    pub(super) fn bonemeal_at(&self, pos: [i32; 3]) -> bool {
        let mut g = Growth::new(self);
        let Some(feature) = self.fertilize(&mut g, pos) else {
            return false;
        };
        if g.writes.is_empty() {
            return true;
        }
        let allowed = match feature {
            Some(feature) => self.structure_grow_event(pos, feature, &g.writes),
            None => {
                self.fertilize_event(&g.writes.iter().map(|(&p, &s)| (p, s)).collect::<Vec<_>>())
            }
        };
        if allowed {
            let grown = (self.block(pos), g.writes.get(&pos).copied());
            self.write_growth(g);
            // `StemBlock.performBonemeal`: созревший стебель сразу тикает.
            if let (Some(_), Some(state)) = grown
                && matches!(
                    self.state_name(state),
                    "minecraft:pumpkin_stem" | "minecraft:melon_stem"
                )
                && self.survival.placement.prop(state, "age") == Some("7")
            {
                self.tick_plant(pos, state);
            }
        }
        true
    }

    /// `BoneMealItem.useOn`: по растению или под воду у твёрдой грани.
    /// Клетка, где сработала мука, — для зелёных искр.
    pub(super) fn use_bone_meal(
        &self,
        player: Uuid,
        pos: [i32; 3],
        face: usize,
    ) -> Option<[i32; 3]> {
        if world_events::bonemealing(player, || self.bonemeal_at(pos)) {
            return Some(pos);
        }
        let sturdy = self
            .block(pos)
            .is_some_and(|s| face < 6 && self.survival.placement.sturdy(s, face));
        if !sturdy {
            return None;
        }
        let at = crate::redstone::step(pos, face);
        world_events::bonemealing(player, || self.bonemeal_water(at, Some(face))).then_some(at)
    }

    /// Записывает рост снизу вверх, чтобы опора ставилась раньше верха.
    pub(super) fn write_growth(&self, g: Growth<'_>) {
        let mut writes: Vec<([i32; 3], u32)> = g.writes.into_iter().collect();
        writes.sort_unstable_by_key(|(p, _)| (p[1], p[0], p[2]));
        let mut woken = Vec::new();
        for (at, state) in writes {
            let old = self.block(at);
            if old != Some(state) {
                self.set_block(at, state);
                self.wake_into(&mut woken, at, old.unwrap_or(AIR));
            }
        }
        // `Level.setBlock` без флага 16: соседи меняют форму (мох, лианы).
        self.redstone_update(&woken);
        for (at, tile) in g.tiles {
            self.set_block_entity(at, Some(tile));
        }
    }

    /// Правила одного блока: `None` — `isValidBonemealTarget` отказал, иначе
    /// рост лежит в `g`, а имя фичи — для события большого гриба.
    fn fertilize(&self, g: &mut Growth<'_>, pos: [i32; 3]) -> Option<Option<&'static str>> {
        let state = self.block(pos)?;
        let state = g.writes.get(&pos).copied().unwrap_or(state);
        let name = self.state_name(state);
        if crate::plants::tree_wood(name).is_some() || name.ends_with("azalea") {
            return self.fertilize_sapling(pos, state, name).then_some(None);
        }
        let above = up(pos, 1);
        match name {
            "minecraft:wheat"
            | "minecraft:carrots"
            | "minecraft:potatoes"
            | "minecraft:beetroots"
            | "minecraft:pumpkin_stem"
            | "minecraft:melon_stem"
            | "minecraft:torchflower_crop" => {
                let max = u32::from(crate::plants::age_limit(name)?);
                let age = g.number(state, "age");
                if age >= max {
                    return None;
                }
                let next = (age + crop_increase(name, roll(4))).min(max);
                if name == "minecraft:torchflower_crop" && next == max {
                    g.put(pos, g.default_of("minecraft:torchflower")?);
                } else if next != age {
                    g.put(pos, g.with(state, &[("age", &next.to_string())]));
                }
            }
            "minecraft:sweet_berry_bush" | "minecraft:cocoa" | "minecraft:shelf_mushroom" => {
                let max = match name {
                    "minecraft:sweet_berry_bush" => 3,
                    "minecraft:cocoa" => 2,
                    _ => 1,
                };
                let age = g.number(state, "age");
                if age >= max {
                    return None;
                }
                g.put(pos, g.with(state, &[("age", &(age + 1).to_string())]));
            }
            "minecraft:pitcher_crop" => {
                let lower = if g.prop(state, "half") == Some("lower") {
                    pos
                } else {
                    up(pos, -1)
                };
                if !self.grow_pitcher(g, lower) {
                    return None;
                }
            }
            "minecraft:cave_vines" | "minecraft:cave_vines_plant" => {
                if g.prop(state, "berries") == Some("true") {
                    return None;
                }
                g.put(pos, g.with(state, &[("berries", "true")]));
            }
            "minecraft:kelp"
            | "minecraft:twisting_vines"
            | "minecraft:weeping_vines"
            | "minecraft:kelp_plant"
            | "minecraft:twisting_vines_plant"
            | "minecraft:weeping_vines_plant" => return self.fertilize_tip(g, pos, name),
            "minecraft:bamboo_sapling" => {
                if !g.free(above) {
                    return None;
                }
                self.sprout_bamboo(g, pos)?;
            }
            "minecraft:bamboo" => {
                let count = |g: &Growth<'_>, dy: i32| {
                    (1..=BAMBOO_MAX)
                        .take_while(|n| g.name(up(pos, n * dy)) == name)
                        .count() as i32
                };
                let (mut over, under) = (count(g, 1), count(g, -1));
                let ripe = |g: &Growth<'_>, over: i32| {
                    let top = up(pos, over);
                    over + under + 1 >= BAMBOO_MAX
                        || g.prop(g.at(top), "stage") == Some("1")
                        || !g.free(up(top, 1))
                };
                if ripe(g, over) {
                    return None;
                }
                for _ in 0..1 + roll(2) {
                    if ripe(g, over) {
                        break;
                    }
                    self.grow_bamboo(g, up(pos, over), over + under + 1);
                    over += 1;
                }
            }
            "minecraft:big_dripleaf" | "minecraft:big_dripleaf_stem" => {
                let mut leaf = pos;
                while g.name(leaf) == "minecraft:big_dripleaf_stem" {
                    leaf = up(leaf, 1);
                }
                let next = up(leaf, 1);
                if g.name(leaf) != "minecraft:big_dripleaf" || !dripleaf_room(g, next) {
                    return None;
                }
                let facing = g.prop(state, "facing").unwrap_or("north");
                put_dripleaf(g, "minecraft:big_dripleaf_stem", leaf, facing)?;
                put_dripleaf(g, "minecraft:big_dripleaf", next, facing)?;
            }
            "minecraft:small_dripleaf" => {
                let lower = if g.prop(state, "half") == Some("upper") {
                    up(pos, -1)
                } else {
                    pos
                };
                let facing = g.prop(g.at(lower), "facing").unwrap_or("north");
                // Верхняя половина уходит до посадки: на её месте вода или пусто.
                let top = up(lower, 1);
                let rest = if g.water_source(top) {
                    g.default_of("minecraft:water")?
                } else {
                    AIR
                };
                g.put(top, rest);
                let height = 2 + roll(4) as i32;
                let room = (0..height)
                    .take_while(|&n| dripleaf_room(g, up(lower, n)))
                    .count() as i32;
                for n in 0..room - 1 {
                    put_dripleaf(g, "minecraft:big_dripleaf_stem", up(lower, n), facing)?;
                }
                put_dripleaf(
                    g,
                    "minecraft:big_dripleaf",
                    up(lower, (room - 1).max(0)),
                    facing,
                )?;
            }
            "minecraft:moss_block" | "minecraft:pale_moss_block" => {
                if !g.free(above) {
                    return None;
                }
                let feature = if name == "minecraft:moss_block" {
                    "moss_patch_bonemeal"
                } else {
                    "pale_moss_patch_bonemeal"
                };
                self.trees.place(feature, g, above, rand::random());
            }
            "minecraft:crimson_nylium" | "minecraft:warped_nylium" => {
                if !g.free(above) {
                    return None;
                }
                self.trees
                    .place("nylium_bonemeal", g, above, rand::random());
            }
            "minecraft:grass_block" => {
                if !g.free(above) {
                    return None;
                }
                self.fertilize_grass(g, pos);
            }
            "minecraft:short_grass" | "minecraft:fern" => {
                let tall = g.default_of(if name == "minecraft:fern" {
                    "minecraft:large_fern"
                } else {
                    "minecraft:tall_grass"
                })?;
                if !g.free(above) || !g.survives(tall, pos) {
                    return None;
                }
                put_double(g, tall, pos);
            }
            "minecraft:seagrass" => {
                if g.name(above) != "minecraft:water" {
                    return None;
                }
                let tall = g.default_of("minecraft:tall_seagrass")?;
                put_double(g, tall, pos);
            }
            "minecraft:short_dry_grass" => {
                g.put(pos, g.default_of("minecraft:tall_dry_grass")?);
            }
            "minecraft:tall_dry_grass" | "minecraft:bush" | "minecraft:firefly_bush" => {
                let child = if name == "minecraft:tall_dry_grass" {
                    g.default_of("minecraft:short_dry_grass")?
                } else {
                    state
                };
                let mut sides = [2, 3, 4, 5];
                rand::seq::SliceRandom::shuffle(&mut sides[..], &mut rand::thread_rng());
                let to = sides
                    .iter()
                    .map(|&d| crate::redstone::step(pos, d))
                    .find(|&p| g.free(p) && g.survives(child, p))?;
                g.put(to, child);
            }
            "minecraft:pink_petals" | "minecraft:wildflowers" => {
                let amount = g.number(state, "flower_amount");
                if amount < 4 {
                    g.put(
                        pos,
                        g.with(state, &[("flower_amount", &(amount + 1).to_string())]),
                    );
                } else {
                    self.pop_resource(pos, Stack::new(self.item_id(name)?, 1));
                }
            }
            "minecraft:sunflower"
            | "minecraft:lilac"
            | "minecraft:rose_bush"
            | "minecraft:peony" => {
                self.pop_resource(pos, Stack::new(self.item_id(name)?, 1));
            }
            "minecraft:brown_mushroom" | "minecraft:red_mushroom" => {
                let (feature, radius) = if name == "minecraft:brown_mushroom" {
                    ("huge_brown_mushroom", 3)
                } else {
                    ("huge_red_mushroom", 2)
                };
                if !g.inside(up(pos, radius + 4)) {
                    return None;
                }
                if rand::random::<f32>() < 0.4 {
                    self.grow_huge(g, pos, feature);
                    return Some(Some(feature));
                }
            }
            "minecraft:crimson_fungus" | "minecraft:warped_fungus" => {
                let (feature, soil) = if name == "minecraft:crimson_fungus" {
                    ("crimson_fungus_planted", "minecraft:crimson_nylium")
                } else {
                    ("warped_fungus_planted", "minecraft:warped_nylium")
                };
                if g.name(up(pos, -1)) != soil || !g.inside(above) {
                    return None;
                }
                if rand::random::<f32>() < 0.4 {
                    self.grow_huge(g, pos, feature);
                    return Some(Some(feature));
                }
            }
            "minecraft:netherrack" => {
                if self.light.dampening(g.at(above)) > 0 {
                    return None;
                }
                let near = |g: &Growth<'_>, kind: &str| cube(pos).any(|p| g.name(p) == kind);
                let kind = match (
                    near(g, "minecraft:crimson_nylium"),
                    near(g, "minecraft:warped_nylium"),
                ) {
                    (true, true) if rand::random() => "minecraft:warped_nylium",
                    (true, _) => "minecraft:crimson_nylium",
                    (_, true) => "minecraft:warped_nylium",
                    _ => return None,
                };
                g.put(pos, g.default_of(kind)?);
            }
            "minecraft:rooted_dirt" => {
                let below = up(pos, -1);
                if !g.free(below) {
                    return None;
                }
                g.put(below, g.default_of("minecraft:hanging_roots")?);
            }
            "minecraft:mangrove_leaves" => {
                let below = up(pos, -1);
                if !g.free(below) {
                    return None;
                }
                let bud = g.default_of("minecraft:mangrove_propagule")?;
                g.put(below, g.with(bud, &[("hanging", "true"), ("age", "0")]));
            }
            "minecraft:pale_hanging_moss" => {
                let mut tip = pos;
                while g.name(up(tip, -1)) == name {
                    tip = up(tip, -1);
                }
                if !g.free(up(tip, -1)) {
                    return None;
                }
                g.put(tip, g.with(g.at(tip), &[("tip", "false")]));
                g.put(up(tip, -1), g.with(state, &[("tip", "true")]));
            }
            "minecraft:pale_moss_carpet" => {
                if g.prop(state, "bottom") != Some("true") {
                    return None;
                }
                let topper = self.carpet_topper(g, pos, || true)?;
                g.put(above, topper);
            }
            "minecraft:glow_lichen" => self.spread_lichen(g, pos, state)?,
            "minecraft:sea_pickle" => {
                let coral = |g: &Growth<'_>, p| g.tagged(up(p, -1), "minecraft:coral_blocks");
                if g.prop(state, "waterlogged") != Some("true") || !coral(g, pos) {
                    return None;
                }
                let base = g.default_of(name)?;
                // Ромб шириной 1–3–5–3–1 в двух слоях.
                for dx in -2i32..=2 {
                    let half = 2 - dx.abs();
                    for dz in -half..=half {
                        for dy in -1..=0 {
                            let p = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                            if p != pos
                                && roll(6) == 0
                                && g.name(p) == "minecraft:water"
                                && coral(g, p)
                            {
                                let n = (1 + roll(4)).to_string();
                                g.put(p, g.with(base, &[("pickles", &n), ("waterlogged", "true")]));
                            }
                        }
                    }
                }
                g.put(pos, g.with(state, &[("pickles", "4")]));
            }
            _ => return None,
        }
        Some(None)
    }

    /// `SaplingBlock` и `AzaleaBlock`: пишут сами, со своими событиями.
    fn fertilize_sapling(&self, pos: [i32; 3], state: u32, name: &str) -> bool {
        let pl = &self.survival.placement;
        let above = up(pos, 1);
        if name.ends_with("azalea") {
            let wet = self
                .block(above)
                .is_none_or(|s| crate::fluids::state_fluid(pl, s).is_some());
            if wet {
                return false;
            }
            if rand::random::<f32>() < 0.45 {
                self.grow_tree(pos, state, "azalea");
            }
            return true;
        }
        let Some(wood) = crate::plants::tree_wood(name) else {
            return false;
        };
        if pl.prop(state, "hanging") == Some("true") {
            // `MangrovePropaguleBlock`: висячий росток растёт наверняка.
            return pl.prop(state, "age") != Some("4") && {
                self.advance_sapling(pos, state, wood);
                true
            };
        }
        if matches!(wood, "dark_oak" | "pale_oak") && self.sapling_square(pos, state).is_none() {
            return false;
        }
        if rand::random::<f32>() < 0.45 {
            self.advance_sapling(pos, state, wood);
        }
        true
    }

    /// `GrowingPlantHeadBlock`/`GrowingPlantBodyBlock.performBonemeal`.
    fn fertilize_tip(
        &self,
        g: &mut Growth<'_>,
        pos: [i32; 3],
        name: &str,
    ) -> Option<Option<&'static str>> {
        let (tip_name, dy) = match tip_of(name) {
            Some(tip) => tip,
            None => (name, crate::plants::climbing_tip(name)?.1),
        };
        let mut tip = pos;
        while g.name(tip) == name && name != tip_name {
            tip = up(tip, dy);
        }
        if g.name(tip) != tip_name {
            return None;
        }
        let kelp = tip_name == "minecraft:kelp";
        let open = |g: &Growth<'_>, p: [i32; 3]| {
            g.inside(p)
                && if kelp {
                    g.name(p) == "minecraft:water"
                } else {
                    is_air(g.name(p))
                }
        };
        if !open(g, up(tip, dy)) {
            return None;
        }
        // `NetherVines.getBlocksToGrowWhenBonemealed`: шанс падает в 0.826 раза.
        let mut steps = 1;
        if !kelp {
            steps = 0;
            let mut chance = 1.0;
            while rand::random::<f64>() < chance {
                chance *= 0.826;
                steps += 1;
            }
        }
        let stem = g.default_of(crate::plants::climbing_tip(tip_name)?.0)?;
        let head = g.at(tip);
        let mut age = g.number(head, "age");
        for _ in 0..steps {
            let next = up(tip, dy);
            if !open(g, next) {
                break;
            }
            age = (age + 1).min(TIP_AGE);
            g.put(tip, stem);
            g.put(next, g.with(head, &[("age", &age.to_string())]));
            tip = next;
        }
        Some(None)
    }

    /// `GrassBlock.performBonemeal`: 128 блужданий, чем дальше, тем длиннее.
    fn fertilize_grass(&self, g: &mut Growth<'_>, pos: [i32; 3]) {
        'walk: for step in 0..128 {
            let mut at = up(pos, 1);
            for _ in 0..step / 16 {
                let r = |n: u32| roll(n) as i32;
                at = [
                    at[0] + r(3) - 1,
                    at[1] + (r(3) - 1) * r(3) / 2,
                    at[2] + r(3) - 1,
                ];
                if g.name(up(at, -1)) != "minecraft:grass_block" || self.full_cube(g.at(at)) {
                    continue 'walk;
                }
            }
            if g.name(at) == "minecraft:short_grass" && roll(10) == 0 {
                let _ = self.fertilize(g, at);
            }
            if !g.free(at) {
                continue;
            }
            if rand::random::<f32>() < 0.125 {
                let biome = self.biome_name_at(at).unwrap_or_default();
                let flowers = self.trees.flowers(&biome);
                if let Some(flower) = flowers.get(roll(flowers.len().max(1) as u32) as usize) {
                    self.trees.place(flower, g, at, rand::random());
                }
            } else {
                self.trees.place("grass", g, at, rand::random());
            }
        }
    }

    /// `BoneMealItem.growWaterPlant`: водоросли и кораллы вокруг клетки воды.
    /// `face` — грань, по которой щёлкнул игрок; у раздатчика её нет.
    pub(super) fn bonemeal_water(&self, pos: [i32; 3], face: Option<usize>) -> bool {
        let full = |g: &Growth<'_>, p: [i32; 3]| {
            g.name(p) == "minecraft:water" && g.number(g.at(p), "level").wrapping_sub(1) >= 7
        };
        let mut g = Growth::new(self);
        if !full(&g, pos) {
            return false;
        }
        let Some(seagrass) = g.default_of("minecraft:seagrass") else {
            return false;
        };
        let pick = |tag: &str| {
            let names = self.survival.block_tags.get(tag)?;
            let mut names: Vec<&str> = names.iter().map(|n| n.as_ref()).collect();
            names.sort_unstable();
            let name = names.get(roll(names.len().max(1) as u32) as usize)?;
            self.survival.block_defaults.get(*name).copied()
        };
        let side = |d: usize| Self::vine_face(d);
        'walk: for step in 0..128 {
            let mut at = pos;
            for _ in 0..step / 16 {
                let r = |n: u32| roll(n) as i32;
                at = [
                    at[0] + r(3) - 1,
                    at[1] + (r(3) - 1) * r(3) / 2,
                    at[2] + r(3) - 1,
                ];
                if self.full_cube(g.at(at)) {
                    continue 'walk;
                }
            }
            let mut plant = seagrass;
            let corals = self.biome_name_at(at).is_some_and(|b| {
                self.survival
                    .biome_tags
                    .get("minecraft:produces_corals_from_bonemeal")
                    .is_some_and(|t| t.contains(b.as_str()))
            });
            if corals {
                if let (0, Some(face @ 2..)) = (step, face) {
                    plant = pick("minecraft:wall_corals").unwrap_or(plant);
                    plant = g.with(plant, &[("facing", side(face))]);
                } else if roll(4) == 0 {
                    plant = pick("minecraft:underwater_bonemeals").unwrap_or(plant);
                }
            }
            let wall = self
                .survival
                .block_tags
                .get("minecraft:wall_corals")
                .is_some_and(|t| t.contains(self.state_name(plant)));
            for _ in 0..if wall { 4 } else { 0 } {
                if g.survives(plant, at) {
                    break;
                }
                plant = g.with(plant, &[("facing", side(2 + roll(4) as usize))]);
            }
            if !g.survives(plant, at) {
                continue;
            }
            if full(&g, at) {
                g.put(at, plant);
            } else if g.name(at) == "minecraft:seagrass" && roll(10) == 0 {
                let _ = self.fertilize(&mut g, at);
            }
        }
        let list: Vec<_> = g.writes.iter().map(|(&p, &s)| (p, s)).collect();
        if self.fertilize_event(&list) {
            self.write_growth(g);
        }
        true
    }

    /// `isCollisionShapeFullBlock`: все шесть граней полные.
    fn full_cube(&self, state: u32) -> bool {
        (0..6).all(|d| self.survival.placement.sturdy(state, d))
    }

    /// Огромный гриб на месте малого; не поместился — малый остаётся.
    fn grow_huge(&self, g: &mut Growth<'_>, pos: [i32; 3], feature: &str) {
        g.put(pos, AIR);
        self.trees.place(feature, g, pos, rand::random());
        if g.writes.len() == 1 && g.at(pos) == AIR {
            g.writes.clear();
        }
    }

    /// `BambooSaplingBlock.growBamboo`: росток становится стеблем.
    pub(super) fn sprout_bamboo(&self, g: &mut Growth<'_>, pos: [i32; 3]) -> Option<()> {
        let bamboo = g.default_of("minecraft:bamboo")?;
        g.put(pos, bamboo);
        g.put(up(pos, 1), g.with(bamboo, &[("leaves", "small")]));
        Some(())
    }

    /// `BambooStalkBlock.growBamboo`: новый верх над `pos`; `height` — рост
    /// стебля вместе с `pos`.
    pub(super) fn grow_bamboo(&self, g: &mut Growth<'_>, pos: [i32; 3], height: i32) {
        const NAME: &str = "minecraft:bamboo";
        let Some(base) = g.default_of(NAME) else {
            return;
        };
        let (below, deep) = (up(pos, -1), up(pos, -2));
        let mut leaves = "none";
        if height >= 1 {
            let bare = g.name(below) != NAME || g.prop(g.at(below), "leaves") == Some("none");
            leaves = if bare { "small" } else { "large" };
            if !bare && g.name(deep) == NAME {
                g.put(below, g.with(g.at(below), &[("leaves", "small")]));
                g.put(deep, g.with(g.at(deep), &[("leaves", "none")]));
            }
        }
        let thick = g.prop(g.at(pos), "age") == Some("1") || g.name(deep) == NAME;
        let done = height == BAMBOO_MAX - 1 || height >= 11 && rand::random::<f32>() < 0.25;
        let flag = |on: bool| if on { "1" } else { "0" };
        g.put(
            up(pos, 1),
            g.with(
                base,
                &[
                    ("age", flag(thick)),
                    ("leaves", leaves),
                    ("stage", flag(done)),
                ],
            ),
        );
        // `updateShape`: толстый верх утолщает весь стебель под собой.
        let mut at = pos;
        while thick && g.name(at) == NAME && g.prop(g.at(at), "age") == Some("0") {
            g.put(at, g.with(g.at(at), &[("age", "1")]));
            at = up(at, -1);
        }
    }

    /// `PitcherCropBlock.grow` на стадию; `false` — расти некуда или темно.
    pub(super) fn grow_pitcher(&self, g: &mut Growth<'_>, pos: [i32; 3]) -> bool {
        let state = g.at(pos);
        let above = up(pos, 1);
        let age = g.number(state, "age") + 1;
        if g.name(pos) != "minecraft:pitcher_crop"
            || g.prop(state, "half") != Some("lower")
            || age > 4
            || !g.inside(above)
            || self.with_world(|w| w.max_light_at(pos)) < 8
            || age >= 3 && !is_air(g.name(above)) && g.name(above) != "minecraft:pitcher_crop"
        {
            return false;
        }
        let next = g.with(state, &[("age", &age.to_string())]);
        g.put(pos, next);
        if age >= 3 {
            g.put(above, g.with(next, &[("half", "upper")]));
        }
        true
    }

    /// `MossyCarpetBlock.createTopperWithSideChance`: верхний ярус ковра;
    /// `side` решает судьбу каждой стороны (мука берёт все, посадка — половину).
    pub(super) fn carpet_topper(
        &self,
        g: &Growth<'_>,
        pos: [i32; 3],
        side: impl Fn() -> bool,
    ) -> Option<u32> {
        let take = side;
        const NAME: &str = "minecraft:pale_moss_carpet";
        let above = up(pos, 1);
        let over = g.at(above);
        let pl = &self.survival.placement;
        let fits = if g.name(above) == NAME {
            g.prop(over, "bottom") != Some("true")
        } else {
            pl.support.replaceable(pl, over)
        };
        if !fits || !g.inside(above) {
            return None;
        }
        let mut out = g.with(g.default_of(NAME)?, &[("bottom", "false")]);
        let mut any = false;
        for d in 2..6 {
            let side = Self::vine_face(d);
            // Настенный мох держится, только если ниже он тянется той же стороной.
            let held = pl.sturdy(g.at(crate::redstone::step(above, d)), d ^ 1)
                && !(g.name(pos) == NAME && g.prop(g.at(pos), side) == Some("none"));
            let top = g.at(up(above, 1));
            let tall = g.name(up(above, 1)) == NAME
                && g.prop(top, side) != Some("none")
                && g.prop(top, "bottom") != Some("true");
            let value = match (held, tall) {
                (false, _) => "none",
                (_, true) => "tall",
                _ => "low",
            };
            let value = if held && take() { value } else { "none" };
            any |= value != "none";
            out = g.with(out, &[(side, value)]);
        }
        (any && out != over).then_some(out)
    }

    /// `MultifaceSpreader`: с любой грани лишайника на клетку рядом.
    fn spread_lichen(&self, g: &mut Growth<'_>, pos: [i32; 3], state: u32) -> Option<()> {
        const NAME: &str = "minecraft:glow_lichen";
        let side = |d: usize| if d == 0 { "down" } else { Self::vine_face(d) };
        let has = |g: &Growth<'_>, s: u32, d: usize| g.prop(s, side(d)) == Some("true");
        let fits = |g: &Growth<'_>, p: [i32; 3], d: usize| {
            let name = g.name(p);
            g.inside(p)
                && (is_air(name)
                    || name == NAME && !has(g, g.at(p), d)
                    || name == "minecraft:water" && g.water_source(p))
                && self
                    .survival
                    .placement
                    .sturdy(g.at(crate::redstone::step(p, d)), d ^ 1)
        };
        let mut faces = [0, 1, 2, 3, 4, 5];
        let mut toward = faces;
        let rng = &mut rand::thread_rng();
        rand::seq::SliceRandom::shuffle(&mut faces[..], rng);
        for from in faces.into_iter().filter(|&f| has(g, state, f)) {
            rand::seq::SliceRandom::shuffle(&mut toward[..], rng);
            for to in toward {
                if to / 2 == from / 2 || has(g, state, to) {
                    continue;
                }
                let next = crate::redstone::step(pos, to);
                let spots = [
                    (pos, to),
                    (next, from),
                    (crate::redstone::step(next, from), to ^ 1),
                ];
                if let Some((p, d)) = spots.into_iter().find(|&(p, d)| fits(g, p, d)) {
                    let base = if g.name(p) == NAME {
                        g.at(p)
                    } else {
                        let wet = if g.water_source(p) { "true" } else { "false" };
                        g.with(g.default_of(NAME)?, &[("waterlogged", wet)])
                    };
                    g.put(p, g.with(base, &[(side(d), "true")]));
                    return Some(());
                }
            }
        }
        None
    }
}

/// Куб 3×3×3 вокруг клетки.
fn cube([x, y, z]: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    (0..27).map(move |i| [x + i % 3 - 1, y + i / 9 - 1, z + i / 3 % 3 - 1])
}

/// `BigDripleafBlock.canReplace` внутри высоты мира.
fn dripleaf_room(g: &Growth<'_>, pos: [i32; 3]) -> bool {
    let name = g.name(pos);
    g.inside(pos)
        && (is_air(name) || matches!(name, "minecraft:water" | "minecraft:small_dripleaf"))
}

/// Лист или черенок большого капелиста, в воде — заводнённый.
fn put_dripleaf(g: &mut Growth<'_>, name: &str, pos: [i32; 3], facing: &str) -> Option<()> {
    let wet = if g.water_source(pos) { "true" } else { "false" };
    let state = g.with(
        g.default_of(name)?,
        &[("facing", facing), ("waterlogged", wet)],
    );
    g.put(pos, state);
    Some(())
}

/// `DoublePlantBlock.placeAt`: обе половины высокого растения.
fn put_double(g: &mut Growth<'_>, state: u32, pos: [i32; 3]) {
    g.put(pos, g.with(state, &[("half", "lower")]));
    g.put(up(pos, 1), g.with(state, &[("half", "upper")]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beetroot_grows_a_third_as_fast() {
        let grown: Vec<u32> = (0..4)
            .map(|r| crop_increase("minecraft:beetroots", r))
            .collect();
        assert_eq!(grown, [0, 1, 1, 1]);
        assert_eq!(crop_increase("minecraft:wheat", 0), 2);
        assert_eq!(crop_increase("minecraft:wheat", 3), 5);
        assert_eq!(crop_increase("minecraft:torchflower_crop", 3), 1);
    }

    #[test]
    fn cube_covers_every_neighbour_once() {
        let cells: std::collections::HashSet<_> = cube([5, 6, 7]).collect();
        assert_eq!(cells.len(), 27);
        assert!(cells.contains(&[4, 5, 6]) && cells.contains(&[6, 7, 8]));
    }
}
