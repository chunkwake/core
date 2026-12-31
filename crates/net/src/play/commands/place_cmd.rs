//! `/place`: шаблон, configured feature, jigsaw и структура.
//!
//! Запись копится в уровне команды и уходит в мир только после успеха.
//! Отказ (`strict`, неизвестный id, фича не встала) не оставляет кусков.
//! Сборка чанка генератором не вызывается: у структуры и jigsaw свои входы.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::world::failed;
use crate::play::PlayPlan;
use chunkwake_protocol::text::Parser;
use chunkwake_worldgen::feature::{self, Heightmap, Level, StructurePlace};
use chunkwake_worldgen::templates::{self, Mirror, PlaceError, Rotation};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// `/place …`
pub(super) fn place(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let path: Vec<&str> = call.path.iter().map(String::as_str).collect();
    match path.first().copied() {
        Some("template") => template(ctx, call),
        Some("feature") => feature(ctx, call),
        Some("jigsaw") => jigsaw(ctx, call),
        Some("structure") => structure(ctx, call),
        _ => usage("/place <template|feature|jigsaw|structure>"),
    }
}

fn template(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(id_token) = input.word() else {
        return usage("/place template <template> [pos] [rotation] [mirror] [integrity] [seed]");
    };
    let Some(name) = args::safe_resource(id_token) else {
        return red(format!("invalid resource location \"{id_token}\""));
    };
    let origin = match read_pos(ctx, call, &mut input) {
        Ok(pos) => pos,
        Err(outcome) => return outcome,
    };
    let rotation = match input.word() {
        Some(token) => match Rotation::parse(token) {
            Some(rotation) => rotation,
            None => {
                return red(format!(
                    "unknown rotation \"{token}\": use none, clockwise_90, clockwise_180 or counterclockwise_90"
                ));
            }
        },
        None => Rotation::None,
    };
    let mirror = match input.word() {
        Some(token) => match Mirror::parse(token) {
            Some(mirror) => mirror,
            None => {
                return red(format!(
                    "unknown mirror \"{token}\": use none, left_right or front_back"
                ));
            }
        },
        None => Mirror::None,
    };
    let integrity = match input.word() {
        Some(token) => match args::float(token, 0.0, 1.0) {
            Some(value) => value as f32,
            None => return red(format!("integrity {token} is not a number from 0 to 1")),
        },
        None => 1.0,
    };
    let seed = match input.word() {
        Some(token) => match token.parse::<i32>() {
            Ok(value) => value as i64,
            Err(_) => return red(format!("seed {token} is not an integer")),
        },
        None => ctx.plan.active_seed(),
    };
    let strict = match input.word() {
        Some("strict") => true,
        Some(token) => return red(format!("unexpected \"{token}\" after the template seed")),
        None => false,
    };
    if input.word().is_some() {
        return usage(
            "/place template <template> [pos] [rotation] [mirror] [integrity] [seed] [strict]",
        );
    }
    let roots = data_roots(ctx.plan);
    let Some(root) = roots
        .iter()
        .find(|root| data_file(root, "structure", &name, "nbt").is_file())
    else {
        return not_found(&name, "minecraft:structure");
    };
    let palette = palette(ctx);
    let mut level = BufLevel::new(ctx.plan);
    let placed = match templates::place_template(
        root, &palette, &name, &mut level, origin, rotation, mirror, integrity, seed, strict,
    ) {
        Ok(n) => n,
        Err(PlaceError::Strict) => return failed("commands.place.template.failed", Vec::new()),
        Err(PlaceError::Unloaded) => return unloaded(),
        Err(PlaceError::Missing(error)) => return red(error),
    };
    if placed == 0 {
        return failed("commands.place.template.failed", Vec::new());
    }
    level.commit();
    Outcome::Feedback(translate(
        "commands.place.template.success",
        named_at(&name, origin),
    ))
}

