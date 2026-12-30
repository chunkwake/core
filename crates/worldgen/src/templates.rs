//! Публичный фасад шаблонов структур для команд: `/place template`.
//!
//! Генератор держит разбор и постановку шаблонов внутри (`feature::template`).
//! Команде нужен только список «куда и что поставить» без процессоров,
//! маркеров и водной логики — его и отдаёт этот модуль.

use crate::feature::{self, Heightmap};
use crate::feature::{load_public, place_into, place_public, size_public};
use std::path::Path;

pub use crate::feature::Palette;

/// Куда поставить: имя блока и его свойства.
pub type BlockStates = [Option<(String, Vec<(String, String)>)>];

/// Один блок постройки: мировые координаты и состояние сервера.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub pos: [i32; 3],
    pub state: u32,
    /// У блока в шаблоне был NBT (сундук, табличка). Сами данные не переносятся.
    pub has_nbt: bool,
}

/// Поворот постройки (`Rotation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    None,
    Clockwise90,
    Clockwise180,
    CounterClockwise90,
}

impl Rotation {
    /// `none`, `clockwise_90`, `clockwise_180`, `counterclockwise_90`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "clockwise_90" => Some(Self::Clockwise90),
            "clockwise_180" => Some(Self::Clockwise180),
            "counterclockwise_90" => Some(Self::CounterClockwise90),
            _ => None,
        }
    }
}

/// Зеркало (`Mirror`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirror {
    None,
    LeftRight,
    FrontBack,
}

impl Mirror {
    /// `none`, `left_right`, `front_back`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "left_right" => Some(Self::LeftRight),
            "front_back" => Some(Self::FrontBack),
            _ => None,
        }
    }
}

/// Ошибка постановки: нет файла, битый NBT, неизвестный блок.
pub struct TemplateError(pub String);

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Размер и блоки шаблона `minecraft:<path>` после поворота и зеркала.
///
/// `origin` — угол постройки в мире (он же точка `pos` из `/place template`).
/// `palette` — палитра генератора: по ней читается NBT шаблона.
pub fn template_blocks(
    data_dir: &Path,
    palette: &feature::Palette,
    id: &str,
    origin: [i32; 3],
    rotation: Rotation,
    mirror: Mirror,
    ignore_air: bool,
) -> Result<Vec<Placed>, TemplateError> {
    let template = load_public(data_dir, palette, id).map_err(TemplateError)?;
    Ok(place_public(
        palette, &template, origin, rotation, mirror, ignore_air,
    ))
}

/// Размер шаблона до поворота: `(ширина, высота, глубина)`.
pub fn template_size(
    data_dir: &Path,
    palette: &feature::Palette,
    id: &str,
) -> Result<[i32; 3], TemplateError> {
    size_public(data_dir, palette, id).map_err(TemplateError)
}

/// Шаблон не найден или `strict` упёрся в незагруженный блок.
pub enum PlaceError {
    Missing(String),
    Strict,
    /// Коробка шаблона задевает незагруженный чанк.
    Unloaded,
}

/// Ставит шаблон в `level`: угол, поворот и зеркало как у `/place template`,
/// блочные сущности — через `place_template_nbt`. Мобы из шаблона не появляются.
// Параметры — публичный API `/place template` (`StructurePlaceSettings`).
/// Информация о шаблоне из произвольного файла `.nbt` (блок структур).
pub fn template_file_info(file: &Path) -> Result<([i32; 3], String), String> {
    crate::feature::template_file_info(file)
}

/// Ставит шаблон из произвольного файла `.nbt` (блок структур:
/// `generated/<namespace>/structure/<id>.nbt`).
#[allow(clippy::too_many_arguments)]
pub fn place_template_file(
    file: &Path,
    id: &str,
    palette: &feature::Palette,
    level: &mut dyn feature::Level,
    origin: [i32; 3],
    rotation: Rotation,
    mirror: Mirror,
    integrity: f32,
    seed: i64,
    strict: bool,
) -> Result<i32, PlaceError> {
    let template =
        crate::feature::load_template_file(file, palette, id).map_err(PlaceError::Missing)?;
    place_into(
        palette, &template, level, origin, rotation, mirror, integrity, seed, strict,
    )
    .map_err(|()| PlaceError::Strict)
}

