//! `BlockState.updateShape` для блоков, которых касаются края деревьев:
//! `StructureTemplate.updateShapeAtEdge` после `TreeFeature.updateLeaves`.

use super::{DIRECTION_NAMES, DIRS, Level, Palette, add, can_survive};

type Pos = [i32; 3];

/// Как класс блока отвечает на смену соседа. Блоки, что лишь ставят себе тик
/// (бамбук, тростник, кактус, водоросли), сразу не меняются.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Edge {
    #[default]
    Fixed,
    /// `SnowyBlock`: `snowy` по блоку сверху.
    Snowy,
    Vine,
    /// `MultifaceBlock`: теряет грань без опоры.
    Multiface,
    /// `VegetationBlock` и прочие, кто без опоры сразу исчезает.
    Plant,
    Double,
    Cocoa,
    /// `MossyCarpetBlock`: стороны заново, без опоры и граней исчезает.
    MossyCarpet,
    /// `HangingMossBlock`: `tip` по блоку снизу.
    HangingMoss,
    /// `BaseTorchBlock`: держится за середину блока снизу.
    Torch,
    /// `WallTorchBlock` и `LadderBlock`: держатся за грань позади.
    Wall,
}

impl Edge {
    pub(super) fn of_class(class: &str) -> Self {
        match class {
            "GrassBlock" | "MyceliumBlock" | "SnowyBlock" | "SnowyDirtBlock" => Self::Snowy,
            "VineBlock" => Self::Vine,
            "GlowLichenBlock" | "SculkVeinBlock" | "MultifaceBlock" => Self::Multiface,
            "DoublePlantBlock" | "TallFlowerBlock" | "TallSeagrassBlock" | "SmallDripleafBlock" => {
                Self::Double
            }
            "CocoaBlock" => Self::Cocoa,
            "HangingMossBlock" => Self::HangingMoss,
            "MossyCarpetBlock" => Self::MossyCarpet,
            "TorchBlock" | "RedstoneTorchBlock" => Self::Torch,
            "WallTorchBlock" | "RedstoneWallTorchBlock" | "LadderBlock" => Self::Wall,
            "FlowerBlock"
            | "TallGrassBlock"
            | "BushBlock"
            | "SaplingBlock"
            | "FireflyBushBlock"
            | "FlowerBedBlock"
            | "SweetBerryBushBlock"
            | "EyeblossomBlock"
            | "DryVegetationBlock"
            | "ShortDryGrassBlock"
            | "TallDryGrassBlock"
            | "SeagrassBlock"
            | "LeafLitterBlock"
            | "MushroomBlock"
            | "SnowLayerBlock"
            | "NetherRootsBlock"
            | "NetherFungusBlock"
            | "NetherSproutsBlock"
            | "AzaleaBlock"
            | "WitherRoseBlock"
            | "MangrovePropaguleBlock"
            | "LilyPadBlock" => Self::Plant,
            _ => Self::Fixed,
        }
    }
}

/// `MultifaceBlock.canAttachTo`: полная грань по опоре или по коллизии —
/// листва держит лианы, хотя опорой не служит.
pub(super) fn attaches(pal: &Palette, state: u32, face: usize) -> bool {
    pal.sturdy(state, face) || pal.is_full_cube(state)
}

fn at(level: &dyn Level, [x, y, z]: Pos) -> u32 {
    level.get(x, y, z)
}