fn feature(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(id_token) = input.word() else {
        return usage("/place feature <feature> [pos]");
    };
    let Some(name) = args::safe_resource(id_token) else {
        return red(format!("invalid resource location \"{id_token}\""));
    };
    let origin = match read_pos(ctx, call, &mut input) {
        Ok(pos) => pos,
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage("/place feature <feature> [pos]");
    }
    let data = &ctx.plan.survival.data_dir;
    if !data_file(data, "worldgen/feature", &name, "json").is_file() {
        return not_found(&name, "minecraft:worldgen/feature");
    }
    if !chunks_resident(ctx.plan, origin, 1) {
        return unloaded();
    }
    let mut palette = palette(ctx);
    let mut level = BufLevel::new(ctx.plan);
    let (min_y, height) = world_span(ctx.plan);
    let mixed = mix_seed(ctx.plan.active_seed(), origin);
    match feature::place_configured(
        data,
        &mut palette,
        &name,
        &mut level,
        origin,
        mixed,
        min_y,
        height,
    ) {
        Ok(true) => {
            level.commit();
            Outcome::Feedback(translate(
                "commands.place.feature.success",
                named_at(&name, origin),
            ))
        }
        Ok(false) => failed("commands.place.feature.failed", Vec::new()),
        Err(error) => red(error),
    }
}

fn jigsaw(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(pool_token) = input.word() else {
        return usage("/place jigsaw <pool> <target> <max_depth> [position]");
    };
    let Some(target_token) = input.word() else {
        return usage("/place jigsaw <pool> <target> <max_depth> [position]");
    };
    let Some(depth_token) = input.word() else {
        return usage("/place jigsaw <pool> <target> <max_depth> [position]");
    };
    let Some(depth) = depth_token
        .parse::<i32>()
        .ok()
        .filter(|n| (1..=20).contains(n))
    else {
        return red(format!(
            "max depth {depth_token} is not an integer from 1 to 20"
        ));
    };
    let at = match read_pos(ctx, call, &mut input) {
        Ok(pos) => pos,
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage("/place jigsaw <pool> <target> <max_depth> [position]");
    }
    let Some(pool) = args::safe_resource(pool_token) else {
        return red(format!("invalid resource location \"{pool_token}\""));
    };
    let Some(target) = args::safe_resource(target_token) else {
        return red(format!("invalid resource location \"{target_token}\""));
    };
    let data = &ctx.plan.survival.data_dir;
    if !data_file(data, "worldgen/template_pool", &pool, "json").is_file() {
        return not_found(&pool, "minecraft:worldgen/template_pool");
    }
    if !chunks_resident(ctx.plan, at, 0) {
        return unloaded();
    }
    let mut palette = palette(ctx);
    let mut level = BufLevel::new(ctx.plan);
    let (min_y, height) = world_span(ctx.plan);
    match feature::place_jigsaw(
        data,
        &mut palette,
        &pool,
        &target,
        depth,
        at,
        &mut level,
        ctx.plan.active_seed(),
        min_y,
        height,
        ctx.plan.login.spawn.sea_level,
        &|x, z| column_top(ctx.plan, x, z),
        false,
    ) {
        Ok(StructurePlace::Done) => {
            level.commit();
            Outcome::Feedback(translate("commands.place.jigsaw.success", at_only(at)))
        }
        Ok(StructurePlace::Unloaded) => unloaded(),
        Ok(StructurePlace::Failed) => red(format!("jigsaw {target} in {pool} did not place")),
        Ok(StructurePlace::Missing) => not_found(&target, "minecraft:worldgen/template_pool"),
        Err(error) => red(error),
    }
}

fn structure(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(id_token) = input.word() else {
        return usage("/place structure <structure> [pos]");
    };
    let Some(name) = args::safe_resource(id_token) else {
        return red(format!("invalid resource location \"{id_token}\""));
    };
    let origin = match read_pos(ctx, call, &mut input) {
        Ok(pos) => pos,
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage("/place structure <structure> [pos]");
    }
    let data = &ctx.plan.survival.data_dir;
    if !data_file(data, "worldgen/structure", &name, "json").is_file() {
        return not_found(&name, "minecraft:worldgen/structure");
    }
    let mut palette = palette(ctx);
    let mut level = BufLevel::new(ctx.plan);
    let (min_y, height) = world_span(ctx.plan);
    let sx = origin[0].div_euclid(16);
    let sz = origin[2].div_euclid(16);
    match feature::place_structure(
        data,
        &mut palette,
        &name,
        &mut level,
        sx,
        sz,
        ctx.plan.active_seed(),
        min_y,
        height,
        ctx.plan.login.spawn.sea_level,
        &|x, z| column_top(ctx.plan, x, z),
    ) {
        Ok(StructurePlace::Done) => {
            level.commit();
            Outcome::Feedback(translate(
                "commands.place.structure.success",
                named_at(&name, origin),
            ))
        }
        Ok(StructurePlace::Unloaded) => unloaded(),
        Ok(StructurePlace::Failed) => failed("commands.place.structure.failed", Vec::new()),
        Ok(StructurePlace::Missing) => not_found(&name, "minecraft:worldgen/structure"),
        Err(error) => red(error),
    }
}

