//! Хранение мира в формате Anvil (`region/r.X.Z.mca`), совместимом с ванилой:
//! чанк — NBT-compound с секциями `block_states`/`biomes` (палитра + long-массив).

use crate::light::LightLayer;
use crate::nbt::{self, Compound, Tag};
pub use crate::region_codec::Codec;
use crate::region_codec::{self, EXTERNAL, PayloadEncoder};
use crate::{Biomes, ChunkColumn, Section, Storage, bits_for, pack};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Имена состояний блоков и биомов ↔ их ID (сетевые/внутренние).
pub trait Names {
    fn block_name(&self, id: u32) -> Option<(&str, &[(&str, &str)])>;
    fn block_id(&self, name: &str, props: &[(String, String)]) -> Option<u32>;
    /// Состояние по умолчанию: нужно, когда в файле нет свойств блока.
    fn block_default(&self, name: &str) -> Option<u32>;
    fn biome_name(&self, id: u32) -> Option<&str>;
    fn biome_id(&self, name: &str) -> Option<u32>;
    /// Сид «дрожания» границ биомов: им раскладываются чанки до 26.4.
    fn biome_zoom_seed(&self) -> i64 {
        0
    }
}

/// `DataVersion` из `version.json` (`world_version`) и нижняя секция мира.
#[derive(Clone, Copy, Debug)]
pub struct Format {
    pub data_version: i32,
    pub min_section: i32,
}

/// Одно значение `SimpleBitStorage` (обратное к `pack`).
fn unpack_at(data: &[i64], bits: u32, i: usize) -> u32 {
    let per_long = (64 / bits) as usize;
    let mask = (1u64 << bits) - 1;
    let l = data.get(i / per_long).copied().unwrap_or(0) as u64;
    ((l >> ((i % per_long) as u32 * bits)) & mask) as u32
}

fn string(s: &str) -> Tag {
    Tag::String(s.to_owned())
}

/// Палитра + данные, как в `PalettedContainer` ванилы. `None` для данных — одно значение.
/// Порядок палитры — первое появление в секции, не порядок внутренних слотов.
fn palettize(s: &Section) -> (Vec<u32>, Option<Vec<i64>>) {
    let p = match &s.storage {
        Storage::Single(state) => return (vec![*state], None),
        Storage::Paletted(p) => p,
    };
    let (palette, rank) = p.first_seen_palette();
    if palette.len() == 1 {
        return (palette, None);
    }
    let bits = bits_for(palette.len()).max(4);
    let mut data = Vec::with_capacity(4096usize.div_ceil((64 / bits) as usize));
    p.idx
        .emit_remapped(&rank, bits, |long| data.push(long as i64));
    (palette, Some(data))
}

pub fn chunk_to_nbt(
    c: &ChunkColumn,
    (x, z): (i32, i32),
    f: Format,
    names: &dyn Names,
) -> Result<Compound, String> {
    let mut sections = Vec::with_capacity(c.sections.len());
    for (i, s) in c.sections.iter().enumerate() {
        let (palette, data) = palettize(s);
        let mut states = Compound::new();
        // NBT-список однотипен: либо все записи строки (ни у одного блока нет
        // свойств), либо все компаунды `{"id", "properties"}`.
        let any_props = palette
            .iter()
            .any(|&id| names.block_name(id).is_some_and(|(_, p)| !p.is_empty()));
        let palette = palette
            .iter()
            .map(|&id| {
                let (name, props) = names
                    .block_name(id)
                    .ok_or_else(|| format!("unknown block state {id}"))?;
                if !any_props {
                    return Ok(Tag::String(name.to_owned()));
                }
                let mut e = Compound::new();
                e.insert("id".into(), string(name));
                let p = props
                    .iter()
                    .map(|&(k, v)| (k.to_owned(), string(v)))
                    .collect::<BTreeMap<_, _>>();
                e.insert("properties".into(), Tag::Compound(p));
                Ok(Tag::Compound(e))
            })
            .collect::<Result<Vec<_>, String>>()?;
        states.insert("palette".into(), Tag::List(palette));
        if let Some(d) = data {
            states.insert("data".into(), Tag::LongArray(d));
        }
        let mut sec = Compound::new();
        sec.insert("Y".into(), Tag::Byte((f.min_section + i as i32) as i8));
        sec.insert("block_states".into(), Tag::Compound(states));
        sec.insert("biomes".into(), biomes_to_nbt(&s.biome, names)?);
        // Небо пишем всегда (у ванилы отсутствие = «как секция выше»),
        // блочный — только ненулевой.
        let bytes = |l: &LightLayer| {
            let mut raw = Vec::with_capacity(2048);
            l.write_i8(&mut raw);
            Tag::ByteArray(raw)
        };
        if c.has_skylight {
            sec.insert("SkyLight".into(), bytes(&c.sky_light[i]));
        }
        if !c.block_light[i].is_zero() {
            sec.insert("BlockLight".into(), bytes(&c.block_light[i]));
        }
        sections.push(Tag::Compound(sec));
    }
    let mut root = Compound::new();
    root.insert("DataVersion".into(), Tag::Int(f.data_version));
    root.insert("xPos".into(), Tag::Int(x));
    root.insert("zPos".into(), Tag::Int(z));
    root.insert("yPos".into(), Tag::Int(f.min_section));
    root.insert("status".into(), string("minecraft:full"));
    root.insert("LastUpdate".into(), Tag::Long(0));
    root.insert("InhabitedTime".into(), Tag::Long(0));
    root.insert("isLightOn".into(), Tag::Byte(1));
    // `Heightmaps` обязателен для тех, кто читает мир не через наш сервер:
    // без него BlueMap не рисует чанк вообще (проверено на 1303 чанках —
    // раздела не было ни у одного, и карта оставалась пустой).
    root.insert("Heightmaps".into(), heightmaps_for_nbt(c));
    root.insert("sections".into(), Tag::List(sections));
    let block_entities = c
        .block_entities
        .iter()
        .map(|(&[x, y, z], be)| {
            let mut t = be.nbt.clone();
            t.insert("id".into(), string(&be.id));
            t.insert("x".into(), Tag::Int(x));
            t.insert("y".into(), Tag::Int(y));
            t.insert("z".into(), Tag::Int(z));
            t.insert("keepPacked".into(), Tag::Byte(0));
            Tag::Compound(t)
        })
        .collect();
    root.insert("block_entities".into(), Tag::List(block_entities));
    // `LevelChunkTicks.save`: запланированные тики переживают перезапуск.
    let min_y = f.min_section * 16;
    let ticks = |list: &[([i32; 3], u64, i8)], fluid: bool| {
        let one = |&([x, y, z], delay, priority): &([i32; 3], u64, i8)| {
            let ry = y - min_y;
            if ry < 0 || ry as usize >= c.height() {
                return None;
            }
            let state = c.block((x & 15) as usize, ry as usize, (z & 15) as usize);
            let (name, _) = names.block_name(state)?;
            let id = match (fluid, name) {
                (false, _) => name,
                (true, "minecraft:lava") => name,
                (true, _) => "minecraft:water",
            };
            let mut t = Compound::new();
            t.insert("i".into(), string(id));
            t.insert("x".into(), Tag::Int(x));
            t.insert("y".into(), Tag::Int(y));
            t.insert("z".into(), Tag::Int(z));
            t.insert("t".into(), Tag::Int(delay.min(i32::MAX as u64) as i32));
            t.insert("p".into(), Tag::Int(priority.into()));
            Some(Tag::Compound(t))
        };
        Tag::List(list.iter().filter_map(one).collect())
    };
    root.insert("block_ticks".into(), ticks(&c.saved_ticks, false));
    root.insert("fluid_ticks".into(), ticks(&c.saved_fluids, true));
    Ok(root)
}