/// Состояние `state` в `pos` после смены соседа `other` со стороны `dir`.
fn updated(pal: &Palette, level: &dyn Level, pos: Pos, state: u32, dir: usize, other: u32) -> u32 {
    let air = || pal.defaults.get("minecraft:air").copied().unwrap_or(0);
    let bool_prop = |s: u32, key: &str, on: bool| {
        pal.with_prop(s, key, if on { "true" } else { "false" })
            .unwrap_or(s)
    };
    let plant = || {
        if can_survive(level, pal, state, pos) {
            state
        } else {
            air()
        }
    };
    match pal.edge(state) {
        Edge::Fixed => state,
        Edge::Snowy if dir == 1 => bool_prop(state, "snowy", pal.is_snow(other)),
        Edge::HangingMoss => {
            let below = at(level, add(pos, DIRS[0]));
            bool_prop(state, "tip", !pal.same_block(below, state))
        }
        Edge::Vine if dir != 0 => vine(pal, level, pos, state).unwrap_or_else(air),
        Edge::Multiface => {
            let has = |s: u32, d: usize| pal.prop(s, DIRECTION_NAMES[d]) == Some("true");
            if !has(state, dir) || attaches(pal, other, dir ^ 1) {
                return state;
            }
            let left = bool_prop(state, DIRECTION_NAMES[dir], false);
            if (0..6).any(|d| has(left, d)) {
                left
            } else if pal.prop(state, "waterlogged") == Some("true") {
                pal.defaults
                    .get("minecraft:water")
                    .copied()
                    .unwrap_or(state)
            } else {
                air()
            }
        }
        Edge::Plant => plant(),
        Edge::MossyCarpet => {
            let held = if pal.prop(state, "bottom") == Some("true") {
                can_survive(level, pal, state, pos)
            } else {
                let below = at(level, add(pos, DIRS[0]));
                pal.same_block(below, state) && pal.prop(below, "bottom") == Some("true")
            };
            if !held {
                return air();
            }
            let next = carpet_sides(level, pal, state, pos, false);
            let bare = |s: u32| {
                CARPET_SIDES
                    .iter()
                    .all(|(k, _)| pal.prop(s, k) == Some("none"))
            };
            if pal.prop(next, "bottom") != Some("true") && bare(next) {
                air()
            } else {
                next
            }
        }
        Edge::Double => {
            let lower = pal.prop(state, "half") == Some("lower");
            let paired =
                pal.same_block(other, state) && pal.prop(other, "half") != pal.prop(state, "half");
            if dir < 2 && lower == (dir == 1) && !paired {
                air()
            } else {
                plant()
            }
        }
        Edge::Cocoa => {
            let facing = pal.prop(state, "facing");
            if facing == Some(DIRECTION_NAMES[dir]) && !pal.is_jungle_log(other) {
                air()
            } else {
                state
            }
        }
        Edge::Torch if dir == 0 && !Palette::flag(&pal.center_up, other) => air(),
        Edge::Wall
            if pal.prop(state, "facing") == Some(DIRECTION_NAMES[dir ^ 1])
                && !pal.sturdy(other, dir ^ 1) =>
        {
            air()
        }
        Edge::Snowy | Edge::Vine | Edge::Torch | Edge::Wall => state,
    }
}

/// `VineBlock.getUpdatedState`; `None` — граней не осталось.
fn vine(pal: &Palette, level: &dyn Level, pos: Pos, state: u32) -> Option<u32> {
    let has = |s: u32, d: usize| pal.prop(s, DIRECTION_NAMES[d]) == Some("true");
    let above = at(level, add(pos, DIRS[1]));
    let mut next = state;
    let mut drop = |d: usize| {
        next = pal
            .with_prop(next, DIRECTION_NAMES[d], "false")
            .unwrap_or(next);
    };
    if has(state, 1) && !attaches(pal, above, 0) {
        drop(1);
    }
    for (d, step) in DIRS.iter().enumerate().skip(2) {
        if has(state, d)
            && !attaches(pal, at(level, add(pos, *step)), d ^ 1)
            && !(pal.same_block(above, state) && has(above, d))
        {
            drop(d);
        }
    }
    (1..6).any(|d| has(next, d)).then_some(next)
}

