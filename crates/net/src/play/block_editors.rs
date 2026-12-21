//! Редакторы блоков-загадок, блоков структур и тестовых блоков: NBT
//! блок-сущностей, `set_jigsaw_block` / `set_structure_block` /
//! `set_test_block`, открытие редактора по ПКМ (`block_entity_data`) и
//! действия блока структур (сохранение, загрузка, сканирование области).
//!
//! Формат NBT и поведение — как у `JigsawBlockEntity`, `StructureBlockEntity`
//! и `TestBlockEntity` 26.3; шаблоны блоков структур лежат в
//! `generated/<namespace>/structure/<path>.nbt`, как у `StructureTemplateManager`.

use super::commands::place_cmd::{self, BufLevel};
use super::*;
use chunkwake_world::nbt::{Compound, Tag};
use chunkwake_worldgen::templates;
use serde_json::json;

pub(super) const JIGSAW_BLOCK: &str = "minecraft:jigsaw";
const JIGSAW_ENTITY: &str = "minecraft:jigsaw";
pub(super) const STRUCTURE_BLOCK: &str = "minecraft:structure_block";
const STRUCTURE_ENTITY: &str = "minecraft:structure_block";
pub(super) const TEST_BLOCK: &str = "minecraft:test_block";
const TEST_ENTITY: &str = "minecraft:test_block";

pub(super) fn is_editor_block(name: &str) -> bool {
    matches!(name, JIGSAW_BLOCK | STRUCTURE_BLOCK | TEST_BLOCK)
}

const EMPTY_ID: &str = "minecraft:empty";
const MODES: [&str; 4] = ["save", "load", "corner", "data"];
const MIRRORS: [&str; 3] = ["none", "left_right", "front_back"];
const ROTATIONS: [&str; 4] = ["none", "clockwise_90", "180", "counterclockwise_90"];
const TEST_MODES: [&str; 4] = ["start", "log", "fail", "accept"];

fn nbt_str(nbt: &Compound, key: &str, default: &str) -> String {
    nbt.get(key)
        .and_then(Tag::as_str)
        .unwrap_or(default)
        .to_owned()
}

fn nbt_opt_str<'a>(nbt: &'a Compound, key: &str) -> Option<&'a str> {
    nbt.get(key).and_then(Tag::as_str)
}

fn nbt_int(nbt: &Compound, key: &str, default: i32) -> i32 {
    nbt.get(key)
        .and_then(Tag::as_i64)
        .map_or(default, |v| v as i32)
}

fn nbt_bool(nbt: &Compound, key: &str, default: bool) -> bool {
    nbt.get(key)
        .and_then(Tag::as_i64)
        .map_or(default, |v| v != 0)
}

fn nbt_float(nbt: &Compound, key: &str, default: f32) -> f32 {
    match nbt.get(key) {
        Some(Tag::Float(v)) => *v,
        _ => default,
    }
}

/// `Identifier.tryParse`: без namespace добавляется `minecraft:`; пустое или
/// некорректное имя — `None` (`hasStructureName() == false`).
fn parse_resource(text: &str) -> Option<String> {
    if text.chars().any(char::is_whitespace) {
        return None;
    }
    super::commands::args::safe_resource(text)
}

fn canonical_enum<'a>(raw: &str, table: &[&'a str], legacy: &[(&str, &'a str)]) -> Option<&'a str> {
    let lower = raw.to_ascii_lowercase();
    if let Some(&v) = table.iter().find(|v| **v == lower) {
        return Some(v);
    }
    legacy
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|(_, v)| *v)
}

fn parse_mode(raw: &str) -> Option<&'static str> {
    canonical_enum(raw, &MODES, &[])
}

fn parse_mirror(raw: &str) -> Option<&'static str> {
    canonical_enum(raw, &MIRRORS, &[])
}

fn parse_rotation(raw: &str) -> Option<&'static str> {
    canonical_enum(raw, &ROTATIONS, &[("clockwise_180", "180")])
}

fn parse_test_mode(raw: &str) -> Option<&'static str> {
    canonical_enum(raw, &TEST_MODES, &[])
}

fn mode_of_state(plan: &PlayPlan, state: u32) -> &'static str {
    let raw = plan
        .survival
        .placement
        .prop(state, "mode")
        .unwrap_or("load");
    parse_mode(raw).unwrap_or("load")
}