/// `StructureTemplate.save`: собирает gzip-NBT шаблон из блоков и
/// блок-сущностей; формат читают и `place_template`, и ваниль 26.3.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn save_template_file(
    file: &Path,
    size: [i32; 3],
    blocks: Vec<(
        [i32; 3],
        String,
        Vec<(String, String)>,
        Option<chunkwake_world::nbt::Compound>,
    )>,
) -> Result<(), String> {
    use chunkwake_world::nbt::{Compound, Tag};
    let mut palette: Vec<Compound> = Vec::new();
    let mut index = std::collections::HashMap::<String, i32>::new();
    let mut entries = Vec::new();
    for (pos, name, props, be) in blocks {
        let key = format!("{name}\0{props:?}");
        let state = if let Some(&i) = index.get(&key) {
            i
        } else {
            let i = palette.len() as i32;
            let mut entry = Compound::new();
            entry.insert("id".into(), Tag::String(name));
            if !props.is_empty() {
                let mut p = Compound::new();
                for (k, v) in props {
                    p.insert(k, Tag::String(v));
                }
                entry.insert("properties".into(), Tag::Compound(p));
            }
            palette.push(entry);
            index.insert(key, i);
            i
        };
        let mut block = Compound::new();
        block.insert(
            "pos".into(),
            Tag::List(pos.iter().map(|&v| Tag::Int(v)).collect()),
        );
        block.insert("state".into(), Tag::Int(state));
        if let Some(be) = be {
            block.insert("nbt".into(), Tag::Compound(be));
        }
        entries.push(Tag::Compound(block));
    }
    let palette_list = Tag::List(palette.into_iter().map(Tag::Compound).collect());
    let mut root = Compound::new();
    root.insert(
        "size".into(),
        Tag::List(size.iter().map(|&v| Tag::Int(v)).collect()),
    );
    root.insert("palette".into(), palette_list.clone());
    root.insert("palettes".into(), Tag::List(vec![palette_list]));
    root.insert("blocks".into(), Tag::List(entries));
    root.insert("entities".into(), Tag::List(Vec::new()));
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    chunkwake_world::nbt::write_gzip_file(file, &root)
}

/// `StructureTemplate.fillFromWorld` не пишет `structure_void`.
pub fn template_skips(name: &str) -> bool {
    name == "minecraft:structure_void"
}

/// `StructureTemplate.placeInWorld` (`data_dir`-корень).
#[allow(clippy::too_many_arguments)]
pub fn place_template(
    data_dir: &Path,
    palette: &feature::Palette,
    id: &str,
    level: &mut dyn feature::Level,
    origin: [i32; 3],
    rotation: Rotation,
    mirror: Mirror,
    integrity: f32,
    seed: i64,
    strict: bool,
) -> Result<i32, PlaceError> {
    let template = load_public(data_dir, palette, id).map_err(PlaceError::Missing)?;
    // Ваниль берёт размер шаблона без поворота.
    let far = std::array::from_fn(|i| origin[i] + template.size[i]);
    if !level.resident(origin, far) {
        return Err(PlaceError::Unloaded);
    }
    place_into(
        palette, &template, level, origin, rotation, mirror, integrity, seed, strict,
    )
    .map_err(|()| PlaceError::Strict)
}

/// Уровень поверхностей для адаптера: воздух наверху, без записи в мир.
pub struct Air;

impl feature::Level for Air {
    fn min_y(&self) -> i32 {
        0
    }
    fn height(&self) -> i32 {
        0
    }
    fn get(&self, _x: i32, _y: i32, _z: i32) -> u32 {
        0
    }
    fn set(&mut self, _x: i32, _y: i32, _z: i32, _state: u32) {}
    fn can_write(&self, _x: i32, _z: i32) -> bool {
        false
    }
    fn surface(&self, _kind: Heightmap, _x: i32, _z: i32) -> i32 {
        0
    }
    fn sea_level(&self) -> i32 {
        63
    }
    fn biome(&self, _x: i32, _y: i32, _z: i32) -> u32 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `/place template minecraft:desert_well/well` даёт блоки, а
    /// несуществующий шаблон — пустой (`getOrCreate`).
    #[test]
    fn desert_well_has_blocks() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let states = blocks.states();
        let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        let palette = feature::Palette::new(&data, &states, &state);
        let placed = template_blocks(
            &data,
            &palette,
            "minecraft:desert_well/well",
            [0, 64, 0],
            Rotation::None,
            Mirror::None,
            false,
        )
        .ok()
        .unwrap_or_default();
        assert!(!placed.is_empty());
    }
}
