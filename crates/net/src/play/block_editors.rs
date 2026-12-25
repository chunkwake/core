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
use chunkwake_protocol::play::TestInstanceData;
use chunkwake_world::nbt::{Compound, Tag};
use chunkwake_worldgen::templates;
use serde_json::json;

pub(super) const JIGSAW_BLOCK: &str = "minecraft:jigsaw";
const JIGSAW_ENTITY: &str = "minecraft:jigsaw";
pub(super) const STRUCTURE_BLOCK: &str = "minecraft:structure_block";
const STRUCTURE_ENTITY: &str = "minecraft:structure_block";
pub(super) const TEST_BLOCK: &str = "minecraft:test_block";
const TEST_ENTITY: &str = "minecraft:test_block";
pub(super) const TEST_INSTANCE_BLOCK: &str = "minecraft:test_instance_block";
const TEST_INSTANCE_ENTITY: &str = "minecraft:test_instance_block";

pub(super) fn is_editor_block(name: &str) -> bool {
    matches!(
        name,
        JIGSAW_BLOCK | STRUCTURE_BLOCK | TEST_BLOCK | TEST_INSTANCE_BLOCK
    )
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

#[chunkwake_units::own_unit]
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

#[chunkwake_units::own_unit]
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

#[chunkwake_units::own_unit]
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

fn jigsaw_default_entity() -> BlockEntity {
    let mut nbt = Compound::new();
    JigsawData::default().save(&mut nbt);
    BlockEntity {
        id: JIGSAW_ENTITY.into(),
        nbt,
    }
}

fn structure_default_entity(mode: &'static str) -> BlockEntity {
    let mut nbt = Compound::new();
    StructureData::new(mode).save(&mut nbt);
    BlockEntity {
        id: STRUCTURE_ENTITY.into(),
        nbt,
    }
}

fn test_default_entity(mode: &'static str) -> BlockEntity {
    let mut nbt = Compound::new();
    TestBlockData::new(mode).save(&mut nbt);
    BlockEntity {
        id: TEST_ENTITY.into(),
        nbt,
    }
}

fn test_instance_default_entity() -> BlockEntity {
    let mut body = Compound::new();
    body.insert("size".into(), Tag::IntArray(vec![0, 0, 0]));
    body.insert("rotation".into(), Tag::String("none".into()));
    body.insert("ignore_entities".into(), Tag::Byte(0));
    body.insert("status".into(), Tag::String("cleared".into()));
    let mut nbt = Compound::new();
    nbt.insert("data".into(), Tag::Compound(body));
    BlockEntity {
        id: TEST_INSTANCE_ENTITY.into(),
        nbt,
    }
}

/// Блок-сущность по умолчанию для только что поставленного блока.
/// Вызывается под замком `edited` из [`PlayPlan::set_block`], поэтому не
/// читает мир.
pub(super) fn default_entity_for_state(plan: &PlayPlan, state: u32) -> Option<BlockEntity> {
    let name = plan.state_name(state);
    match name {
        JIGSAW_BLOCK => Some(jigsaw_default_entity()),
        STRUCTURE_BLOCK => Some(structure_default_entity(mode_of_state(plan, state))),
        TEST_BLOCK => Some(test_default_entity(test_mode_of_state(plan, state))),
        TEST_INSTANCE_BLOCK => Some(test_instance_default_entity()),
        // Движущийся блок заводит свою блок-сущность сам, с грузом.
        "minecraft:moving_piston" => None,
        // `LevelChunk.setBlockState`: `EntityBlock.newBlockEntity`.
        _ => super::generated_block_entity(name),
    }
}

/// Редакторская блок-сущность по имени блока, когда состояния нет
/// (чанк пришёл от генератора или популятора плагина).
pub(super) fn default_generated_entity(name: &str) -> Option<BlockEntity> {
    match name {
        JIGSAW_BLOCK => Some(jigsaw_default_entity()),
        // `mode_of_state` без состояния даёт режим по умолчанию `load`.
        STRUCTURE_BLOCK => Some(structure_default_entity("load")),
        // `test_mode_of_state` без состояния даёт режим по умолчанию `start`.
        TEST_BLOCK => Some(test_default_entity("start")),
        TEST_INSTANCE_BLOCK => Some(test_instance_default_entity()),
        _ => None,
    }
}

#[own_unit]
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

    pub(super) fn sync_editor_entity(&self, pos: [i32; 3], entity: &str, nbt: &Compound) {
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
            TEST_INSTANCE_BLOCK => (TEST_INSTANCE_ENTITY, self.test_instance_entity(pos, state)),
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

    /// `TestInstanceBlockEntity` хранит данные в `data` (`TestInstanceBlockEntity`
    /// 26.3), старые маркеры `/test` — в корне NBT.
    fn test_instance_parts(nbt: &Compound) -> (&Compound, bool) {
        match nbt.get("data").and_then(Tag::as_compound) {
            Some(data) => (data, true),
            None => (nbt, false),
        }
    }

    pub(crate) fn test_instance_test_id(nbt: &Compound) -> String {
        Self::test_instance_parts(nbt)
            .0
            .get("test")
            .and_then(Tag::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn test_instance_size(nbt: &Compound) -> Option<[i32; 3]> {
        let v = Self::test_instance_parts(nbt).0.get("size")?.clone();
        if let Some(values) = v.as_int_array()
            && values.len() >= 3
        {
            return Some([values[0], values[1], values[2]]);
        }
        let list = v.as_list()?;
        if list.len() < 3 {
            return None;
        }
        Some([
            list[0].as_i64()? as i32,
            list[1].as_i64()? as i32,
            list[2].as_i64()? as i32,
        ])
    }

    fn save_test_instance_data(
        &self,
        pos: [i32; 3],
        mut nbt: Compound,
        data: &TestInstanceData,
    ) -> Compound {
        let mut body = Compound::new();
        if let Some(test) = &data.test {
            body.insert("test".into(), Tag::String(test.clone()));
        }
        body.insert("size".into(), Tag::IntArray(data.size.to_vec()));
        let rotation = ROTATIONS
            .get(data.rotation.rem_euclid(4) as usize)
            .copied()
            .unwrap_or("none");
        body.insert("rotation".into(), Tag::String(rotation.to_owned()));
        body.insert(
            "ignore_entities".into(),
            Tag::Byte(i8::from(data.ignore_entities)),
        );
        let status = TEST_INSTANCE_STATUSES
            .get(data.status.clamp(0, 2) as usize)
            .copied()
            .unwrap_or("cleared");
        body.insert("status".into(), Tag::String(status.to_owned()));
        if let Some(tag) = &data.error_message {
            body.insert(
                "error_message".into(),
                crate::configuration::json_to_nbt(tag),
            );
        }
        // Старые поля маркера `/test` больше не нужны, но пользовательские
        // ключи (например `failed`) сохраняем.
        nbt.remove("test");
        nbt.remove("size");
        nbt.insert("data".into(), Tag::Compound(body));
        let _ = pos;
        nbt
    }

    fn test_instance_def(&self, id: &str) -> Option<TestInstanceDef> {
        let (ns, path) = id.split_once(':')?;
        let file = format!("{path}.json");
        let mut roots = Vec::new();
        if let Some(dir) = &self.world_dir {
            let merged = dir.join(".chunkwake-datapack-data");
            if merged.is_dir() {
                roots.push(merged);
            }
        }
        roots.push(self.survival.data_dir.clone());
        for root in roots {
            let file = root.join("data").join(ns).join("test_instance").join(&file);
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            return Some(TestInstanceDef::from_json(&v));
        }
        None
    }

    fn describe_test_instance(&self, id: &str, def: &TestInstanceDef) -> serde_json::Value {
        let blue = |value: serde_json::Value| {
            let mut v = value;
            if let Some(obj) = v.as_object_mut() {
                obj.insert("color".into(), serde_json::json!("blue"));
            }
            v
        };
        let row = |key: &str, value: serde_json::Value| {
            json!({
                "translate": key,
                "with": [value],
                "extra": [{"text": "\n"}],
            })
        };
        let type_row = row(
            "test_instance.description.type",
            blue(json!({"translate": format!("test_instance.type.{}", def.kind)})),
        );
        let mut rows = vec![type_row];
        if def.kind == "function"
            && let Some(function) = &def.function
        {
            rows.push(row(
                "test_instance.description.function",
                blue(json!({"text": function})),
            ));
        }
        rows.push(row(
            "test_instance.description.structure",
            blue(json!({"text": def.structure})),
        ));
        rows.push(row(
            "test_instance.description.batch",
            blue(json!({"text": def.environment})),
        ));
        rows.push(row(
            "test_instance.description.dimension",
            blue(json!({"text": def.dimension})),
        ));
        let mut head = rows.remove(0);
        if let Some(obj) = head.as_object_mut() {
            obj.insert(
                "extra".into(),
                serde_json::json!([
                    {"text": "\n"},
                    *rows.into_iter().collect::<Vec<_>>().as_slice()
                ]),
            );
        }
        let _ = id;
        head
    }

    fn send_test_instance_message(
        &self,
        uuid: Uuid,
        key: &str,
        args: &[serde_json::Value],
        color: Option<&str>,
    ) {
        let mut value = json!({"translate": key});
        if !args.is_empty() {
            value["with"] = serde_json::Value::Array(args.to_vec());
        }
        if let Some(color) = color {
            value["color"] = json!(color);
        }
        self.send_to(
            uuid,
            text::system_chat_json(self.ids.system_chat, &value.to_string(), false),
        );
    }

    fn clear_test_instance_space(&self, origin: [i32; 3], size: [i32; 3], padding: i32) {
        let air = self
            .survival
            .placement
            .default_state("minecraft:air")
            .unwrap_or(0);
        let lo = [
            origin[0] - padding,
            origin[1] - padding,
            origin[2] - padding,
        ];
        let hi = [
            origin[0] + size[0] - 1 + padding,
            origin[1] + size[1] - 1 + padding,
            origin[2] + size[2] - 1 + padding,
        ];
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                for z in lo[2]..=hi[2] {
                    let pos = [x, y, z];
                    if self.block(pos).is_some_and(|s| s != air) {
                        self.place_block(pos, air);
                    }
                }
            }
        }
    }

    fn place_test_instance_structure(
        &self,
        pos: [i32; 3],
        data: &TestInstanceData,
        def: &TestInstanceDef,
    ) -> bool {
        if data.test.is_none() {
            return false;
        }
        let Some(file) = self.structure_file(&def.structure) else {
            return false;
        };
        let metadata = self.test_instance_metadata(pos, data, def);
        self.clear_test_instance_space(metadata.structure_pos, metadata.size, def.padding);
        let palette = place_cmd::palette_for(self);
        let mut level = BufLevel::new(self);
        let rotation = parse_template_rotation(metadata.rotation);
        let placed = templates::place_template_file(
            &file,
            &def.structure,
            &palette,
            &mut level,
            metadata.start_corner,
            rotation,
            templates::Mirror::None,
            1.0,
            0,
            false,
        );
        if placed.is_ok() {
            level.commit();
            true
        } else {
            false
        }
    }

    fn test_instance_size_from_file(file: &std::path::Path) -> Option<[i32; 3]> {
        templates::template_file_info(file)
            .ok()
            .map(|(size, _)| size)
    }

    fn test_instance_metadata(
        &self,
        pos: [i32; 3],
        data: &TestInstanceData,
        def: &TestInstanceDef,
    ) -> TestInstanceMeta {
        let padding = def.padding;
        let structure_pos = [pos[0] + padding, pos[1] + padding + 1, pos[2] + padding + 1];
        let rot_idx = (data.rotation.rem_euclid(4) + def.rotation.rem_euclid(4)).rem_euclid(4);
        let rotation = ROTATIONS.get(rot_idx as usize).copied().unwrap_or("none");
        let size = data.size;
        let start_corner = match rot_idx {
            1 => [
                structure_pos[0] + size[2] - 1,
                structure_pos[1],
                structure_pos[2],
            ],
            2 => [
                structure_pos[0] + size[0] - 1,
                structure_pos[1],
                structure_pos[2] + size[2] - 1,
            ],
            3 => [
                structure_pos[0],
                structure_pos[1],
                structure_pos[2] + size[0] - 1,
            ],
            _ => structure_pos,
        };
        TestInstanceMeta {
            structure_pos,
            start_corner,
            size,
            rotation,
        }
    }

    fn test_instance_structure_origin(&self, pos: [i32; 3], def: &TestInstanceDef) -> [i32; 3] {
        let padding = def.padding;
        [pos[0] + padding, pos[1] + padding + 1, pos[2] + padding + 1]
    }

    fn save_test_instance_structure(
        &self,
        pos: [i32; 3],
        data: &TestInstanceData,
        def: Option<&TestInstanceDef>,
    ) -> Option<String> {
        let id = def
            .map(|d| d.structure.clone())
            .or_else(|| data.test.clone())?;
        let (ns, path) = id.split_once(':')?;
        let dir = self.world_dir.as_ref()?;
        let origin = match def {
            Some(def) => self.test_instance_structure_origin(pos, def),
            None => [pos[0], pos[1] + 1, pos[2] + 1],
        };
        let [sx, sy, sz] = data.size;
        if sx < 1 || sy < 1 || sz < 1 {
            return None;
        }
        let air = self.survival.placement.default_state("minecraft:air");
        let void = self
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
                    if Some(state) == air || Some(state) == void {
                        continue;
                    }
                    let name = self.state_name(state).to_owned();
                    if templates::template_skips(&name) {
                        continue;
                    }
                    let props = self.survival.placement.props(state).iter();
                    let props: Vec<(String, String)> =
                        props.map(|&(k, v)| (k.to_owned(), v.to_owned())).collect();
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
            Ok(()) => Some(id),
            Err(error) => {
                tracing::warn!("test instance save {id}: {error}");
                None
            }
        }
    }

    /// `ServerGamePacketListenerImpl.handleTestInstanceBlockAction`.
    pub(super) fn apply_test_instance_block_action(
        &self,
        u: &play::TestInstanceBlockAction,
        uuid: Uuid,
    ) -> bool {
        let Some(state) = self.block(u.pos) else {
            return false;
        };
        if self.state_name(state) != TEST_INSTANCE_BLOCK {
            return false;
        }
        let be = self.test_instance_entity(u.pos, state);
        match u.action {
            0 | 1 => {
                // INIT / QUERY: только описание теста (и размер для QUERY);
                // блок-сущность и мир не меняются.
                let def = u
                    .data
                    .test
                    .as_deref()
                    .and_then(|id| self.test_instance_def(id));
                let status = match &def {
                    Some(def) => {
                        self.describe_test_instance(u.data.test.as_deref().unwrap_or(""), def)
                    }
                    None => json!({
                        "translate": "test_instance.description.no_test",
                        "color": "red",
                    }),
                };
                let size = if u.action == 1 {
                    u.data
                        .test
                        .as_deref()
                        .and_then(|id| self.test_instance_def(id))
                        .and_then(|def| self.structure_file(&def.structure))
                        .and_then(|file| Self::test_instance_size_from_file(&file))
                } else {
                    None
                };
                self.send_to(
                    uuid,
                    play::test_instance_block_status(
                        self.ids.test_instance_block_status,
                        &status,
                        size,
                    ),
                );
                true
            }
            2..=6 => {
                let mut data = TestInstanceData {
                    test: u.data.test.clone(),
                    size: u.data.size,
                    rotation: u.data.rotation.rem_euclid(4),
                    ignore_entities: u.data.ignore_entities,
                    status: u.data.status.clamp(0, 2),
                    error_message: u.data.error_message.clone(),
                };
                let mut nbt = be.nbt;
                let def = data
                    .test
                    .as_deref()
                    .and_then(|id| self.test_instance_def(id));
                match u.action {
                    3 => {
                        // RESET: очистить площадку, поставить шаблон и сбросить
                        // статус/ошибку.
                        let placed = match (&data.test, &def) {
                            (Some(_), Some(def)) => {
                                self.place_test_instance_structure(u.pos, &data, def)
                            }
                            _ => false,
                        };
                        if placed {
                            let name = data
                                .test
                                .clone()
                                .unwrap_or_else(|| "test_instance_block.invalid".into());
                            self.send_test_instance_message(
                                uuid,
                                "test_instance_block.reset_success",
                                &[json!({"text": name})],
                                Some("green"),
                            );
                        }
                        data.status = 0;
                        data.error_message = None;
                    }
                    4 | 5 => {
                        let saved = self.save_test_instance_structure(u.pos, &data, def.as_ref());
                        if saved.is_none() {
                            self.send_test_instance_message(
                                uuid,
                                "test_instance_block.error.unable_to_save",
                                &[json!(u.pos[0]), json!(u.pos[1]), json!(u.pos[2])],
                                Some("red"),
                            );
                        } else if u.action == 5 {
                            self.send_to(
                                uuid,
                                text::system_chat_json(
                                    self.ids.system_chat,
                                    &json!({
                                        "text": "Test structure exporting is disabled",
                                        "color": "red",
                                    })
                                    .to_string(),
                                    false,
                                ),
                            );
                        }
                    }
                    6 => {
                        // RUN: без теста или шаблона — красная ошибка, иначе
                        // старт и запуск (function — командой, block_based —
                        // в очередь игровых тестов).
                        if def.is_none() {
                            self.send_test_instance_message(
                                uuid,
                                "test_instance_block.error.no_test",
                                &[json!(u.pos[0]), json!(u.pos[1]), json!(u.pos[2])],
                                Some("red"),
                            );
                        } else if let Some(def) = &def {
                            if !self.place_test_instance_structure(u.pos, &data, def) {
                                self.send_test_instance_message(
                                    uuid,
                                    "test_instance_block.error.no_test_structure",
                                    &[json!(u.pos[0]), json!(u.pos[1]), json!(u.pos[2])],
                                    Some("red"),
                                );
                            } else {
                                let name = data.test.clone().unwrap_or_default();
                                self.send_test_instance_message(
                                    uuid,
                                    "test_instance_block.starting",
                                    &[json!({"text": name.clone()})],
                                    None,
                                );
                                let run_failure = if let Some(function) = &def.function {
                                    let meta = self.test_instance_metadata(u.pos, &data, def);
                                    let line = format!(
                                        "execute positioned {} {} {} run function {function}",
                                        meta.start_corner[0],
                                        meta.start_corner[1],
                                        meta.start_corner[2]
                                    );
                                    let source = super::commands::dispatch::Source::player(
                                        uuid, "Server", 4,
                                    );

                                    match self.run_command(&source, &line) {
                                        Some(
                                            super::commands::dispatch::Outcome::Feedback(value)
                                            | super::commands::dispatch::Outcome::Broadcast(value),
                                        ) => {
                                            value.get("color").and_then(|c| c.as_str())
                                                == Some("red")
                                                || value
                                                    .get("translate")
                                                    .and_then(|v| v.as_str())
                                                    .is_some_and(|k| k.contains("failed"))
                                        }
                                        Some(super::commands::dispatch::Outcome::Silent) => false,
                                        None => true,
                                    }
                                } else {
                                    self.enqueue_game_test(
                                        meta_origin(self, u.pos, &data, def),
                                        def.max_ticks,
                                        def.setup_ticks,
                                    );
                                    false
                                };
                                if run_failure {
                                    data.status = 2;
                                    data.error_message =
                                        Some(json!({"translate": "commands.test.summary.failed"}));
                                } else {
                                    data.status = 1;
                                    data.error_message = None;
                                }
                            }
                        }
                    }
                    _ => {}
                }
                nbt = self.save_test_instance_data(u.pos, nbt, &data);
                self.set_block_entity(
                    u.pos,
                    Some(BlockEntity {
                        id: TEST_INSTANCE_ENTITY.into(),
                        nbt: nbt.clone(),
                    }),
                );
                self.sync_editor_entity(u.pos, TEST_INSTANCE_ENTITY, &nbt);
                true
            }
            _ => false,
        }
    }
}