/// `BlockPosArgument.ERROR_NOT_LOADED`.
fn unloaded() -> Outcome {
    failed("argument.pos.unloaded", Vec::new())
}

/// `PlaceCommand.checkLoaded`: чанк позиции и `ring` чанков вокруг.
fn chunks_resident(plan: &PlayPlan, at: [i32; 3], ring: i32) -> bool {
    let edge = |side: i32| {
        [
            ((at[0] >> 4) + side * ring) * 16,
            at[1],
            ((at[2] >> 4) + side * ring) * 16,
        ]
    };
    plan.box_writable(edge(-1), edge(1))
}

/// Аргументы ответа `/place`: место, перед ним — что поставили.
fn at_only(at: [i32; 3]) -> Vec<serde_json::Value> {
    at.map(|v| json!(v)).to_vec()
}

fn named_at(name: &str, at: [i32; 3]) -> Vec<serde_json::Value> {
    let mut args = vec![json!({"text": name})];
    args.extend(at_only(at));
    args
}

fn read_pos(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut args::Input<'_>,
) -> Result<[i32; 3], Outcome> {
    let Some(first) = input.peek_word() else {
        return Ok(feet(ctx, call));
    };
    let bad = |tokens: &[&str]| {
        let e = args::pos_error(tokens, 3, true);
        Err(super::dispatch::failed(e.key, e.with))
    };
    if !args::is_coord(first) {
        return bad(&[first, "0", "0"]);
    }
    let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
        return bad(&[]);
    };
    let Some(coords) = args::coords3(x, y, z) else {
        return bad(&[x, y, z]);
    };
    Ok(args::block_pos(
        coords,
        call.position(ctx),
        ctx.basis(call.source),
    ))
}

fn feet(ctx: &Context<'_>, call: &Call<'_>) -> [i32; 3] {
    let pos = call.position(ctx);
    [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ]
}

fn palette(ctx: &Context<'_>) -> templates::Palette {
    palette_for(ctx.plan)
}

pub(crate) fn palette_for(plan: &PlayPlan) -> templates::Palette {
    templates::Palette::new(&plan.survival.data_dir, &plan.survival.block_states, &|n| {
        plan.survival.placement.default_state(n)
    })
}

pub(crate) fn world_span(plan: &PlayPlan) -> (i32, i32) {
    (plan.min_y(), plan.template().height() as i32)
}

fn mix_seed(seed: i64, at: [i32; 3]) -> i64 {
    seed ^ (at[0] as i64).wrapping_mul(3_129_871)
        ^ (at[1] as i64).wrapping_mul(116_129_781)
        ^ (at[2] as i64).wrapping_mul(42_317_861)
}

fn data_roots(plan: &PlayPlan) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = plan.world_dir.as_deref() {
        let merged = dir.join(".chunkwake-datapack-data");
        if merged.is_dir() {
            roots.push(merged);
        }
    }
    roots.push(plan.survival.data_dir.clone());
    roots
}

fn data_file(root: &Path, folder: &str, id: &str, ext: &str) -> PathBuf {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    root.join("data")
        .join(ns)
        .join(folder)
        .join(path)
        .with_extension(ext)
}

fn not_found(name: &str, registry: &str) -> Outcome {
    failed(
        "argument.resource.not_found",
        vec![json!(name), json!(registry)],
    )
}

fn red(text: String) -> Outcome {
    Outcome::Feedback(json!({"text": text, "color": "red"}))
}