fn biomes_to_nbt(biomes: &Biomes, names: &dyn Names) -> Result<Tag, String> {
    let name_of = |id| {
        names
            .biome_name(id)
            .ok_or_else(|| format!("unknown biome {id}"))
    };
    let mut out = Compound::new();
    let stored = match biomes {
        Biomes::Single(id) => {
            out.insert("palette".into(), Tag::List(vec![string(name_of(*id)?)]));
            return Ok(Tag::Compound(out));
        }
        Biomes::Paletted(stored) => stored,
    };
    let palette: Vec<&str> = stored
        .palette()
        .iter()
        .map(|&id| name_of(id))
        .collect::<Result<_, _>>()?;
    // В файле запись определяется именем: разные внутренние ID могут
    // ссылаться на один биом.
    let first = |i: usize| palette.iter().position(|&n| n == palette[i]).unwrap_or(i);
    if (0..palette.len()).any(|i| first(i) != i) {
        let ids = stored.palette();
        let cells: Vec<u32> = biomes
            .cells()
            .into_iter()
            .map(|id| ids[first(ids.iter().position(|&p| p == id).unwrap_or(0))])
            .collect();
        return biomes_to_nbt(&Biomes::from_cells(&cells), names);
    }
    let data = stored.data().iter().map(|&long| long as i64).collect();
    out.insert("data".into(), Tag::LongArray(data));
    out.insert(
        "palette".into(),
        Tag::List(palette.into_iter().map(string).collect()),
    );
    Ok(Tag::Compound(out))
}

/// `Heightmaps` для NBT: четыре карты, которые ждёт ваниль и её потребители.
///
/// Формат: `map<string, long[]>` — ключ это тип карты, значение это 256 высот
/// по `bits_for(height + 1)` бит, упакованных без пересечения границ long.
/// Позиция в массиве — `z * 16 + x`.
///
/// `WORLD_SURFACE` включает листву (и всё непустое), `OCEAN_FLOOR` пропускает
/// воду и листву, `MOTION_BLOCKING` останавливается на жидкостях,
/// `MOTION_BLOCKING_NO_LEAVES` — то же, но без листвы.
///
/// Нужен снаружи: старые миры писались без раздела, и `WorldStorage`
/// дописывает его, не пересчитывая блоки.
pub fn heightmaps_for_nbt(c: &ChunkColumn) -> Tag {
    let bits = bits_for((c.height() + 1).max(1));
    let maps = c.heightmaps_for_save();
    const NAMES: [&str; 4] = [
        "WORLD_SURFACE",
        "OCEAN_FLOOR",
        "MOTION_BLOCKING",
        "MOTION_BLOCKING_NO_LEAVES",
    ];
    let mut out = Compound::new();
    for (i, name) in NAMES.into_iter().enumerate() {
        let packed = pack(&maps[i], bits);
        out.insert(
            name.into(),
            Tag::LongArray(packed.into_iter().map(|v| v as i64).collect()),
        );
    }
    Tag::Compound(out)
}

/// Палитра и номера раздела `biomes`; неизвестные имена — `default`.
fn biome_parts<'a>(sec: &'a Compound, names: &dyn Names, default: u32) -> (Vec<u32>, &'a [i64]) {
    let Some(b) = sec.get("biomes").and_then(Tag::as_compound) else {
        return (vec![default], &[]);
    };
    let ids: Vec<u32> = b
        .get("palette")
        .and_then(Tag::as_list)
        .unwrap_or(&[])
        .iter()
        .map(|e| {
            e.as_str()
                .and_then(|n| names.biome_id(n))
                .unwrap_or(default)
        })
        .collect();
    if ids.is_empty() {
        return (vec![default], &[]);
    }
    let data = b.get("data").and_then(Tag::as_long_array).unwrap_or(&[]);
    (ids, data)
}

/// С этой версии биомы лежат по блокам (`MoveNoiseBiomesFix`), раньше — по
/// клеткам 4×4×4.
const BLOCK_BIOMES: i32 = 5116;

/// Биомы чанка старого формата: 64 клетки на секцию раскладываются по блокам
/// так же, как это делал клиент. У соседей спросить нельзя, поэтому за краем
/// чанка повторяется его крайняя клетка.
fn old_biomes(
    sections: &[Tag],
    f: Format,
    count: usize,
    at: [i32; 2],
    names: &dyn Names,
    default: u32,
) -> Vec<Biomes> {
    let mut quarts = vec![default; count * 64];
    for sec in sections.iter().filter_map(Tag::as_compound) {
        let Some(y) = sec.get("Y").and_then(Tag::as_i64) else {
            continue;
        };
        let start = (y as i32 - f.min_section) as usize;
        let Some(out) = quarts.chunks_mut(64).nth(start) else {
            continue;
        };
        let (ids, data) = biome_parts(sec, names, default);
        let bits = bits_for(ids.len()).max(1);
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = ids
                .get(unpack_at(data, bits, i) as usize)
                .copied()
                .unwrap_or(default);
        }
    }
    crate::spread_alone(names.biome_zoom_seed(), at, f.min_section * 4, &quarts)
}

/// Сгенерирован ли чанк до конца. Недоделанные чанки ванили (`noise`,
/// `features`…) не годятся для игры: их проще создать заново.
pub fn is_full(root: &Compound) -> bool {
    root.get("status")
        .or_else(|| root.get("Status"))
        .and_then(Tag::as_str)
        .is_none_or(|status| status.trim_start_matches("minecraft:") == "full")
}