/// `StructureTemplate.updateShapeAtEdge`: грани между заполненными и пустыми
/// клетками формы, обе стороны пересчитываются по очереди. `full` — клетки
/// коробки `span` от угла `lo`; обход — `DiscreteVoxelShape.forAllFaces`.
pub(super) fn update_at_edge(
    pal: &Palette,
    level: &mut dyn Level,
    lo: Pos,
    span: Pos,
    full: &dyn Fn(Pos) -> bool,
) {
    // Внешняя ось, средняя и та, вдоль которой ищутся грани.
    for [a, b, c] in [[0, 1, 2], [2, 0, 1], [1, 2, 0]] {
        for i in 0..span[a] {
            for j in 0..span[b] {
                let cell = |k: i32| {
                    let mut p = [0; 3];
                    (p[a], p[b], p[c]) = (i, j, k);
                    p
                };
                let mut last = false;
                for k in 0..=span[c] {
                    let now = k != span[c] && full(cell(k));
                    // `Direction` по оси: вниз/вверх, север/юг, запад/восток.
                    let negative = [4, 0, 2][c];
                    if now && !last {
                        update_pair(pal, level, add(lo, cell(k)), negative);
                    }
                    if last && !now {
                        update_pair(pal, level, add(lo, cell(k - 1)), negative + 1);
                    }
                    last = now;
                }
            }
        }
    }
}

/// `Block.updateFromNeighbourShapes` для клетки, помеченной фичей
/// (`LevelChunk.postProcessGeneration`). Стороны без `known` не смотрятся.
/// `gone` — соседний чанк, который видно в последний раз: пока свои соседи не
/// готовы, по нему решают только блоки, что держатся за одну грань.
pub(crate) fn settle(
    pal: &Palette,
    level: &mut dyn Level,
    pos: Pos,
    gone: bool,
    known: impl Fn(Pos) -> bool,
) {
    let was = at(level, pos);
    let edge = pal.edge(was);
    if edge == Edge::Fixed || gone && !matches!(edge, Edge::Multiface | Edge::Wall) {
        return;
    }
    let mut state = was;
    // `UPDATE_SHAPE_ORDER`: запад, восток, север, юг, низ, верх.
    for dir in [4, 5, 2, 3, 0, 1] {
        let near = add(pos, DIRS[dir]);
        if known(near) {
            state = updated(pal, level, pos, state, dir, at(level, near));
        }
    }
    if state != was {
        level.set(pos[0], pos[1], pos[2], state);
    }
}

fn update_pair(pal: &Palette, level: &mut dyn Level, pos: Pos, dir: usize) {
    let near = add(pos, DIRS[dir]);
    let (state, other) = (at(level, pos), at(level, near));
    if pal.edge(state) == Edge::Fixed && pal.edge(other) == Edge::Fixed {
        return;
    }
    let next = updated(pal, level, pos, state, dir, other);
    if next != state && level.can_write(pos[0], pos[2]) {
        level.set(pos[0], pos[1], pos[2], next);
    }
    let changed = updated(pal, level, near, other, dir ^ 1, next);
    if changed != other && level.can_write(near[0], near[2]) {
        level.set(near[0], near[1], near[2], changed);
    }
}

/// Стороны ковра бледного мха: имя свойства и направление.
const CARPET_SIDES: [(&str, usize); 4] = [("north", 2), ("east", 5), ("south", 3), ("west", 4)];

/// `MossyCarpetBlock.getUpdatedState`; `grow` заводит новые стороны и у бахромы.
fn carpet_sides(
    level: &dyn Level,
    pal: &Palette,
    mut state: u32,
    [x, y, z]: Pos,
    grow: bool,
) -> u32 {
    let base = |s: u32| pal.prop(s, "bottom") == Some("true");
    let bottom = base(state);
    let above = at(level, [x, y + 1, z]);
    let below = at(level, [x, y - 1, z]);
    for (side, d) in CARPET_SIDES {
        let [dx, dy, dz] = DIRS[d];
        let mut value = "none";
        if attaches(pal, at(level, [x + dx, y + dy, z + dz]), d ^ 1) {
            value = match pal.prop(state, side) {
                Some("tall") if !bottom && !grow => "tall",
                Some("none") if !bottom && !grow => "none",
                _ => "low",
            };
            let grown = |s: u32| pal.same_block(s, state) && pal.prop(s, side) != Some("none");
            if value == "low" && grown(above) && !base(above) {
                value = "tall";
            }
            if !bottom && pal.same_block(below, state) && !grown(below) {
                value = "none";
            }
        }
        state = pal.with_prop(state, side, value).unwrap_or(state);
    }
    state
}