/// Первый свободный Y над самым верхним не-воздухом. Нет блока — низ мира.
pub(crate) fn column_top(plan: &PlayPlan, x: i32, z: i32) -> i32 {
    // Выгруженный столбец читался бы шаблоном мира, без рельефа.
    plan.load_for_plugin(x >> 4, z >> 4);
    let min = plan.min_y();
    let mut y = min + plan.template().height() as i32 - 1;
    while y >= min {
        let name = plan
            .block([x, y, z])
            .map(|state| plan.state_name(state))
            .unwrap_or("minecraft:air");
        if name != "minecraft:air" && name != "minecraft:cave_air" && name != "minecraft:void_air" {
            return y + 1;
        }
        y -= 1;
    }
    min
}

/// Уровень команды: правки живут в буфере, пока команда не подтвердит успех.
pub(crate) struct BufLevel<'a> {
    plan: &'a PlayPlan,
    blocks: HashMap<[i32; 3], u32>,
    entities: HashMap<[i32; 3], (String, chunkwake_world::nbt::Compound)>,
    spawns: Vec<chunkwake_world::nbt::Compound>,
    air: u32,
}

/// Дерево `CraftRegionAccessor.generateTree` в любой `Level`: загруженные
/// при старте берутся готовыми, остальные фичи читаются с диска.
pub(crate) fn grow_into(
    plan: &PlayPlan,
    name: &str,
    level: &mut dyn Level,
    origin: [i32; 3],
    seed: i64,
) -> bool {
    if let Some(grown) = plan.trees.try_place(name, level, origin, seed) {
        return grown;
    }
    let (min_y, height) = (level.min_y(), level.height());
    let mut palette = palette_for(plan);
    let data = &plan.survival.data_dir;
    matches!(
        feature::place_configured(data, &mut palette, name, level, origin, seed, min_y, height),
        Ok(true)
    )
}

/// Новый шип Края на возрождении дракона.
pub(crate) fn raise_spike(plan: &PlayPlan, spike: &feature::end::Spike) {
    let mut level = BufLevel::new(plan);
    match feature::end::raise_spike(&mut palette_for(plan), &mut level, spike) {
        Ok(()) => level.commit(),
        Err(error) => tracing::warn!("end spike: {error}"),
    }
}

/// Дерево в загруженном мире: `write` ставит его, иначе ответ — список
/// состояний. `None` — не выросло.
pub(crate) fn grow_feature(
    plan: &PlayPlan,
    name: &str,
    origin: [i32; 3],
    seed: i64,
    write: bool,
) -> Option<String> {
    let mut level = BufLevel::new(plan);
    if !grow_into(plan, name, &mut level, origin, seed) {
        return None;
    }
    if write {
        level.commit();
        return Some("1".into());
    }
    let mut cells: Vec<_> = level.blocks.into_iter().collect();
    cells.sort_unstable_by_key(|(at, _)| [at[1], at[2], at[0]]);
    Some(crate::play::region_tree::listing(cells.into_iter()))
}

impl<'a> BufLevel<'a> {
    pub(crate) fn new(plan: &'a PlayPlan) -> Self {
        let air = plan
            .survival
            .placement
            .default_state("minecraft:air")
            .unwrap_or(0);
        Self {
            plan,
            blocks: HashMap::new(),
            entities: HashMap::new(),
            spawns: Vec::new(),
            air,
        }
    }

    pub(crate) fn commit(self) {
        // Порядок `HashMap` случаен: ковёр мог лечь раньше пола и тут же выпасть.
        let mut blocks: Vec<_> = self.blocks.into_iter().collect();
        blocks.sort_unstable_by_key(|(at, _)| [at[1], at[2], at[0]]);
        self.plan.place_blocks(&blocks);
        for (pos, (id, nbt)) in self.entities {
            self.plan
                .set_block_entity(pos, Some(chunkwake_world::BlockEntity { id, nbt }));
        }
        self.plan.queue_structure_entities(self.spawns);
    }
}