fn test_mode_of_state(plan: &PlayPlan, state: u32) -> &'static str {
    let raw = plan
        .survival
        .placement
        .prop(state, "mode")
        .unwrap_or("start");
    parse_test_mode(raw).unwrap_or("start")
}

fn orientation_of_state(plan: &PlayPlan, state: u32) -> String {
    plan.survival
        .placement
        .prop(state, "orientation")
        .unwrap_or("north_up")
        .to_owned()
}

fn default_joint_for_orientation(orientation: &str) -> &'static str {
    let front = orientation.split('_').next().unwrap_or("north");
    if matches!(front, "north" | "south" | "east" | "west") {
        "aligned"
    } else {
        "rollable"
    }
}

/// Направление «фронта» блока-загадки (`FrontAndTop.front`).
fn jigsaw_front(orientation: &str) -> [i32; 3] {
    match orientation.split('_').next().unwrap_or("north") {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        _ => [0, 0, -1],
    }
}

#[derive(Clone, Debug, PartialEq)]
struct JigsawData {
    name: String,
    target: String,
    pool: String,
    final_state: String,
    joint: &'static str,
    selection_priority: i32,
    placement_priority: i32,
}

impl Default for JigsawData {
    fn default() -> Self {
        Self {
            name: EMPTY_ID.into(),
            target: EMPTY_ID.into(),
            pool: EMPTY_ID.into(),
            final_state: "minecraft:air".into(),
            joint: "rollable",
            selection_priority: 0,
            placement_priority: 0,
        }
    }
}

impl JigsawData {
    fn load(nbt: &Compound, default_joint: &'static str) -> Self {
        Self {
            name: nbt_str(nbt, "name", EMPTY_ID),
            target: nbt_str(nbt, "target", EMPTY_ID),
            pool: nbt_str(nbt, "pool", EMPTY_ID),
            final_state: nbt_str(nbt, "final_state", "minecraft:air"),
            joint: match nbt_opt_str(nbt, "joint") {
                Some("rollable") => "rollable",
                Some("aligned") => "aligned",
                _ => default_joint,
            },
            selection_priority: nbt_int(nbt, "selection_priority", 0),
            placement_priority: nbt_int(nbt, "placement_priority", 0),
        }
    }