/// `MossyCarpetBlock.placeAt`: ковёр и, если повезёт, бахрома этажом выше.
pub(super) fn place_mossy_carpet(level: &mut dyn Level, pal: &Palette, carpet: u32, pos: Pos) {
    let [x, y, z] = pos;
    let bottom = carpet_sides(&*level, pal, carpet, pos, true);
    level.set(x, y, z, bottom);
    let up = [x, y + 1, z];
    let old = at(&*level, up);
    let is_carpet = pal.same_block(old, carpet);
    if is_carpet && pal.prop(old, "bottom") == Some("true")
        || !is_carpet && !Palette::flag(&pal.replaceable, old)
    {
        return;
    }
    let topper = pal.with_prop(carpet, "bottom", "false").unwrap_or(carpet);
    let mut topper = carpet_sides(&*level, pal, topper, up, true);
    let mut any = false;
    for (side, _) in CARPET_SIDES {
        if pal.prop(topper, side) == Some("none") {
            continue;
        }
        if level.region_bool() {
            any = true;
        } else {
            topper = pal.with_prop(topper, side, "none").unwrap_or(topper);
        }
    }
    if any && topper != old {
        level.set(x, y + 1, z, topper);
        let bottom = carpet_sides(&*level, pal, bottom, pos, true);
        level.set(x, y, z, bottom);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::RecordLevel;
    use super::*;

    fn palette() -> Option<Palette> {
        let dir = std::env::var_os("CHUNKWAKE_DATA").map_or_else(
            || {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target/vanilla-cache/26.4.1")
            },
            std::path::PathBuf::from,
        );
        if !dir.join("reports/worldgen_blocks.csv").is_file() {
            return None;
        }
        let blocks = chunkwake_data::world::Blocks::load(&dir).unwrap();
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        Some(Palette::new(&dir, &blocks.states(), &state))
    }

    fn state(pal: &Palette, name: &str, props: &[(&str, &str)]) -> u32 {
        props.iter().fold(pal.defaults[name], |s, (k, v)| {
            pal.with_prop(s, k, v).unwrap()
        })
    }

    /// Дерево из одной клетки в `at`: край пересчитывает только соседей.
    fn edge(pal: &Palette, level: &mut RecordLevel, at: Pos) {
        update_at_edge(pal, level, at, [1, 1, 1], &|_| true);
    }

    /// `MultifaceBlock.canAttachTo` смотрит и коллизию: листва держит лиану,
    /// хотя опорой не служит. Воздух — нет, и лиана без граней исчезает.
    #[test]
    fn vine_holds_on_leaves_and_falls_without_them() {
        let Some(pal) = palette() else { return };
        let air = pal.defaults["minecraft:air"];
        let leaves = pal.defaults["minecraft:jungle_leaves"];
        assert!(!pal.sturdy(leaves, 4) && attaches(&pal, leaves, 4));
        let vine = state(&pal, "minecraft:vine", &[("west", "true")]);
        for (block, left) in [(leaves, vine), (air, air)] {
            let mut level = RecordLevel::air(-64, 384, 63, air);
            level.set(0, 70, 0, block);
            level.set(1, 70, 0, vine);
            edge(&pal, &mut level, [0, 70, 0]);
            assert_eq!(level.get(1, 70, 0), left);
        }
    }

    /// Грань держится и за лиану сверху с той же гранью (`canSupportAtFace`).
    #[test]
    fn vine_hangs_from_vine_above() {
        let Some(pal) = palette() else { return };
        let air = pal.defaults["minecraft:air"];
        let vine = state(&pal, "minecraft:vine", &[("west", "true")]);
        let mut level = RecordLevel::air(-64, 384, 63, air);
        level.set(1, 71, 0, vine);
        level.set(1, 70, 0, vine);
        edge(&pal, &mut level, [0, 70, 0]);
        assert_eq!(level.get(1, 70, 0), vine);
    }

    /// Ствол на месте верхней половины высокой травы убирает нижнюю, а трава
    /// под снегом становится заснеженной.
    #[test]
    fn plant_half_and_snowy_grass_follow_neighbours() {
        let Some(pal) = palette() else { return };
        let air = pal.defaults["minecraft:air"];
        let log = pal.defaults["minecraft:oak_log"];
        let grass = pal.defaults["minecraft:grass_block"];
        let mut level = RecordLevel::air(-64, 384, 63, air);
        level.set(0, 69, 0, grass);
        level.set(
            0,
            70,
            0,
            state(&pal, "minecraft:tall_grass", &[("half", "lower")]),
        );
        level.set(0, 71, 0, log);
        edge(&pal, &mut level, [0, 71, 0]);
        assert_eq!(level.get(0, 70, 0), air);

        level.set(0, 70, 0, pal.defaults["minecraft:snow"]);
        edge(&pal, &mut level, [0, 70, 0]);
        let snowy = state(&pal, "minecraft:grass_block", &[("snowy", "true")]);
        assert_eq!(level.get(0, 69, 0), snowy);
    }

    /// `BaseTorchBlock.canSurvive` — `canSupportCenter`: столб забора держит
    /// факел, хотя полной верхней грани у него нет.
    #[test]
    fn marked_torch_needs_only_the_centre_below() {
        let Some(pal) = palette() else { return };
        let air = pal.defaults["minecraft:air"];
        let torch = pal.defaults["minecraft:torch"];
        for (below, left) in [("minecraft:oak_fence", torch), ("minecraft:air", air)] {
            let mut level = RecordLevel::air(-64, 384, 63, air);
            level.set(0, 69, 0, pal.defaults[below]);
            level.set(0, 70, 0, torch);
            settle(&pal, &mut level, [0, 70, 0], false, |_| true);
            assert_eq!(level.get(0, 70, 0), left, "{below}");
        }
    }

    /// Лишайник на границе чанка теряет грань, когда соседний блок уже
    /// заменён, а у неизвестного соседа — держится.
    #[test]
    fn marked_lichen_drops_a_face_without_support() {
        let Some(pal) = palette() else { return };
        let air = pal.defaults["minecraft:air"];
        let one = state(&pal, "minecraft:glow_lichen", &[("east", "true")]);
        let two = pal.with_prop(one, "down", "true").unwrap();
        let down = state(&pal, "minecraft:glow_lichen", &[("down", "true")]);
        for (start, known, left) in [(one, true, air), (two, true, down), (one, false, one)] {
            let mut level = RecordLevel::air(-64, 384, 63, air);
            level.set(15, 69, 0, pal.defaults["minecraft:stone"]);
            level.set(15, 70, 0, start);
            settle(&pal, &mut level, [15, 70, 0], false, |p| known || p[0] < 16);
            assert_eq!(level.get(15, 70, 0), left);
        }
    }

    /// Трава над гравием, которым диск заменил дёрн, пропадает.
    #[test]
    fn marked_grass_falls_on_new_ground() {
        let Some(pal) = palette() else { return };
        let air = pal.defaults["minecraft:air"];
        let grass = pal.defaults["minecraft:short_grass"];
        for (ground, left) in [("minecraft:gravel", air), ("minecraft:dirt", grass)] {
            let mut level = RecordLevel::air(-64, 384, 63, air);
            level.set(0, 69, 0, pal.defaults[ground]);
            level.set(0, 70, 0, grass);
            settle(&pal, &mut level, [0, 70, 0], false, |_| true);
            assert_eq!(level.get(0, 70, 0), left, "{ground}");
        }
    }
}