#[own_unit]
impl PlayPlan {
    fn test_instance_entity(&self, pos: [i32; 3], state: u32) -> BlockEntity {
        if let Some(be) = self
            .block_entity(pos)
            .filter(|be| be.id == TEST_INSTANCE_ENTITY)
        {
            return be;
        }
        let be = default_entity_for_state(self, state)
            .expect("test instance block default block entity");
        self.set_block_entity(pos, Some(be.clone()));
        be
    }
}

fn meta_origin(
    plan: &PlayPlan,
    pos: [i32; 3],
    data: &TestInstanceData,
    def: &TestInstanceDef,
) -> [i32; 3] {
    let _ = (plan, data);
    [pos[0], pos[1] + def.padding, pos[2]]
}

/// Служебные структуры для данных и действий блока тестов.
const TEST_INSTANCE_STATUSES: [&str; 3] = ["cleared", "running", "finished"];

#[derive(Clone, Debug)]
struct TestInstanceDef {
    kind: String,
    structure: String,
    function: Option<String>,
    environment: String,
    dimension: String,
    rotation: i32,
    max_ticks: i32,
    setup_ticks: i32,
    padding: i32,
}

impl Default for TestInstanceDef {
    fn default() -> Self {
        Self {
            kind: "block_based".into(),
            structure: "minecraft:empty".into(),
            function: None,
            environment: "minecraft:default".into(),
            dimension: "minecraft:overworld".into(),
            rotation: 0,
            max_ticks: 100,
            setup_ticks: 0,
            padding: 0,
        }
    }
}