/// Чанк из NBT. Размеры и биты берутся из `template`; секции, которых нет в
/// файле, остаются пустыми (воздух), неизвестные блоки становятся воздухом.
/// Второе значение — `true`, если свет прочитан из файла; иначе его надо
/// пересчитать (`light::relight_column`).
pub fn chunk_from_nbt(
    root: &Compound,
    template: &ChunkColumn,
    f: Format,
    names: &dyn Names,
) -> Result<(ChunkColumn, bool), String> {
    let default_biome = template
        .sections
        .first()
        .map_or(0, |s| s.biome.uniform().unwrap_or(0));
    // Столбец собирается заново, а не клонируется из шаблона: клон скопировал
    // бы все секции (по `Arc` на каждую) и тут же заменил их пустыми. От
    // шаблона нужны только размеры и флаги.
    let n = template.sections.len();
    let has_skylight = template.has_skylight;
    let mut c = ChunkColumn {
        sections: vec![Section::filled(0, default_biome); n],
        global_block_bits: template.global_block_bits,
        global_biome_bits: template.global_biome_bits,
        has_skylight,
        sky_light: vec![LightLayer::Uniform(if has_skylight { 15 } else { 0 }); n],
        block_light: vec![LightLayer::Uniform(0); n],
        block_entities: std::collections::BTreeMap::new(),
        fluid_posts: Vec::new(),
        block_ticks: Vec::new(),
        saved_ticks: Vec::new(),
        saved_fluids: Vec::new(),
        entities: Vec::new(),
        skip_initial_mobs: false,
        marks: Default::default(),
        surface: Default::default(),
    };
    // Свет из файла только у чанков, сохранённых со светом (`isLightOn`).
    let mut lit = root.get("isLightOn").and_then(Tag::as_i64) == Some(1);
    let layer = |sec: &Compound, key: &str| {
        let b = sec.get(key)?.as_byte_array()?;
        LightLayer::from_i8(b)
    };
    let sections = root
        .get("sections")
        .and_then(Tag::as_list)
        .ok_or("chunk without sections")?;
    let int = |key: &str| root.get(key).and_then(Tag::as_i64).unwrap_or(0) as i32;
    if int("DataVersion") < BLOCK_BIOMES {
        let at = [int("xPos"), int("zPos")];
        let biomes = old_biomes(sections, f, n, at, names, default_biome);
        for (section, biome) in c.sections.iter_mut().zip(biomes) {
            section.biome = biome;
        }
    } else {
        for sec in sections.iter().filter_map(Tag::as_compound) {
            let y = sec.get("Y").and_then(Tag::as_i64).unwrap_or(0) as i32;
            if let Some(section) = c.sections.get_mut((y - f.min_section) as usize) {
                let (ids, data) = biome_parts(sec, names, default_biome);
                let first = ids[0];
                section.biome = Biomes::from_parts(ids, data).unwrap_or(Biomes::Single(first));
            }
        }
    }
    for sec in sections.iter().filter_map(Tag::as_compound) {
        let y = sec
            .get("Y")
            .and_then(Tag::as_i64)
            .ok_or("section without Y")? as i32;
        let si = (y - f.min_section) as usize;
        let Some(slot) = c.sections.get_mut(si) else {
            continue; // секции света над/под миром
        };
        if let Some(l) = layer(sec, "BlockLight") {
            c.block_light[si] = l;
        }
        if c.has_skylight {
            match layer(sec, "SkyLight") {
                Some(l) => c.sky_light[si] = l,
                None => lit = false,
            }
        }
        let biome = std::mem::replace(&mut slot.biome, Biomes::Single(default_biome));
        let Some(states) = sec.get("block_states").and_then(Tag::as_compound) else {
            *slot = Section::with_biomes(0, biome);
            continue;
        };
        let palette: Vec<u32> = states
            .get("palette")
            .and_then(Tag::as_list)
            .ok_or("block_states without palette")?
            .iter()
            .map(|e| -> Option<u32> {
                // 26.3: без свойств — просто строка `"minecraft:stone"`,
                // со свойствами — `{"id": "…", "properties": {…}}`
                // (старый `Name`/`Properties` тоже читаем).
                let (name, props): (&str, Vec<(String, String)>) = match e {
                    Tag::String(s) => (s.as_str(), Vec::new()),
                    Tag::Compound(c) => {
                        let name = c
                            .get("")
                            .and_then(Tag::as_str)
                            .or_else(|| c.get("id").and_then(Tag::as_str))
                            .or_else(|| c.get("Name").and_then(Tag::as_str))?;
                        let props = c
                            .get("properties")
                            .or_else(|| c.get("Properties"))
                            .and_then(Tag::as_compound)
                            .map(|p| {
                                p.iter()
                                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                                    .collect()
                            })
                            .unwrap_or_default();
                        (name, props)
                    }
                    _ => return None,
                };
                match names.block_id(name, &props) {
                    Some(id) => Some(id),
                    // В файле нет свойств, а у блока они есть (`deepslate`):
                    // берём состояние по умолчанию, иначе блок станет воздухом.
                    None if props.is_empty() => names.block_default(name),
                    None => None,
                }
            })
            .map(|id| id.unwrap_or(0))
            .collect();

        *slot = match (
            palette.as_slice(),
            states.get("data").and_then(Tag::as_long_array),
        ) {
            ([], _) => Section::with_biomes(0, biome),
            ([one], _) | ([one, ..], None) => Section::with_biomes(*one, biome),
            (_, Some(data)) => {
                let bits = bits_for(palette.len()).max(4);
                let mut s = Section::from_states(0, |i| {
                    let id = unpack_at(data, bits, i) as usize;
                    palette.get(id).copied().unwrap_or(0)
                });
                s.biome = biome;
                s
            }
        };
    }
    c.block_entities.clear();
    for be in root
        .get("block_entities")
        .and_then(Tag::as_list)
        .unwrap_or(&[])
        .iter()
        .filter_map(Tag::as_compound)
    {
        let int = |k: &str| be.get(k).and_then(Tag::as_i64).map(|v| v as i32);
        let (Some(id), Some(x), Some(y), Some(z)) = (
            be.get("id").and_then(Tag::as_str),
            int("x"),
            int("y"),
            int("z"),
        ) else {
            continue;
        };
        let mut nbt = be.clone();
        for k in ["id", "x", "y", "z", "keepPacked"] {
            nbt.remove(k);
        }
        c.block_entities.insert(
            [x, y, z],
            crate::BlockEntity {
                id: id.to_owned(),
                nbt,
            },
        );
    }
    let ticks = |key: &str| -> Vec<([i32; 3], u64, i8)> {
        let list = root.get(key).and_then(Tag::as_list).unwrap_or(&[]);
        list.iter()
            .filter_map(Tag::as_compound)
            .filter_map(|tick| {
                let int = |k: &str| tick.get(k).and_then(Tag::as_i64).map(|v| v as i32);
                Some((
                    [int("x")?, int("y")?, int("z")?],
                    int("t").unwrap_or(0).max(0) as u64,
                    int("p").unwrap_or(0).clamp(-3, 3) as i8,
                ))
            })
            .collect()
    };
    c.saved_ticks = ticks("block_ticks");
    c.saved_fluids = ticks("fluid_ticks");
    Ok((c, lit))
}

const SECTOR: usize = 4096;
/// Больше секторов на чанк заголовок не опишет: такой чанк уходит в `.mcc`.
const MAX_SECTORS: usize = 255;

/// Сколько потоков отдать сжатию: чанки независимы, но на маленьком
/// автосейве лишние потоки дороже работы.
fn pack_threads(chunks: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |p| p.get());
    cores.min(chunks.max(1)).min(8)
}

/// NBT + сжатие для списка чанков; порядок сохраняется.
///
/// На одном чанке потоки не заводятся: накладные расходы на пробуждение
/// больше самой работы, а автосейв изредка пишет пару блоков.
pub fn compress_chunks(list: &[(usize, &Compound)], codec: Codec) -> Vec<(usize, Vec<u8>)> {
    if list.is_empty() {
        return Vec::new();
    }

    // zlib 6, как у ванили: файл на треть меньше, чем на быстром уровне, а
    // сжатие идёт в потоках сохранения, не в тике.
    let encode = |part: &[(usize, &Compound)]| {
        let mut encoder = PayloadEncoder::new(codec);
        let mut scratch = Vec::new();
        part.iter()
            .map(|(i, nbt)| (*i, encoder.encode_root(nbt, &mut scratch)))
            .collect()
    };
    let threads = pack_threads(list.len());
    if threads <= 1 {
        return encode(list);
    }
    // Пакеты по `threads`, результат собирается в исходном порядке: индекс
    // чанка в регионе важен, и перемешивание сломало бы файл.
    let batch = list.len().div_ceil(threads);
    let parts: Vec<Vec<(usize, Vec<u8>)>> = std::thread::scope(|scope| {
        let mut joins = Vec::with_capacity(threads);
        for part in list.chunks(batch) {
            joins.push(scope.spawn(move || encode(part)));
        }
        joins
            .into_iter()
            .map(|j| j.join().expect("chunk compression"))
            .collect()
    });
    parts.into_iter().flatten().collect()
}

/// Распаковка и разбор чанков региона по потокам; порядок входного списка
/// сохраняется.
///
/// Работа на чанк независима (свой zlib-поток, свой NBT), поэтому она
/// раскладывается по потокам так же, как сжатие при записи. Ошибки
/// возвращаются как есть — их соберёт вызывающий и назовёт первый.
fn decompress_parallel<T, E>(
    slices: Vec<(usize, std::ops::Range<usize>)>,
    decode: impl Fn((usize, std::ops::Range<usize>)) -> Result<T, E> + Sync,
) -> Vec<(usize, Result<T, E>)>
where
    T: Send,
    E: Send,
{
    // Потолок ниже, чем у сжатия: загрузку региона зовут из пула генерации,
    // где потоков уже почти столько же, сколько ядер. Вложенный `scope` на
    // восемь потоков там только отнимал бы ядра у тика.
    let threads = pack_threads(slices.len()).min(4);
    if threads <= 1 {
        return slices.into_iter().map(|s| (s.0, decode(s))).collect();
    }
    let batch = slices.len().div_ceil(threads);
    let parts: Vec<Vec<(usize, Result<T, E>)>> = std::thread::scope(|scope| {
        let mut joins = Vec::with_capacity(threads);
        for part in slices.chunks(batch) {
            let decode = &decode;
            joins.push(scope.spawn(move || {
                part.iter()
                    .map(|s| (s.0, decode((s.0, s.1.clone()))))
                    .collect()
            }));
        }
        joins
            .into_iter()
            .map(|j| j.join().expect("chunk decompression"))
            .collect()
    });
    parts.into_iter().flatten().collect()
}