    fn save(&self, nbt: &mut Compound) {
        nbt.insert("name".into(), Tag::String(self.name.clone()));
        nbt.insert("target".into(), Tag::String(self.target.clone()));
        nbt.insert("pool".into(), Tag::String(self.pool.clone()));
        nbt.insert("final_state".into(), Tag::String(self.final_state.clone()));
        nbt.insert("joint".into(), Tag::String(self.joint.to_owned()));
        nbt.insert(
            "placement_priority".into(),
            Tag::Int(self.placement_priority),
        );
        nbt.insert(
            "selection_priority".into(),
            Tag::Int(self.selection_priority),
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
struct StructureData {
    name: Option<String>,
    author: String,
    metadata: String,
    offset: [i32; 3],
    size: [i32; 3],
    mirror: &'static str,
    rotation: &'static str,
    mode: &'static str,
    ignore_entities: bool,
    strict: bool,
    powered: bool,
    show_air: bool,
    show_bounding_box: bool,
    integrity: f32,
    seed: i64,
}

impl StructureData {
    fn new(mode: &'static str) -> Self {
        Self {
            name: None,
            author: String::new(),
            metadata: String::new(),
            offset: [0, 1, 0],
            size: [0, 0, 0],
            mirror: "none",
            rotation: "none",
            mode,
            ignore_entities: true,
            strict: false,
            powered: false,
            show_air: false,
            show_bounding_box: true,
            integrity: 1.0,
            seed: 0,
        }
    }

    fn load(nbt: &Compound) -> Self {
        let mut data = Self::new("data");
        data.name = nbt_opt_str(nbt, "name").and_then(parse_resource);
        data.author = nbt_str(nbt, "author", "");
        data.metadata = nbt_str(nbt, "metadata", "");
        data.offset = [
            nbt_int(nbt, "posX", 0).clamp(-48, 48),
            nbt_int(nbt, "posY", 1).clamp(-48, 48),
            nbt_int(nbt, "posZ", 0).clamp(-48, 48),
        ];
        data.size = [
            nbt_int(nbt, "sizeX", 0).clamp(0, 48),
            nbt_int(nbt, "sizeY", 0).clamp(0, 48),
            nbt_int(nbt, "sizeZ", 0).clamp(0, 48),
        ];
        data.rotation = nbt_opt_str(nbt, "rotation")
            .and_then(parse_rotation)
            .unwrap_or("none");
        data.mirror = nbt_opt_str(nbt, "mirror")
            .and_then(parse_mirror)
            .unwrap_or("none");
        data.mode = nbt_opt_str(nbt, "mode")
            .and_then(parse_mode)
            .unwrap_or("data");
        data.ignore_entities = nbt_bool(nbt, "ignoreEntities", true);
        data.strict = nbt_bool(nbt, "strict", false);
        data.powered = nbt_bool(nbt, "powered", false);
        data.show_air = nbt_bool(nbt, "showair", false);
        data.show_bounding_box = nbt_bool(nbt, "showboundingbox", true);
        data.integrity = nbt_float(nbt, "integrity", 1.0);
        data.seed = nbt.get("seed").and_then(Tag::as_i64).unwrap_or(0);
        data
    }

    fn save(&self, nbt: &mut Compound) {
        nbt.insert(
            "name".into(),
            Tag::String(self.name.clone().unwrap_or_default()),
        );
        nbt.insert("author".into(), Tag::String(self.author.clone()));
        nbt.insert("metadata".into(), Tag::String(self.metadata.clone()));
        for (i, key) in ["posX", "posY", "posZ"].into_iter().enumerate() {
            nbt.insert(key.into(), Tag::Int(self.offset[i]));
        }
        for (i, key) in ["sizeX", "sizeY", "sizeZ"].into_iter().enumerate() {
            nbt.insert(key.into(), Tag::Int(self.size[i]));
        }
        nbt.insert("rotation".into(), Tag::String(self.rotation.to_owned()));
        nbt.insert("mirror".into(), Tag::String(self.mirror.to_owned()));
        nbt.insert("mode".into(), Tag::String(self.mode.to_owned()));
        for (key, value) in [
            ("ignoreEntities", self.ignore_entities),
            ("strict", self.strict),
            ("powered", self.powered),
            ("showair", self.show_air),
            ("showboundingbox", self.show_bounding_box),
        ] {
            nbt.insert(key.into(), Tag::Byte(i8::from(value)));
        }
        nbt.insert("integrity".into(), Tag::Float(self.integrity));
        nbt.insert("seed".into(), Tag::Long(self.seed));
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TestBlockData {
    mode: &'static str,
    message: String,
    powered: bool,
}

impl TestBlockData {
    fn new(mode: &'static str) -> Self {
        Self {
            mode,
            message: String::new(),
            powered: false,
        }
    }

    fn load(nbt: &Compound) -> Self {
        Self {
            mode: nbt_opt_str(nbt, "mode")
                .and_then(parse_test_mode)
                .unwrap_or("fail"),
            message: nbt_str(nbt, "message", ""),
            powered: nbt_bool(nbt, "powered", false),
        }
    }

    fn save(&self, nbt: &mut Compound) {
        nbt.insert("mode".into(), Tag::String(self.mode.to_owned()));
        nbt.insert("message".into(), Tag::String(self.message.clone()));
        nbt.insert("powered".into(), Tag::Byte(i8::from(self.powered)));
    }
}

/// Блок-сущность по умолчанию для только что поставленного блока редактора.
/// Вызывается под замком `edited` из [`PlayPlan::set_block`], поэтому не
/// читает мир.
pub(super) fn default_entity_for_state(plan: &PlayPlan, state: u32) -> Option<BlockEntity> {
    let name = plan.state_name(state);
    match name {
        JIGSAW_BLOCK => {
            let mut nbt = Compound::new();
            JigsawData::default().save(&mut nbt);
            Some(BlockEntity {
                id: JIGSAW_ENTITY.into(),
                nbt,
            })
        }
        STRUCTURE_BLOCK => {
            let mut nbt = Compound::new();
            StructureData::new(mode_of_state(plan, state)).save(&mut nbt);
            Some(BlockEntity {
                id: STRUCTURE_ENTITY.into(),
                nbt,
            })
        }
        TEST_BLOCK => {
            let mut nbt = Compound::new();
            TestBlockData::new(test_mode_of_state(plan, state)).save(&mut nbt);
            Some(BlockEntity {
                id: TEST_ENTITY.into(),
                nbt,
            })
        }
        _ => None,
    }
}

impl PlayPlan {
    fn jigsaw_entity(&self, pos: [i32; 3], state: u32) -> BlockEntity {
        if let Some(be) = self.block_entity(pos).filter(|be| be.id == JIGSAW_ENTITY) {
            return be;
        }
        let be = default_entity_for_state(self, state).expect("jigsaw default block entity");
        self.set_block_entity(pos, Some(be.clone()));
        be
    }

    fn structure_entity(&self, pos: [i32; 3], state: u32) -> BlockEntity {
        if let Some(be) = self
            .block_entity(pos)
            .filter(|be| be.id == STRUCTURE_ENTITY)
        {
            return be;
        }
        let be =
            default_entity_for_state(self, state).expect("structure block default block entity");
        self.set_block_entity(pos, Some(be.clone()));
        be
    }

    fn test_block_entity(&self, pos: [i32; 3], state: u32) -> BlockEntity {
        if let Some(be) = self.block_entity(pos).filter(|be| be.id == TEST_ENTITY) {
            return be;
        }
        let be = default_entity_for_state(self, state).expect("test block default block entity");
        self.set_block_entity(pos, Some(be.clone()));
        be
    }

    fn sync_editor_entity(&self, pos: [i32; 3], entity: &str, nbt: &Compound) {
        let Some(&kind) = chunkwake_world::BLOCK_ENTITY_TYPES
            .get()
            .and_then(|types| types.get(entity))
        else {
            return;
        };
        let bytes = chunkwake_world::nbt::write_network(nbt);
        let packet = play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes);
        self.hub.send_dim_except(self.active_dim(), None, packet);
    }

    fn send_editor_message(&self, uuid: Uuid, key: &str, arg: Option<&str>) {
        let mut value = json!({"translate": key});
        if let Some(arg) = arg {
            value["with"] = json!([{ "text": arg }]);
        }
        self.send_to(
            uuid,
            text::system_chat_json(self.ids.system_chat, &value.to_string(), false),
        );
    }

    /// `ServerPlayer.openJigsawBlock` / `openStructureBlock` / `openTestBlock`:
    /// `block_entity_data` с `saveCustomOnly` блок-сущности.
    pub(super) fn editor_open_packet(&self, pos: [i32; 3]) -> Option<Vec<u8>> {
        let state = self.block(pos)?;
        let name = self.state_name(state).to_owned();
        let (entity, be) = match name.as_str() {
            JIGSAW_BLOCK => (JIGSAW_ENTITY, self.jigsaw_entity(pos, state)),
            STRUCTURE_BLOCK => (STRUCTURE_ENTITY, self.structure_entity(pos, state)),
            TEST_BLOCK => (TEST_ENTITY, self.test_block_entity(pos, state)),
            _ => return None,
        };
        let kind = *chunkwake_world::BLOCK_ENTITY_TYPES.get()?.get(entity)?;
        let bytes = chunkwake_world::nbt::write_network(&be.nbt);
        Some(play::block_entity_data(
            self.ids.block_entity_data,
            pos,
            kind,
            &bytes,
        ))
    }

    /// `ServerGamePacketListenerImpl.handleSetJigsawBlock`.
    pub(super) fn apply_set_jigsaw_block(&self, u: &play::SetJigsawBlock) -> bool {
        let Some(state) = self.block(u.pos) else {
            return false;
        };
        if self.state_name(state) != JIGSAW_BLOCK {
            return false;
        }
        let be = self.jigsaw_entity(u.pos, state);
        let orientation = orientation_of_state(self, state);
        let mut data = JigsawData::load(&be.nbt, default_joint_for_orientation(&orientation));
        data.name = u.name.clone();
        data.target = u.target.clone();
        data.pool = u.pool.clone();
        data.final_state = u.final_state.clone();
        data.joint = if u.joint == "rollable" {
            "rollable"
        } else {
            "aligned"
        };
        data.selection_priority = u.selection_priority;
        data.placement_priority = u.placement_priority;
        let mut nbt = be.nbt;
        data.save(&mut nbt);
        self.set_block_entity(
            u.pos,
            Some(BlockEntity {
                id: JIGSAW_ENTITY.into(),
                nbt: nbt.clone(),
            }),
        );
        self.sync_editor_entity(u.pos, JIGSAW_ENTITY, &nbt);
        true
    }

    /// `ServerGamePacketListenerImpl.handleJigsawGenerate` →
    /// `JigsawBlockEntity.generate`: собирает пул от `pos + front` и ставит
    /// структуру; `keep_jigsaws` оставляет блоки-загадки вместо `final_state`.
    pub(super) fn apply_jigsaw_generate(&self, u: &play::JigsawGenerate) -> bool {
        let Some(state) = self.block(u.pos) else {
            return false;
        };
        if self.state_name(state) != JIGSAW_BLOCK {
            return false;
        }
        let be = self.jigsaw_entity(u.pos, state);
        let orientation = orientation_of_state(self, state);
        let data = JigsawData::load(&be.nbt, default_joint_for_orientation(&orientation));
        let front = jigsaw_front(&orientation);
        let at = [
            u.pos[0] + front[0],
            u.pos[1] + front[1],
            u.pos[2] + front[2],
        ];
        let mut palette = place_cmd::palette_for(self);
        let mut level = BufLevel::new(self);
        let (min_y, height) = place_cmd::world_span(self);
        let placed = chunkwake_worldgen::feature::place_jigsaw(
            &self.survival.data_dir,
            &mut palette,
            &data.pool,
            &data.target,
            u.levels.clamp(0, 20),
            at,
            &mut level,
            self.active_seed(),
            min_y,
            height,
            self.login.spawn.sea_level,
            &|x, z| place_cmd::column_top(self, x, z),
            u.keep_jigsaws,
        );
        if matches!(
            placed,
            Ok(chunkwake_worldgen::feature::StructurePlace::Done)
        ) {
            level.commit();
            true
        } else {
            false
        }
    }

    /// `ServerGamePacketListenerImpl.handleSetTestBlock`.
    pub(super) fn apply_set_test_block(&self, u: &play::SetTestBlock) -> bool {
        let Some(state) = self.block(u.pos) else {
            return false;
        };
        if self.state_name(state) != TEST_BLOCK {
            return false;
        }
        let be = self.test_block_entity(u.pos, state);
        let mut data = TestBlockData::load(&be.nbt);
        let mode = TEST_MODES
            .get(u.mode.clamp(0, 3) as usize)
            .copied()
            .unwrap_or("start");
        data.mode = mode;
        data.message = u.message.clone();
        if test_mode_of_state(self, state) != mode
            && let Some(next) = self.survival.placement.with_prop(state, "mode", mode)
        {
            self.set_block(u.pos, next);
        }
        let mut nbt = be.nbt;
        data.save(&mut nbt);
        self.set_block_entity(
            u.pos,
            Some(BlockEntity {
                id: TEST_ENTITY.into(),
                nbt: nbt.clone(),
            }),
        );
        self.sync_editor_entity(u.pos, TEST_ENTITY, &nbt);
        true
    }

    /// `StructureTemplateManager.get`: `generated` мира, затем датапаки и
    /// ресурсы игры.
    fn structure_file(&self, id: &str) -> Option<std::path::PathBuf> {
        let (ns, path) = id.split_once(':')?;
        let file = format!("{path}.nbt");
        if let Some(dir) = &self.world_dir {
            let generated = dir.join("generated").join(ns).join("structure").join(&file);
            if generated.is_file() {
                return Some(generated);
            }
            let merged = dir
                .join(".chunkwake-datapack-data")
                .join("data")
                .join(ns)
                .join("structure")
                .join(&file);
            if merged.is_file() {
                return Some(merged);
            }
        }
        let data = self
            .survival
            .data_dir
            .join("data")
            .join(ns)
            .join("structure")
            .join(&file);
        data.is_file().then_some(data)
    }

    fn save_structure_box(&self, pos: [i32; 3], data: &StructureData) -> bool {
        if data.mode != "save" {
            return false;
        }
        let Some(id) = &data.name else {
            return false;
        };
        let Some(dir) = &self.world_dir else {
            return false;
        };
        let Some((ns, path)) = id.split_once(':') else {
            return false;
        };
        let [sx, sy, sz] = data.size;
        if sx < 1 || sy < 1 || sz < 1 {
            return false;
        }
        let origin = [
            pos[0] + data.offset[0],
            pos[1] + data.offset[1],
            pos[2] + data.offset[2],
        ];
        let void_state = self
            .survival
            .placement
            .default_state("minecraft:structure_void");
        let mut blocks = Vec::new();
        for dy in 0..sy {
            for dx in 0..sx {
                for dz in 0..sz {
                    let at = [origin[0] + dx, origin[1] + dy, origin[2] + dz];
                    let Some(state) = self.block(at) else {
                        continue;
                    };
                    if Some(state) == void_state {
                        continue;
                    }
                    let name = self.state_name(state).to_owned();
                    if templates::template_skips(&name) {
                        continue;
                    }
                    let props: Vec<(String, String)> = self
                        .survival
                        .placement
                        .props(state)
                        .iter()
                        .cloned()
                        .collect();
                    let be = self.block_entity(at).map(|mut be| {
                        if !be.nbt.contains_key("id") {
                            be.nbt.insert("id".into(), Tag::String(be.id.clone()));
                        }
                        be.nbt
                    });
                    blocks.push(([dx, dy, dz], name, props, be));
                }
            }
        }
        let file = dir
            .join("generated")
            .join(ns)
            .join("structure")
            .join(format!("{path}.nbt"));
        match templates::save_template_file(&file, data.size, blocks) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!("structure block save {id}: {error}");
                false
            }
        }
    }

    fn detect_structure_size_into(&self, pos: [i32; 3], data: &mut StructureData) -> bool {
        if data.mode != "save" {
            return false;
        }
        let min_x = pos[0].saturating_sub(80);
        let max_x = pos[0].saturating_add(80);
        let min_z = pos[2].saturating_sub(80);
        let max_z = pos[2].saturating_add(80);
        let min_y = self.min_y();
        let max_y = self.min_y() + self.template().height() as i32 - 1;
        let mut count = 0;
        let mut bounds: Option<([i32; 3], [i32; 3])> = None;
        {
            let world = self.dim_state().edited.read().unwrap();
            for cx in (min_x >> 4)..=(max_x >> 4) {
                for cz in (min_z >> 4)..=(max_z >> 4) {
                    let Some((column, _)) = world.get(&(cx, cz)) else {
                        continue;
                    };
                    for (&p, be) in &column.block_entities {
                        if be.id != STRUCTURE_ENTITY
                            || p[0] < min_x
                            || p[0] > max_x
                            || p[2] < min_z
                            || p[2] > max_z
                            || p[1] < min_y
                            || p[1] > max_y
                        {
                            continue;
                        }
                        let other = StructureData::load(&be.nbt);
                        if other.mode != "corner" || other.name != data.name {
                            continue;
                        }
                        count += 1;
                        bounds = Some(match bounds {
                            Some((lo, hi)) => (
                                [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
                                [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
                            ),
                            None => (p, p),
                        });
                    }
                }
            }
        }
        let (mut lo, mut hi) = match (count, bounds) {
            (0, _) | (_, None) => return false,
            (1, Some((p, _))) => (p, p),
            (_, Some(b)) => b,
        };
        if count == 1 {
            lo = [lo[0].min(pos[0]), lo[1].min(pos[1]), lo[2].min(pos[2])];
            hi = [hi[0].max(pos[0]), hi[1].max(pos[1]), hi[2].max(pos[2])];
        }
        let dx = hi[0] - lo[0];
        let dy = hi[1] - lo[1];
        let dz = hi[2] - lo[2];
        if dx <= 1 || dy <= 1 || dz <= 1 {
            return false;
        }
        data.offset = [lo[0] - pos[0] + 1, lo[1] - pos[1] + 1, lo[2] - pos[2] + 1];
        data.size = [dx - 1, dy - 1, dz - 1];
        true
    }

    /// `ServerGamePacketListenerImpl.handleSetStructureBlock`.
    pub(super) fn apply_set_structure_block(
        &self,
        u: &play::SetStructureBlock,
        uuid: Uuid,
    ) -> bool {
        let Some(state) = self.block(u.pos) else {
            return false;
        };
        if self.state_name(state) != STRUCTURE_BLOCK {
            return false;
        }
        let be = self.structure_entity(u.pos, state);
        let mut data = StructureData::load(&be.nbt);
        data.mode = MODES
            .get(u.mode.clamp(0, 3) as usize)
            .copied()
            .unwrap_or("data");
        data.name = parse_resource(&u.name);
        data.offset = u.offset;
        data.size = u.size;
        data.mirror = MIRRORS
            .get(u.mirror.clamp(0, 2) as usize)
            .copied()
            .unwrap_or("none");
        data.rotation = ROTATIONS
            .get(u.rotation.clamp(0, 3) as usize)
            .copied()
            .unwrap_or("none");
        data.metadata = u.metadata.clone();
        data.ignore_entities = u.ignore_entities;
        data.strict = u.strict;
        data.show_air = u.show_air;
        data.show_bounding_box = u.show_bounding_box;
        data.integrity = u.integrity;
        data.seed = u.seed;
        let mode = data.mode;
        if mode_of_state(self, state) != mode
            && let Some(next) = self.survival.placement.with_prop(state, "mode", mode)
        {
            self.set_block(u.pos, next);
        }

        if data.name.is_some() {
            match u.update_type {
                1 => {
                    let ok = self.save_structure_box(u.pos, &data);
                    self.send_editor_message(
                        uuid,
                        if ok {
                            "structure_block.save_success"
                        } else {
                            "structure_block.save_failure"
                        },
                        data.name.as_deref(),
                    );
                }
                2 => {
                    let loadable = data.mode == "load"
                        && data
                            .name
                            .as_deref()
                            .and_then(|id| self.structure_file(id))
                            .is_some();
                    if !loadable {
                        self.send_editor_message(
                            uuid,
                            "structure_block.load_not_found",
                            data.name.as_deref(),
                        );
                    } else if let Some(id) = data.name.clone()
                        && let Some(file) = self.structure_file(&id)
                    {
                        match templates::template_file_info(&file) {
                            Ok((size, author)) => {
                                data.author = author;
                                if size == data.size {
                                    let palette = place_cmd::palette_for(self);
                                    let mut level = BufLevel::new(self);
                                    let origin = [
                                        u.pos[0] + data.offset[0],
                                        u.pos[1] + data.offset[1],
                                        u.pos[2] + data.offset[2],
                                    ];
                                    let rotation = parse_template_rotation(data.rotation);
                                    let mirror = parse_template_mirror(data.mirror);
                                    let _ = templates::place_template_file(
                                        &file,
                                        &id,
                                        &palette,
                                        &mut level,
                                        origin,
                                        rotation,
                                        mirror,
                                        data.integrity,
                                        data.seed,
                                        data.strict,
                                    );
                                    level.commit();
                                    self.send_editor_message(
                                        uuid,
                                        "structure_block.load_success",
                                        Some(&id),
                                    );
                                } else {
                                    data.size = size;
                                    self.send_editor_message(
                                        uuid,
                                        "structure_block.load_prepare",
                                        Some(&id),
                                    );
                                }
                            }
                            Err(_) => {
                                self.send_editor_message(
                                    uuid,
                                    "structure_block.load_not_found",
                                    data.name.as_deref(),
                                );
                            }
                        }
                    }
                }
                3 => {
                    let ok = self.detect_structure_size_into(u.pos, &mut data);
                    self.send_editor_message(
                        uuid,
                        if ok {
                            "structure_block.size_success"
                        } else {
                            "structure_block.size_failure"
                        },
                        ok.then_some(data.name.as_deref()).flatten(),
                    );
                }
                _ => {}
            }
        } else {
            self.send_editor_message(
                uuid,
                "structure_block.invalid_structure_name",
                Some(&u.name),
            );
        }
        let mut nbt = be.nbt;
        data.save(&mut nbt);
        self.set_block_entity(
            u.pos,
            Some(BlockEntity {
                id: STRUCTURE_ENTITY.into(),
                nbt: nbt.clone(),
            }),
        );
        self.sync_editor_entity(u.pos, STRUCTURE_ENTITY, &nbt);
        true
    }
}

fn parse_template_rotation(name: &str) -> templates::Rotation {
    match name {
        "clockwise_90" => templates::Rotation::Clockwise90,
        "180" | "clockwise_180" => templates::Rotation::Clockwise180,
        "counterclockwise_90" => templates::Rotation::CounterClockwise90,
        _ => templates::Rotation::None,
    }
}

fn parse_template_mirror(name: &str) -> templates::Mirror {
    match name {
        "left_right" => templates::Mirror::LeftRight,
        "front_back" => templates::Mirror::FrontBack,
        _ => templates::Mirror::None,
    }
}