impl Level for BufLevel<'_> {
    fn min_y(&self) -> i32 {
        self.plan.min_y()
    }
    fn height(&self) -> i32 {
        self.plan.template().height() as i32
    }
    fn get(&self, x: i32, y: i32, z: i32) -> u32 {
        if let Some(state) = self.blocks.get(&[x, y, z]) {
            return *state;
        }
        self.plan.block([x, y, z]).unwrap_or(self.air)
    }
    fn set(&mut self, x: i32, y: i32, z: i32, state: u32) {
        self.blocks.insert([x, y, z], state);
    }
    fn can_write(&self, x: i32, z: i32) -> bool {
        x.abs() < 30_000_000
            && z.abs() < 30_000_000
            && self.plan.block([x, self.plan.min_y(), z]).is_some()
    }
    fn resident(&self, min: [i32; 3], max: [i32; 3]) -> bool {
        self.plan.box_writable(min, max)
    }
    fn surface(&self, kind: Heightmap, x: i32, z: i32) -> i32 {
        let span = (self.min_y(), self.height());
        self.plan.height_by(kind, span, |y| self.get(x, y, z))
    }
    fn sea_level(&self) -> i32 {
        self.plan.login.spawn.sea_level
    }
    fn biome(&self, _x: i32, _y: i32, _z: i32) -> u32 {
        0
    }
    fn set_block_entity(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        id: &str,
        nbt: chunkwake_world::nbt::Compound,
    ) {
        self.entities.insert([x, y, z], (id.to_owned(), nbt));
    }
    fn add_entity(&mut self, nbt: chunkwake_world::nbt::Compound) {
        self.spawns.push(nbt);
    }
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{
        GAMEMASTERS, block_pos, resource_location, template_mirror, template_rotation,
    };
    let strict = Spec::literal_leaf("strict", GAMEMASTERS, place);
    let seed = Spec::arg_leaf(
        "seed",
        GAMEMASTERS,
        Parser::Integer(i32::MIN, i32::MAX),
        place,
    )
    .with_children(vec![strict]);
    let template = Spec::arg_leaf("template", GAMEMASTERS, resource_location(), place)
        .with_children(vec![
            Spec::arg_leaf("pos", GAMEMASTERS, block_pos(), place).with_children(vec![
                Spec::arg_leaf("rotation", GAMEMASTERS, template_rotation(), place).with_children(
                    vec![
                        Spec::arg_leaf("mirror", GAMEMASTERS, template_mirror(), place)
                            .with_children(vec![
                                Spec::arg_leaf(
                                    "integrity",
                                    GAMEMASTERS,
                                    Parser::Float(0.0, 1.0),
                                    place,
                                )
                                .with_children(vec![seed]),
                            ]),
                    ],
                ),
            ]),
        ]);
    let feature_pos = Spec::arg_leaf("pos", GAMEMASTERS, block_pos(), place);
    let feature = Spec::group(
        "feature",
        GAMEMASTERS,
        vec![
            Spec::arg_leaf("feature", GAMEMASTERS, Parser::Feature, place)
                .with_children(vec![feature_pos]),
        ],
    );
    let position = Spec::arg_leaf("position", GAMEMASTERS, block_pos(), place);
    let jigsaw = Spec::group(
        "jigsaw",
        GAMEMASTERS,
        vec![Spec::arg(
            "pool",
            GAMEMASTERS,
            Parser::Resource("minecraft:worldgen/template_pool"),
            vec![Spec::arg(
                "target",
                GAMEMASTERS,
                resource_location(),
                vec![
                    Spec::arg_leaf("max_depth", GAMEMASTERS, Parser::Integer(1, 20), place)
                        .with_children(vec![position]),
                ],
            )],
        )],
    );
    let structure = Spec::group(
        "structure",
        GAMEMASTERS,
        vec![
            Spec::arg_leaf(
                "structure",
                GAMEMASTERS,
                Parser::Resource("minecraft:worldgen/structure"),
                place,
            )
            .with_children(vec![Spec::arg_leaf(
                "pos",
                GAMEMASTERS,
                block_pos(),
                place,
            )]),
        ],
    );
    vec![
        Spec::group(
            "place",
            GAMEMASTERS,
            vec![
                feature,
                jigsaw,
                structure,
                Spec::group("template", GAMEMASTERS, vec![template]),
            ],
        )
        .with_handler(place),
    ]
}