/// Сжатие пачки чанков без записи в файл — для бенчмарка и профиля.
pub fn compress_for_bench(chunks: &[Compound]) -> usize {
    let list: Vec<(usize, &Compound)> = chunks.iter().enumerate().collect();
    compress_chunks(&list, Codec::Deflate)
        .iter()
        .map(|(_, v)| v.len())
        .sum()
}

/// То же в одном потоке: с ним сравнивается параллельный вариант.
pub fn compress_for_bench_sequential(chunks: &[Compound]) -> usize {
    let mut encoder = PayloadEncoder::new(Codec::Deflate);
    let mut scratch = Vec::new();
    chunks
        .iter()
        .map(|nbt| encoder.encode_root(nbt, &mut scratch).len())
        .sum()
}

/// Чанк с координатами и его NBT-корнем.
pub type StoredChunk = ((i32, i32), Compound);

/// Почему запись по месту не удалась.
enum InPlace {
    /// Нет файла или payload не влез в свои сектора — нужна пересборка.
    NeedRebuild,
    /// Настоящая ошибка ввода-вывода.
    Failed(String),
}

/// Каталог `region/` одного измерения.
pub struct RegionStore {
    dir: PathBuf,
    codec: Codec,
}

fn region_index((x, z): (i32, i32)) -> usize {
    ((x & 31) + (z & 31) * 32) as usize
}

/// Координаты чанка по региону и индексу в нём.
fn index_pos((rx, rz): (i32, i32), i: usize) -> (i32, i32) {
    (rx * 32 + (i % 32) as i32, rz * 32 + (i / 32) as i32)
}

/// Сектор и число секторов чанка `i` из заголовка.
fn location(header: &[u8], i: usize) -> (usize, usize) {
    let loc = u32::from_be_bytes(header[i * 4..i * 4 + 4].try_into().unwrap());
    ((loc >> 8) as usize, (loc & 0xff) as usize)
}

/// Занятые сектора файла региона (`RegionBitmap`): два сектора заголовка
/// заняты всегда.
struct SectorMap(Vec<bool>);

impl Default for SectorMap {
    fn default() -> Self {
        Self(vec![true, true])
    }
}

impl SectorMap {
    fn mark(&mut self, from: usize, count: usize, used: bool) {
        if self.0.len() < from + count {
            self.0.resize(from + count, false);
        }
        self.0[from..from + count].fill(used);
    }

    /// Свободных секторов подряд с `from` (за концом файла не считаются).
    fn free_run(&self, from: usize) -> usize {
        self.0
            .get(from..)
            .map_or(0, |rest| rest.iter().take_while(|u| !**u).count())
    }

    /// Место для `need` секторов чанка, который сейчас лежит в
    /// `offset..offset + count` (`offset` 0 — нигде): первая дыра внутри
    /// файла; нет — рост на старом месте за счёт свободных секторов за ним;
    /// нет и этого — конец файла, захватывая свободный хвост.
    fn allocate(&mut self, need: usize, offset: usize, count: usize) -> usize {
        let mut run = 0;
        let mut at = None;
        for (i, used) in self.0.iter().enumerate().skip(2) {
            if *used {
                run = 0;
                continue;
            }
            run += 1;
            if run == need {
                at = Some(i + 1 - need);
                break;
            }
        }
        let at = at.unwrap_or_else(|| {
            if offset != 0 && count + self.free_run(offset + count) >= need {
                offset
            } else {
                self.0.len() - run
            }
        });
        self.mark(at, need, true);
        at
    }
}

/// Файл региона и срезы payload'ов чанков в нём.
type RegionPayloads = (Vec<u8>, Vec<(usize, std::ops::Range<usize>)>);