#[chunkwake_units::own_unit]
impl TestInstanceDef {
    fn from_json(v: &serde_json::Value) -> Self {
        let mut out = Self::default();
        if let Some(kind) = v.get("type").and_then(|x| x.as_str()) {
            out.kind = kind.strip_prefix("minecraft:").unwrap_or(kind).to_owned();
        }
        if let Some(structure) = v.get("structure").and_then(|x| x.as_str()) {
            out.structure = structure.to_owned();
        }
        if let Some(function) = v.get("function").and_then(|x| x.as_str()) {
            out.function = Some(function.to_owned());
        }
        if let Some(env) = v.get("environment").and_then(|x| x.as_str()) {
            out.environment = env.to_owned();
        }
        if let Some(dim) = v.get("dimension").and_then(|x| x.as_str()) {
            out.dimension = dim.to_owned();
        }
        if let Some(rotation) = v.get("rotation").and_then(|x| x.as_str()) {
            out.rotation = parse_rotation(rotation)
                .and_then(|name| ROTATIONS.iter().position(|r| *r == name))
                .unwrap_or(0) as i32;
        }
        if let Some(n) = v.get("max_ticks").and_then(|x| x.as_i64()) {
            out.max_ticks = n.clamp(0, i32::MAX as i64) as i32;
        }
        if let Some(n) = v.get("setup_ticks").and_then(|x| x.as_i64()) {
            out.setup_ticks = n.clamp(0, i32::MAX as i64) as i32;
        }
        if let Some(n) = v.get("padding").and_then(|x| x.as_i64()) {
            out.padding = n.clamp(0, 128) as i32;
        }
        out
    }
}

struct TestInstanceMeta {
    structure_pos: [i32; 3],
    start_corner: [i32; 3],
    size: [i32; 3],
    rotation: &'static str,
}
#[own_unit]
impl PlayPlan {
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
    pub(super) fn structure_file(&self, id: &str) -> Option<std::path::PathBuf> {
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
                    let props = self.survival.placement.props(state).iter();
                    let props: Vec<(String, String)> =
                        props.map(|&(k, v)| (k.to_owned(), v.to_owned())).collect();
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