impl RegionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            codec: Codec::default(),
        }
    }

    /// Сжатие новых записей (`region-file-compression`). Читаются все виды.
    pub fn with_codec(mut self, codec: Codec) -> Self {
        self.codec = codec;
        self
    }

    fn path(&self, rx: i32, rz: i32) -> PathBuf {
        self.dir.join(format!("r.{rx}.{rz}.mca"))
    }

    /// Внешний файл чанка, не влезшего в 255 секторов (`RegionFile.getExternalChunkPath`).
    fn external_path(&self, (x, z): (i32, i32)) -> PathBuf {
        self.dir.join(format!("c.{x}.{z}.mcc"))
    }

    /// Чанк больше 255 секторов: данные — в `c.X.Z.mcc`, в регионе остаётся
    /// байт вида с флагом 128, как у ванили.
    fn externalize(&self, pos: (i32, i32), payload: &mut Vec<u8>) -> Result<(), String> {
        if (4 + payload.len()).div_ceil(SECTOR) <= MAX_SECTORS {
            return Ok(());
        }
        let path = self.external_path(pos);
        let tmp = path.with_extension("mcc.tmp");
        std::fs::write(&tmp, &payload[1..]).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("rename {}: {e}", tmp.display()))?;
        *payload = vec![payload[0] | EXTERNAL];
        Ok(())
    }

    /// Чанк, бывший во внешнем файле, снова влез в регион: файл больше не нужен.
    fn drop_external(&self, pos: (i32, i32), old_kind: u8, payload: &[u8]) {
        if old_kind & EXTERNAL != 0 && payload.first().is_some_and(|k| k & EXTERNAL == 0) {
            let _ = std::fs::remove_file(self.external_path(pos));
        }
    }

    /// Сжатые данные чанков региона по индексу (0..1024), каждый — своей копией.
    ///
    /// Для пересборки файла: там payload'ы смешиваются с новыми и живут дольше
    /// одного прохода. Горячий путь чтения — [`Self::read_region_slices`].
    fn read_region(path: &Path) -> Result<BTreeMap<usize, Vec<u8>>, String> {
        let (bytes, slices) = Self::read_region_slices(path)?;
        Ok(slices
            .into_iter()
            .map(|(i, r)| (i, bytes[r].to_vec()))
            .collect())
    }

    /// Сжатые payload'ы чанков региона: общий буфер файла и срезы в нём.
    ///
    /// Раньше каждый чанк копировался в свой `Vec` — на регион 32×32 это сотни
    /// килобайт лишних копий и столько же аллокаций, хотя распаковка читает
    /// payload один раз и сразу выбрасывает.
    fn read_region_slices(path: &Path) -> Result<RegionPayloads, String> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Vec::new(), Vec::new()));
            }
            Err(e) => return Err(format!("read {}: {e}", path.display())),
        };
        let mut out = Vec::new();
        if bytes.len() < 2 * SECTOR {
            return Err(format!("{}: truncated region header", path.display()));
        }
        for i in 0..1024 {
            let loc = u32::from_be_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
            let (offset, count) = ((loc >> 8) as usize * SECTOR, (loc & 0xff) as usize);
            if offset == 0 && count == 0 {
                continue;
            }
            if offset < 2 * SECTOR || count == 0 || offset + 5 > bytes.len() {
                return Err(format!("{}: invalid chunk {i} location", path.display()));
            }
            let len = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
            let start = offset + 4;
            let end = start + len;
            if end > bytes.len() {
                return Err(format!("{}: truncated chunk {i}", path.display()));
            }
            out.push((i, start..end));
        }
        Ok((bytes, out))
    }

    /// Записывает чанки (NBT-корни), сохраняя остальные чанки их регионов.
    ///
    /// Изменённые чанки пишутся **по своим секторам** в существующий файл:
    /// раньше один изменённый блок читал весь регион, собирал его заново в
    /// новый буфер и переписывал целиком — три полные копии региона на
    /// автосейв. Пересборка файла нужна лишь когда payload не влезает в
    /// выделенные ему сектора.
    pub fn save(&self, chunks: &[StoredChunk]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("create {}: {e}", self.dir.display()))?;
        let mut by_region: BTreeMap<(i32, i32), Vec<(usize, &Compound)>> = BTreeMap::new();
        for (pos, nbt) in chunks {
            by_region
                .entry((pos.0 >> 5, pos.1 >> 5))
                .or_default()
                .push((region_index(*pos), nbt));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as u32);
        let mut touched: Vec<PathBuf> = Vec::new();
        for ((rx, rz), list) in by_region {
            let path = self.path(rx, rz);
            // NBT + zlib по чанкам независимы: раскладываем их по потокам,
            // а файл пишем по-прежнему последовательно. Автосейв — самое
            // дорогое после тика, и на одном потоке он занимал одно ядро
            // впустую.
            let mut fresh: Vec<(usize, Vec<u8>)> = compress_chunks(&list, self.codec);
            for (i, payload) in &mut fresh {
                self.externalize(index_pos((rx, rz), *i), payload)?;
            }
            match self.write_in_place(&path, (rx, rz), &fresh, now) {
                Ok(()) => {}
                // Файла ещё нет — собрать его целиком.
                Err(InPlace::NeedRebuild) => self.rebuild_region(&path, (rx, rz), &fresh, now)?,
                Err(InPlace::Failed(e)) => return Err(e),
            }
            touched.push(path);
        }
        // Один `fsync` на всю пачку: регионы пишутся в общий проход.
        for path in touched {
            let file = std::fs::File::options()
                .write(true)
                .open(&path)
                .map_err(|e| format!("open {}: {e}", path.display()))?;
            file.sync_all()
                .map_err(|e| format!("sync {}: {e}", path.display()))?;
        }
        Ok(())
    }

    /// Пишет изменённые чанки в файл региона: на своё место, если влезают,
    /// иначе в первый свободный промежуток секторов (`RegionBitmap` ванили)
    /// и только потом в конец файла. Сектора, которые чанк покинул или
    /// перестал занимать, достаются следующим записям — файл не растёт от
    /// каждой правки. `Err(NeedRebuild)` — файла ещё нет.
    fn write_in_place(
        &self,
        path: &Path,
        region: (i32, i32),
        fresh: &[(usize, Vec<u8>)],
        now: u32,
    ) -> Result<(), InPlace> {
        let mut file = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(InPlace::NeedRebuild),
            Err(e) => return Err(InPlace::Failed(format!("open {}: {e}", path.display()))),
        };
        let fail = |what: &str, e: std::io::Error| {
            InPlace::Failed(format!("{what} {}: {e}", path.display()))
        };
        let len = file.metadata().map_err(|e| fail("stat", e))?.len();
        if len < 2 * SECTOR as u64 {
            return Err(InPlace::NeedRebuild);
        }
        let mut header = [0u8; 2 * SECTOR];
        file.read_exact(&mut header).map_err(|e| fail("read", e))?;
        let mut used = SectorMap::default();
        // Хвост файла за последним чанком тоже свободен, и он в карте.
        used.mark(2, (len as usize).div_ceil(SECTOR) - 2, false);
        for i in 0..1024 {
            let (offset, count) = location(&header, i);
            if offset != 0 {
                used.mark(offset, count, true);
            }
        }
        let mut buf = Vec::new();
        for (i, payload) in fresh {
            let need = (4 + payload.len()).div_ceil(SECTOR);
            let (offset, count) = location(&header, *i);
            // Внешний чанк занимает ровно сектор: его вид — в первом байте.
            if offset != 0 && count == 1 {
                let mut kind = [0u8; 1];
                file.seek(SeekFrom::Start((offset * SECTOR + 4) as u64))
                    .and_then(|_| file.read_exact(&mut kind))
                    .map_err(|e| fail("read", e))?;
                self.drop_external(index_pos(region, *i), kind[0], payload);
            }
            let at = if offset != 0 && need <= count {
                // Влезает на старое место; лишний хвост освобождается.
                used.mark(offset + need, count - need, false);
                offset
            } else {
                // Новое место ищется при ещё занятом старом: до записи
                // заголовка прежняя копия чанка остаётся целой.
                used.allocate(need, offset, count)
            };
            buf.clear();
            buf.reserve(need * SECTOR);
            buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            buf.extend_from_slice(payload);
            buf.resize(need * SECTOR, 0);
            file.seek(SeekFrom::Start((at * SECTOR) as u64))
                .and_then(|_| file.write_all(&buf))
                .map_err(|e| fail("write", e))?;
            let loc = (at as u32) << 8 | need as u32;
            header[i * 4..i * 4 + 4].copy_from_slice(&loc.to_be_bytes());
            file.seek(SeekFrom::Start(*i as u64 * 4))
                .and_then(|_| file.write_all(&loc.to_be_bytes()))
                .map_err(|e| fail("header", e))?;
            file.seek(SeekFrom::Start(SECTOR as u64 + *i as u64 * 4))
                .and_then(|_| file.write_all(&now.to_be_bytes()))
                .map_err(|e| fail("timestamp", e))?;
            if offset != 0 && at != offset {
                used.mark(offset, count, false);
            }
        }
        Ok(())
    }

    /// Собирает регион целиком — для нового файла. Файл пишется во временный
    /// и атомарно заменяет старый.
    fn rebuild_region(
        &self,
        path: &Path,
        region_pos: (i32, i32),
        fresh: &[(usize, Vec<u8>)],
        now: u32,
    ) -> Result<(), String> {
        let mut region = Self::read_region(path)?;
        for (i, payload) in fresh {
            if let Some(old) = region.insert(*i, payload.clone()) {
                let kind = old.first().copied().unwrap_or(0);
                self.drop_external(index_pos(region_pos, *i), kind, payload);
            }
        }
        let mut file = vec![0u8; 2 * SECTOR];
        for (i, payload) in &region {
            let sectors = (4 + payload.len()).div_ceil(SECTOR);
            let offset = file.len() / SECTOR;
            file[i * 4..i * 4 + 4]
                .copy_from_slice(&(((offset as u32) << 8) | sectors as u32).to_be_bytes());
            file[SECTOR + i * 4..SECTOR + i * 4 + 4].copy_from_slice(&now.to_be_bytes());
            file.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            file.extend_from_slice(payload);
            file.resize(file.len().div_ceil(SECTOR) * SECTOR, 0);
        }
        let tmp = path.with_extension("mca.tmp");
        std::fs::write(&tmp, &file).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        std::fs::File::options()
            .write(true)
            .open(&tmp)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", tmp.display()))?;
        Ok(())
    }

    /// Чанки региона, записанные в файл, битами `x + z * 32`.
    pub fn saved_chunks(&self, rx: i32, rz: i32) -> Result<[u64; 16], String> {
        let mut bits = [0; 16];
        let path = self.path(rx, rz);
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(bits),
            Err(e) => return Err(format!("open {}: {e}", path.display())),
        };
        let mut header = [0u8; SECTOR];
        file.read_exact(&mut header)
            .map_err(|e| format!("{}: region header: {e}", path.display()))?;
        for i in 0..1024 {
            if location(&header, i) != (0, 0) {
                bits[i / 64] |= 1 << (i % 64);
            }
        }
        Ok(bits)
    }

    /// Один чанк как NBT-корень; `None` — в файле его нет.
    pub fn load_chunk(&self, pos: (i32, i32)) -> Result<Option<Compound>, String> {
        let region = (pos.0 >> 5, pos.1 >> 5);
        let i = region_index(pos);
        let path = self.path(region.0, region.1);
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("open {}: {e}", path.display())),
        };
        let fail = |e: std::io::Error| format!("{}: chunk {pos:?}: {e}", path.display());
        let mut four = [0u8; 4];
        file.seek(SeekFrom::Start(i as u64 * 4))
            .and_then(|_| file.read_exact(&mut four))
            .map_err(fail)?;
        let (offset, count) = location(&four, 0);
        if (offset, count) == (0, 0) {
            return Ok(None);
        }
        file.seek(SeekFrom::Start((offset * SECTOR) as u64))
            .and_then(|_| file.read_exact(&mut four))
            .map_err(fail)?;
        let len = u32::from_be_bytes(four) as usize;
        if offset < 2 || len + 4 > count * SECTOR {
            return Err(format!(
                "{}: invalid chunk {pos:?} location",
                path.display()
            ));
        }
        let mut payload = vec![0u8; len];
        file.read_exact(&mut payload).map_err(fail)?;
        let raw = self
            .unpack(region, i, &payload)
            .map_err(|e| format!("{}: chunk {pos:?}: {e}", path.display()))?;
        nbt::read_root(&raw)
            .map(Some)
            .map_err(|e| format!("{}: chunk {pos:?}: {e}", path.display()))
    }

    /// Чанки региона из `among`, в чьём NBT встречаются байты `needle`.
    pub fn chunks_with(
        &self,
        region: (i32, i32),
        among: &[u64; 16],
        needle: &[u8],
    ) -> Result<Vec<(i32, i32)>, String> {
        let (bytes, mut slices) = Self::read_region_slices(&self.path(region.0, region.1))?;
        slices.retain(|(i, _)| among[i / 64] >> (i % 64) & 1 != 0);
        let found = decompress_parallel(slices, |(i, range): (usize, std::ops::Range<usize>)| {
            self.unpack(region, i, &bytes[range])
                .map(|raw| raw.windows(needle.len()).any(|w| w == needle))
        });
        let mut out = Vec::new();
        for (i, hit) in found {
            if hit? {
                out.push(index_pos(region, i));
            }
        }
        Ok(out)
    }

    /// Распаковывает payload чанка; большой чанк лежит в своём файле.
    fn unpack(&self, region: (i32, i32), i: usize, payload: &[u8]) -> Result<Vec<u8>, String> {
        let (&kind, data) = payload.split_first().ok_or("empty chunk")?;
        if kind & EXTERNAL == 0 {
            return region_codec::decode(kind, data);
        }
        let ext = self.external_path(index_pos(region, i));
        let data = std::fs::read(&ext).map_err(|e| format!("read {}: {e}", ext.display()))?;
        region_codec::decode(kind & !EXTERNAL, &data)
    }

    /// Все чанки одного региона как NBT-корни (нет файла — пусто).
    ///
    /// Чанки распаковываются и разбираются параллельно: zlib и NBT по чанкам
    /// независимы, а порядок восстанавливается по позиции. Раньше регион
    /// читался строго по одному чанку в одном потоке, и вход игрока в
    /// исследованный мир ждал весь регион.
    pub fn load_region(&self, rx: i32, rz: i32) -> Result<Vec<StoredChunk>, String> {
        self.load_region_where(rx, rz, |_| true)
    }

    /// Чанки региона, чей распакованный NBT прошёл `keep`. Остальные не
    /// разбираются: дерево тегов чанка в десятки раз больше его байтов.
    pub fn load_region_where(
        &self,
        rx: i32,
        rz: i32,
        keep: impl Fn(&[u8]) -> bool + Sync,
    ) -> Result<Vec<StoredChunk>, String> {
        let path = self.path(rx, rz);
        let (bytes, slices) = Self::read_region_slices(&path)?;
        if slices.is_empty() {
            return Ok(Vec::new());
        }
        let name = path.display().to_string();
        let decode = |(i, range): (usize, std::ops::Range<usize>)| {
            let raw = self
                .unpack((rx, rz), i, &bytes[range])
                .map_err(|e| format!("{name}: chunk {i}: {e}"))?;
            if !keep(&raw) {
                return Ok(None);
            }
            nbt::read_root(&raw)
                .map(Some)
                .map_err(|e| format!("{name}: {e}"))
        };
        let parsed = decompress_parallel(slices, decode);
        let mut out = Vec::with_capacity(parsed.len());
        for (i, root) in parsed {
            let Some(root) = root? else { continue };
            let pos = (rx * 32 + (i % 32) as i32, rz * 32 + (i / 32) as i32);
            out.push((pos, root));
        }
        Ok(out)
    }

    /// Размер и время записи файла региона: по ним видно, менялся ли он.
    pub fn region_stamp(&self, rx: i32, rz: i32) -> Option<(u64, u64)> {
        let meta = std::fs::metadata(self.path(rx, rz)).ok()?;
        let at = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        Some((meta.len(), at.as_millis() as u64))
    }

    /// Координаты существующих регионов.
    pub fn regions(&self) -> Result<Vec<(i32, i32)>, String> {
        let rd = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("read {}: {e}", self.dir.display())),
        };
        Ok(rd
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let (a, b) = name
                    .strip_prefix("r.")?
                    .strip_suffix(".mca")?
                    .split_once('.')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            })
            .collect())
    }

    /// Все чанки всех регионов как NBT-корни.
    pub fn load_all(&self) -> Result<Vec<StoredChunk>, String> {
        let mut out = Vec::new();
        for (rx, rz) in self.regions()? {
            out.extend(self.load_region(rx, rz)?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0 = air, 1 = stone, 2/3 = grass_block snowy=false/true; биом 0 = plains.
    struct Test;
    impl Names for Test {
        fn block_name(&self, id: u32) -> Option<(&str, &[(&str, &str)])> {
            Some(match id {
                0 => ("minecraft:air", &[][..]),
                1 => ("minecraft:stone", &[][..]),
                2 => ("minecraft:grass_block", &[("snowy", "false")][..]),
                3 => ("minecraft:grass_block", &[("snowy", "true")][..]),
                _ => return None,
            })
        }
        fn block_id(&self, name: &str, props: &[(String, String)]) -> Option<u32> {
            let props: Vec<(&str, &str)> = props.iter().map(|(k, v)| (&**k, &**v)).collect();
            (0..4).find(|&id| self.block_name(id) == Some((name, &props[..])))
        }
        fn block_default(&self, name: &str) -> Option<u32> {
            self.block_id(name, &[])
        }
        fn biome_name(&self, id: u32) -> Option<&str> {
            match id {
                0 => Some("minecraft:plains"),
                1 | 3 => Some("minecraft:desert"),
                2 => Some("minecraft:forest"),
                _ => None,
            }
        }
        fn biome_id(&self, name: &str) -> Option<u32> {
            match name {
                "minecraft:plains" => Some(0),
                "minecraft:desert" => Some(1),
                "minecraft:forest" => Some(2),
                _ => None,
            }
        }
    }

    const F: Format = Format {
        data_version: chunkwake_protocol::DATA_VERSION,
        min_section: -4,
    };

    fn sample() -> ChunkColumn {
        let mut c = ChunkColumn::flat(&[(1, 1), (2, 2)], 24, 0, 2, 0, true);
        c.set_block(5, 3, 7, 3);
        c.set_block(0, 300, 15, 1);
        c
    }

    #[test]
    fn chunk_roundtrip() {
        let c = sample();
        let nbt = chunk_to_nbt(&c, (3, -2), F, &Test).unwrap();
        assert_eq!(nbt["yPos"], Tag::Int(-4));
        let (back, lit) = chunk_from_nbt(&nbt, &c, F, &Test).unwrap();
        assert_eq!(back.sections, c.sections);
        assert!(lit);
        assert_eq!(back.sky_light, c.sky_light);
        assert_eq!(back.block_light, c.block_light);
    }

    #[test]
    fn saved_block_ticks_roundtrip() {
        let mut c = sample();
        c.saved_ticks.push(([5, -61, 7], 2, -1));
        c.saved_fluids.push(([6, -61, 7], 5, 0));
        let nbt = chunk_to_nbt(&c, (0, 0), F, &Test).unwrap();
        let ticks = nbt["block_ticks"].as_list().unwrap();
        assert_eq!(ticks.len(), 1);
        let tick = ticks[0].as_compound().unwrap();
        assert_eq!(tick["i"], Tag::String("minecraft:grass_block".into()));
        assert_eq!(tick["x"], Tag::Int(5));
        assert_eq!(tick["y"], Tag::Int(-61));
        assert_eq!(tick["t"], Tag::Int(2));
        let (back, _) = chunk_from_nbt(&nbt, &c, F, &Test).unwrap();
        assert_eq!(back.saved_ticks, vec![([5, -61, 7], 2, -1)]);
        assert_eq!(back.saved_fluids, vec![([6, -61, 7], 5, 0)]);
    }

    #[test]
    fn mixed_biomes_roundtrip_through_anvil() {
        let mut c = ChunkColumn::flat(&[], 1, 1, 2, 0, true);
        let mut cells = vec![1u32; 4096];
        cells[3] = 2;
        c.sections[0].biome = Biomes::from_cells(&cells);
        let nbt = chunk_to_nbt(&c, (0, 0), F, &Test).unwrap();
        let sec = nbt["sections"].as_list().unwrap()[0].as_compound().unwrap();
        let biomes = sec["biomes"].as_compound().unwrap();
        assert_eq!(biomes["palette"].as_list().unwrap().len(), 2);
        assert!(biomes.get("data").is_some(), "palette of 2 needs data");
        let (back, _) = chunk_from_nbt(&nbt, &c, F, &Test).unwrap();
        assert_eq!(back.sections[0].biome, c.sections[0].biome);
        assert_eq!(back.sections[0].biome_at(3, 0, 0), 2);
        assert_eq!(back.sections[0].biome_at(0, 0, 0), 1);
    }

    /// Чанк 26.3: 64 клетки на секцию раскладываются по блокам с «дрожанием».
    #[test]
    fn old_chunk_biomes_are_spread_over_blocks() {
        let c = ChunkColumn::flat(&[], 2, 1, 2, 0, true);
        let mut nbt = chunk_to_nbt(&c, (4, -9), F, &Test).unwrap();
        nbt.insert("DataVersion".into(), Tag::Int(5023));
        let Some(Tag::List(sections)) = nbt.get_mut("sections") else {
            panic!("sections");
        };
        let Tag::Compound(second) = &mut sections[1] else {
            panic!("section");
        };
        // Западная половина (qx 0 и 1) — лес, восточная — пустыня.
        second.insert(
            "biomes".into(),
            Tag::Compound(Compound::from([
                (
                    "palette".into(),
                    Tag::List(vec![string("minecraft:forest"), string("minecraft:desert")]),
                ),
                (
                    "data".into(),
                    Tag::LongArray(vec![0xCCCC_CCCC_CCCC_CCCCu64 as i64]),
                ),
            ])),
        );
        let (back, _) = chunk_from_nbt(&nbt, &c, F, &Test).unwrap();
        let mut edge = 0;
        for z in 0..16 {
            assert_eq!(back.sections[1].biome_at(0, 9, z), 2);
            assert_eq!(back.sections[1].biome_at(15, 9, z), 1);
            edge += (0..16)
                .filter(|&x| back.sections[1].biome_at(x, 9, z) == 2)
                .count();
        }
        assert!((96..160).contains(&edge), "граница около x = 8: {edge}");
        assert_ne!(edge % 16, 0, "граница должна дрожать");
        assert!(is_full(&nbt));
        nbt.insert("status".into(), string("minecraft:noise_biomes"));
        assert!(!is_full(&nbt));
    }

    #[test]
    fn saved_biome_palette_merges_ids_with_the_same_name() {
        let mut c = ChunkColumn::flat(&[], 1, 0, 2, 0, true);
        let mut cells = [1; 4096];
        cells[..3].copy_from_slice(&[3, 2, 1]);
        c.sections[0].biome = Biomes::from_cells(&cells);

        let nbt = chunk_to_nbt(&c, (0, 0), F, &Test).unwrap();
        let section = nbt["sections"].as_list().unwrap()[0].as_compound().unwrap();
        let biomes = section["biomes"].as_compound().unwrap();
        assert_eq!(
            biomes["palette"],
            Tag::List(vec![string("minecraft:desert"), string("minecraft:forest")])
        );
        let mut data = vec![0; 64];
        data[0] = 0b10;
        assert_eq!(biomes["data"], Tag::LongArray(data));
    }

    /// Чанк в NBT обязан нести `Heightmaps`: без раздела BlueMap не рисует
    /// чанк вообще. Проверяем и сам раздел, и что высоты настоящие.
    #[test]
    fn saved_chunk_has_heightmaps() {
        let mut c = ChunkColumn::flat(&[(1, 3)], 2, 0, 2, 0, true);
        // Трава на y=3 в колонке (5,7) — она и должна стать высотой 4.
        c.set_block(5, 3, 7, 2);
        let nbt = chunk_to_nbt(&c, (0, 0), F, &Test).unwrap();
        let maps = nbt["Heightmaps"].as_compound().expect("Heightmaps");
        let bits = bits_for(c.height() + 1);
        let per_long = 64 / bits as usize;
        let expected = 256usize.div_ceil(per_long);
        for kind in [
            "WORLD_SURFACE",
            "OCEAN_FLOOR",
            "MOTION_BLOCKING",
            "MOTION_BLOCKING_NO_LEAVES",
        ] {
            let array = maps[kind]
                .as_long_array()
                .unwrap_or_else(|| panic!("{kind} отсутствует или не long[]"));
            assert_eq!(
                array.len(),
                expected,
                "{kind}: 256 высот по {bits} бит — {expected} long"
            );
        }
        let surface = maps["WORLD_SURFACE"].as_long_array().unwrap();
        assert_eq!(
            unpack_at(surface, bits, 7 * 16 + 5),
            4,
            "трава на y=3 — высота 4"
        );
        // `flat` заливает камень по всему чанку, поэтому у соседа высота 3 —
        // на единицу ниже травы, и карта это различие сохраняет.
        assert_eq!(
            unpack_at(surface, bits, 0),
            3,
            "камень без травы — высота 3"
        );
    }

    #[test]
    fn reused_slot_palette_is_first_seen() {
        let mut c = ChunkColumn::flat(&[], 1, 0, 2, 0, true);
        c.set_block(0, 0, 0, 1);
        c.set_block(1, 0, 0, 2);
        c.set_block(0, 0, 0, 3);
        c.set_block(2, 0, 0, 1);
        let nbt = chunk_to_nbt(&c, (0, 0), F, &Test).unwrap();
        let sec = nbt["sections"].as_list().unwrap()[0].as_compound().unwrap();
        let states = sec["block_states"].as_compound().unwrap();
        let ids: Vec<u32> = states["palette"]
            .as_list()
            .unwrap()
            .iter()
            .map(|e| {
                let e = e.as_compound().unwrap();
                // 26.3: имя без свойств лежит под пустым ключом.
                let name = e
                    .get("")
                    .and_then(Tag::as_str)
                    .or_else(|| e.get("id").and_then(Tag::as_str))
                    .unwrap();
                let props: Vec<(String, String)> = e
                    .get("properties")
                    .and_then(Tag::as_compound)
                    .map(|p| {
                        p.iter()
                            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
                            .collect()
                    })
                    .unwrap_or_default();
                Test.block_id(name, &props).unwrap()
            })
            .collect();
        assert_eq!(ids, [3, 2, 1, 0]);
        let (back, _) = chunk_from_nbt(&nbt, &c, F, &Test).unwrap();
        assert_eq!(back.sections, c.sections);
    }

    #[test]
    fn in_place_save_keeps_other_chunks() {
        // Правка одного чанка не должна терять соседей и должна обновлять
        // именно его: это путь `write_in_place`, а не пересборки региона.
        let dir =
            std::env::temp_dir().join(format!("chunkwake-anvil-inplace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RegionStore::new(&dir);
        let c = sample();
        let a = chunk_to_nbt(&c, (0, 0), F, &Test).unwrap();
        let b = chunk_to_nbt(&c, (1, 0), F, &Test).unwrap();
        store
            .save(&[((0, 0), a.clone()), ((1, 0), b.clone())])
            .unwrap();
        // Меняем первый чанк и сохраняем только его.
        let mut changed = a.clone();
        changed.insert("LastUpdate".into(), Tag::Long(777));
        store.save(&[((0, 0), changed.clone())]).unwrap();
        let loaded = store.load_region(0, 0).unwrap();
        let by_pos: BTreeMap<_, _> = loaded.into_iter().collect();
        assert_eq!(by_pos.get(&(1, 0)), Some(&b), "сосед не должен пострадать");
        let got = by_pos.get(&(0, 0)).expect("изменённый чанк на месте");
        assert_eq!(got.get("LastUpdate").and_then(Tag::as_i64), Some(777));
        // По одному чанку: те же данные, чужих и лишних нет.
        assert_eq!(store.saved_chunks(0, 0).unwrap()[0], 0b11);
        assert_eq!(store.saved_chunks(5, 5).unwrap(), [0; 16]);
        assert_eq!(store.load_chunk((0, 0)).unwrap(), Some(changed));
        assert_eq!(store.load_chunk((1, 0)).unwrap(), Some(b));
        assert_eq!(store.load_chunk((2, 0)).unwrap(), None);
        assert_eq!(store.load_chunk((200, 0)).unwrap(), None);
        let with = |among: u64, needle: &str| {
            let mut bits = [0; 16];
            bits[0] = among;
            store.chunks_with((0, 0), &bits, needle.as_bytes()).unwrap()
        };
        assert_eq!(with(0b11, "LastUpdate").len(), 2);
        assert_eq!(with(0b10, "LastUpdate"), [(1, 0)]);
        assert!(with(0b11, "no such tag").is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Несжимаемый «шум» заданного размера в NBT чанка.
    fn noisy(base: &Compound, bytes: usize, seed: u32) -> Compound {
        let mut c = base.clone();
        let mut x = seed | 1;
        let noise = (0..bytes)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as i8
            })
            .collect();
        c.insert("Noise".into(), Tag::ByteArray(noise));
        c
    }

    #[test]
    fn freed_sectors_are_reused() {
        // Чанк попеременно растёт и сжимается: без переиспользования каждый
        // рост дописывал бы его в конец файла.
        let dir =
            std::env::temp_dir().join(format!("chunkwake-anvil-reuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RegionStore::new(&dir);
        let base = chunk_to_nbt(&sample(), (0, 0), F, &Test).unwrap();
        let other = chunk_to_nbt(&sample(), (1, 0), F, &Test).unwrap();
        store
            .save(&[((0, 0), noisy(&base, 1000, 1)), ((1, 0), other.clone())])
            .unwrap();
        for round in 0..20u32 {
            let size = if round % 2 == 0 { 40_000 } else { 1000 };
            store
                .save(&[((0, 0), noisy(&base, size, round + 2))])
                .unwrap();
        }
        let len = std::fs::metadata(dir.join("r.0.0.mca")).unwrap().len();
        assert!(len <= 16 * SECTOR as u64, "файл вырос до {len}");
        let by_pos: BTreeMap<_, _> = store.load_region(0, 0).unwrap().into_iter().collect();
        assert_eq!(by_pos.get(&(1, 0)), Some(&other));
        assert_eq!(by_pos.get(&(0, 0)), Some(&noisy(&base, 1000, 21)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn oversized_chunk_goes_to_mcc_and_back() {
        let dir = std::env::temp_dir().join(format!("chunkwake-anvil-mcc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RegionStore::new(&dir);
        let base = chunk_to_nbt(&sample(), (33, -2), F, &Test).unwrap();
        // Больше 255 секторов (~1 МБ) и после сжатия.
        let big = noisy(&base, 1_200_000, 7);
        store.save(&[((33, -2), big.clone())]).unwrap();
        let mcc = dir.join("c.33.-2.mcc");
        assert!(mcc.exists());
        assert_eq!(store.load_chunk((33, -2)).unwrap().as_ref(), Some(&big));
        assert_eq!(store.load_region(1, -1).unwrap(), vec![((33, -2), big)]);
        store.save(&[((33, -2), base.clone())]).unwrap();
        assert!(!mcc.exists(), "внешний файл должен уйти");
        assert_eq!(store.load_region(1, -1).unwrap(), vec![((33, -2), base)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_codec_reads_back_and_mixes_in_one_region() {
        let dir =
            std::env::temp_dir().join(format!("chunkwake-anvil-codec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut want = BTreeMap::new();
        for (x, codec) in [Codec::Deflate, Codec::Lz4, Codec::None]
            .into_iter()
            .enumerate()
        {
            let store = RegionStore::new(&dir).with_codec(codec);
            let nbt = chunk_to_nbt(&sample(), (x as i32, 0), F, &Test).unwrap();
            store.save(&[((x as i32, 0), nbt.clone())]).unwrap();
            want.insert((x as i32, 0), nbt);
        }
        let got: BTreeMap<_, _> = RegionStore::new(&dir)
            .load_region(0, 0)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(got, want);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn region_roundtrip() {
        let dir = std::env::temp_dir().join(format!("chunkwake-anvil-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RegionStore::new(&dir);
        let c = sample();
        let a = chunk_to_nbt(&c, (3, -2), F, &Test).unwrap();
        let b = chunk_to_nbt(&c, (40, 1), F, &Test).unwrap();
        store.save(&[((3, -2), a.clone())]).unwrap();
        // Второе сохранение в другой регион и повтор первого не теряют данные.
        store
            .save(&[((40, 1), b.clone()), ((3, -2), a.clone())])
            .unwrap();
        let mut all = store.load_all().unwrap();
        all.sort_by_key(|(p, _)| *p);
        assert_eq!(all, vec![((3, -2), a), ((40, 1), b)]);
        // Отброшенный фильтром чанк не разбирается и не возвращается.
        assert!(store.load_region_where(1, 0, |_| false).unwrap().is_empty());
        assert_eq!(store.load_region_where(1, 0, |_| true).unwrap().len(), 1);
        assert!(dir.join("r.0.-1.mca").is_file() && dir.join("r.1.0.mca").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn truncated_region_is_reported_instead_of_silently_dropping_chunks() {
        let dir =
            std::env::temp_dir().join(format!("chunkwake-anvil-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = RegionStore::new(&dir);
        std::fs::write(dir.join("r.0.0.mca"), [0u8; 12]).unwrap();
        assert!(
            store
                .load_region(0, 0)
                .unwrap_err()
                .contains("truncated region header")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
