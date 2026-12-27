//! Биомы секции: по одному на блок, как хранит их 26.4 (`Strategy.createForBiomes`).
//!
//! Климат по-прежнему считается клетками 4×4×4, а границу между клетками
//! «дрожит» сид мира. До 26.4 клиент делал это сам, теперь сервер
//! раскладывает биомы по блокам один раз при создании чанка
//! (`CachedChunkBiomeResolver`), и дальше все читают готовое.

use crate::{bits_for, emit_packed};
use chunkwake_protocol::Writer;
use std::sync::Arc;

/// Блоков в секции.
pub const CELLS: usize = 4096;
/// Клеток 4×4×4 в секции: в них считается климат и хранились биомы до 26.4.
pub const QUARTS: usize = 64;

/// Биомы секции: одно значение на все блоки или палитра с упакованными
/// номерами. Порядок блоков тот же, что у состояний: `(y * 16 + z) * 16 + x`.
#[derive(Clone, Debug)]
pub enum Biomes {
    Single(u32),
    Paletted(Arc<BiomePalette>),
}

/// Палитра и номера по [`bits_for`] от её длины бит. Расклад совпадает с
/// сетевым и файловым, поэтому туда он уходит без пересборки.
#[derive(Clone, Debug)]
pub struct BiomePalette {
    palette: Vec<u32>,
    data: Box<[u64]>,
}

impl BiomePalette {
    fn bits(&self) -> u32 {
        bits_for(self.palette.len())
    }

    fn slot(&self, i: usize) -> usize {
        let bits = self.bits() as usize;
        let per_long = 64 / bits;
        (self.data[i / per_long] >> (i % per_long * bits)) as usize & ((1 << bits) - 1)
    }

    /// Биомы палитры по порядку номеров.
    pub fn palette(&self) -> &[u32] {
        &self.palette
    }

    /// Номера в раскладе `SimpleBitStorage`.
    pub fn data(&self) -> &[u64] {
        &self.data
    }
}

fn pack_slots(palette_len: usize, at: impl FnMut(usize) -> u32) -> Box<[u64]> {
    let bits = bits_for(palette_len);
    let mut data = Vec::with_capacity(CELLS.div_ceil((64 / bits) as usize));
    emit_packed(CELLS, bits, at, |long| data.push(long));
    data.into_boxed_slice()
}

impl PartialEq for Biomes {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Biomes::Single(a), Biomes::Single(b)) => a == b,
            _ => (0..CELLS).all(|i| self.get(i) == other.get(i)),
        }
    }
}

impl Biomes {
    pub fn get(&self, i: usize) -> u32 {
        match self {
            Biomes::Single(b) => *b,
            Biomes::Paletted(p) => p.palette[p.slot(i)],
        }
    }

    pub fn uniform(&self) -> Option<u32> {
        match self {
            Biomes::Single(b) => Some(*b),
            Biomes::Paletted(_) => None,
        }
    }

    /// Все 4096 блоков.
    pub fn cells(&self) -> Vec<u32> {
        (0..CELLS).map(|i| self.get(i)).collect()
    }

    /// Все 4096 блоков одним значением, если они совпадают.
    pub fn from_cells(cells: &[u32]) -> Self {
        assert_eq!(cells.len(), CELLS, "biomes: expected 4096 cells");
        let mut palette = vec![cells[0]];
        let mut last = (cells[0], 0u16);
        let mut slots = [0u16; CELLS];
        for (slot, &id) in slots.iter_mut().zip(cells) {
            if id != last.0 {
                let at = palette.iter().position(|&p| p == id).unwrap_or_else(|| {
                    palette.push(id);
                    palette.len() - 1
                });
                last = (id, at as u16);
            }
            *slot = last.1;
        }
        if palette.len() == 1 {
            return Biomes::Single(palette[0]);
        }
        let data = pack_slots(palette.len(), |i| u32::from(slots[i]));
        Biomes::Paletted(Arc::new(BiomePalette { palette, data }))
    }

    /// Готовые палитра и номера из файла. `None` — номеров не хватает.
    pub(crate) fn from_parts(palette: Vec<u32>, data: &[i64]) -> Option<Self> {
        let bits = bits_for(palette.len());
        if bits == 0 {
            return Some(Biomes::Single(*palette.first()?));
        }
        if data.len() != CELLS.div_ceil((64 / bits) as usize) {
            return None;
        }
        let stored = BiomePalette {
            palette,
            data: data.iter().map(|&long| long as u64).collect(),
        };
        // Номер за палитрой в битом файле не должен ронять сервер.
        (0..CELLS)
            .all(|i| stored.slot(i) < stored.palette.len())
            .then(|| Biomes::Paletted(Arc::new(stored)))
    }

    /// Записать биом одного блока. После правки многих блоков зовут
    /// [`Self::compact`]: в палитре могли остаться лишние записи.
    pub fn set(&mut self, i: usize, id: u32) {
        let stored = match self {
            Biomes::Single(old) => {
                if *old == id {
                    return;
                }
                let palette = vec![*old, id];
                let data = pack_slots(2, |_| 0);
                *self = Biomes::Paletted(Arc::new(BiomePalette { palette, data }));
                return self.set(i, id);
            }
            Biomes::Paletted(stored) => stored,
        };
        let stored = Arc::make_mut(stored);
        let slot = match stored.palette.iter().position(|&p| p == id) {
            Some(slot) => slot,
            None => {
                let len = stored.palette.len() + 1;
                if bits_for(len) != stored.bits() {
                    stored.data = pack_slots(len, |i| stored.slot(i) as u32);
                }
                stored.palette.push(id);
                len - 1
            }
        };
        let bits = stored.bits() as usize;
        let per_long = 64 / bits;
        let shift = i % per_long * bits;
        let long = &mut stored.data[i / per_long];
        *long = *long & !(((1u64 << bits) - 1) << shift) | (slot as u64) << shift;
    }

    /// Палитра без лишних записей; одинаковые биомы — одно значение.
    pub fn compact(&mut self) {
        if let Biomes::Paletted(_) = self {
            *self = Self::from_cells(&self.cells());
        }
    }

    /// Контейнер в пакете чанка: до восьми бит — палитра, дальше сами id.
    pub(crate) fn write(&self, w: &mut Writer, global_bits: u32) {
        let stored = match self {
            Biomes::Single(id) => {
                w.u8(0).var_int(*id as i32);
                return;
            }
            Biomes::Paletted(stored) => stored,
        };
        let bits = stored.bits();
        if bits > 8 {
            w.u8(global_bits as u8);
            emit_packed(
                CELLS,
                global_bits,
                |i| self.get(i),
                |long| w.buf.extend_from_slice(&long.to_be_bytes()),
            );
            return;
        }
        w.u8(bits as u8).var_int(stored.palette.len() as i32);
        for &id in &stored.palette {
            w.var_int(id as i32);
        }
        w.buf.reserve(stored.data.len() * 8);
        for long in &stored.data {
            w.buf.extend_from_slice(&long.to_be_bytes());
        }
    }
}

/// `LinearCongruentialGenerator.next`.
fn lcg(r: i64, c: i64) -> i64 {
    r.wrapping_mul(
        r.wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407),
    )
    .wrapping_add(c)
}

/// Сдвиг центра клетки 4×4×4: `BiomeManager.prepareFiddleSeed` и `getFiddle`.
fn fiddles(seed: i64, x: i32, y: i32, z: i32) -> [f64; 3] {
    let mut r = seed;
    for c in [x, y, z, x, y, z] {
        r = lcg(r, i64::from(c));
    }
    std::array::from_fn(|i| {
        if i > 0 {
            r = lcg(r, seed);
        }
        ((r >> 24).rem_euclid(1024) as f64 / 1024.0 - 0.5) * 0.9
    })
}

/// Ближайший из восьми центров; `corner(i)` — их сдвиги, `f` — место блока.
fn nearest(f: [f64; 3], corner: impl Fn(usize) -> [f64; 3]) -> usize {
    let mut best = 0;
    let mut min = f64::INFINITY;
    for i in 0..8 {
        let [fx, fy, fz] = corner(i);
        let at = |v: f64, bit: usize| if i & bit == 0 { v } else { v - 1.0 };
        let (dx, dy, dz) = (at(f[0], 4) + fx, at(f[1], 2) + fy, at(f[2], 1) + fz);
        let d = dz * dz + dy * dy + dx * dx;
        if min > d {
            best = i;
            min = d;
        }
    }
    best
}

fn corner_of(i: usize) -> [i32; 3] {
    [(i >> 2 & 1) as i32, (i >> 1 & 1) as i32, (i & 1) as i32]
}

/// `BiomeManager.getBiome`: клетка 4×4×4, чей биом достаётся блоку.
/// Граница биомов «дрожит» по сиду, поэтому соседняя клетка тоже возможна.
pub fn zoom(seed: i64, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
    let at = [x - 2, y - 2, z - 2];
    let [px, py, pz] = at.map(|v| v >> 2);
    let best = nearest(at.map(|v| f64::from(v & 3) / 4.0), |i| {
        let [dx, dy, dz] = corner_of(i);
        fiddles(seed, px + dx, py + dy, pz + dz)
    });
    let [dx, dy, dz] = corner_of(best);
    (px + dx, py + dy, pz + dz)
}

/// Разложить биомы чанка по блокам. `cell(qx, qy, qz)` — клетка 4×4×4
/// относительно чанка: `qx`/`qz` от -1 до 4 (крайние — у соседей), `qy` от
/// низа мира в пределах `0..sections * 4`. `min_qy` — нижняя клетка мира.
pub fn spread(
    seed: i64,
    [cx, cz]: [i32; 2],
    min_qy: i32,
    sections: usize,
    mut cell: impl FnMut(i32, i32, i32) -> u32,
) -> Vec<Biomes> {
    // Сетка с каймой в одну клетку; за верхом и низом мира повторяется край.
    const SIDE: usize = 6;
    const LAYER: usize = SIDE * SIDE;
    let layers = sections as i32 * 4;
    let mut ids = Vec::with_capacity((layers as usize + 2) * LAYER);
    for qy in 0..layers {
        for qz in -1..=4 {
            for qx in -1..=4 {
                ids.push(cell(qx, qy, qz));
            }
        }
        if qy == 0 || qy == layers - 1 {
            ids.extend_from_within(ids.len() - LAYER..);
        }
    }
    let index = |x: usize, y: usize, z: usize| (y * SIDE + z) * SIDE + x;
    let mut out = Vec::with_capacity(sections);
    let mut cells = [0u32; CELLS];
    for section in 0..sections {
        let base = section * 4;
        let near = &ids[base * LAYER..(base + SIDE) * LAYER];
        if near.iter().all(|&id| id == near[0]) {
            out.push(Biomes::Single(near[0]));
            continue;
        }
        let mut shift = [[f64::NAN; 3]; SIDE * LAYER];
        // Блок лежит между клетками `p` и `p + 1` по каждой оси, со сдвигом
        // на полклетки: пять промежутков, крайние по два блока.
        for py in 0..5usize {
            for pz in 0..5usize {
                for px in 0..5usize {
                    let corner = |i: usize| {
                        let [dx, dy, dz] = corner_of(i).map(|v| v as usize);
                        [px + dx, py + dy, pz + dz]
                    };
                    let around: [u32; 8] = std::array::from_fn(|i| {
                        let [x, y, z] = corner(i);
                        near[index(x, y, z)]
                    });
                    let uniform = around.iter().all(|&id| id == around[0]);
                    let mut centers = [[0.0; 3]; 8];
                    if !uniform {
                        for (i, center) in centers.iter_mut().enumerate() {
                            let [x, y, z] = corner(i);
                            let slot = &mut shift[index(x, y, z)];
                            if slot[0].is_nan() {
                                *slot = fiddles(
                                    seed,
                                    cx * 4 + x as i32 - 1,
                                    min_qy + (base + y) as i32 - 1,
                                    cz * 4 + z as i32 - 1,
                                );
                            }
                            *center = *slot;
                        }
                    }
                    let range = |p: usize| (p * 4).max(2) - 2..(p * 4 + 2).min(16);
                    for y in range(py) {
                        for z in range(pz) {
                            for x in range(px) {
                                let at = if uniform {
                                    0
                                } else {
                                    let part = |v: usize| ((v + 2) & 3) as f64 / 4.0;
                                    nearest([part(x), part(y), part(z)], |i| centers[i])
                                };
                                cells[(y * 16 + z) * 16 + x] = around[at];
                            }
                        }
                    }
                }
            }
        }
        out.push(Biomes::from_cells(&cells));
    }
    out
}

/// То же для одного чанка без соседей: `quarts` — по 64 клетки на секцию,
/// порядок `x + 4 * z + 16 * y`. Так читаются чанки до 26.4 и биомы
/// генераторов плагинов; за краем чанка повторяется его крайняя клетка.
pub fn spread_alone(seed: i64, at: [i32; 2], min_qy: i32, quarts: &[u32]) -> Vec<Biomes> {
    spread(seed, at, min_qy, quarts.len() / QUARTS, |x, y, z| {
        quarts[(y * 16 + z.clamp(0, 3) * 4 + x.clamp(0, 3)) as usize]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Раскладка чанка целиком совпадает с поблочной формулой ванили.
    #[test]
    fn spread_matches_block_by_block() {
        let seed = 293737985876514017;
        let (at, min_qy) = ([-3, 7], -16);
        let id = |qx: i32, qy: i32, qz: i32| {
            // Пятна разного размера: есть и ровные секции, и пёстрые.
            if (8..24).contains(&qy) {
                1
            } else {
                (qx.div_euclid(3) + qz.div_euclid(2) + qy.div_euclid(2)).rem_euclid(5) as u32
            }
        };
        let sections = 8;
        let got = spread(seed, at, min_qy, sections, |x, y, z| {
            id(at[0] * 4 + x, y, at[1] * 4 + z)
        });
        assert_eq!(got.len(), sections);
        assert_eq!(got[4], Biomes::Single(1));
        let mut moved = 0;
        for y in 0..sections as i32 * 16 {
            for z in 0..16 {
                for x in 0..16 {
                    let (bx, by, bz) = (at[0] * 16 + x, min_qy * 4 + y, at[1] * 16 + z);
                    let (qx, qy, qz) = zoom(seed, bx, by, bz);
                    let qy = (qy - min_qy).clamp(0, sections as i32 * 4 - 1);
                    let i = (((y & 15) * 16 + z) * 16 + x) as usize;
                    assert_eq!(got[y as usize / 16].get(i), id(qx, qy, qz), "{x} {y} {z}");
                    moved += usize::from((qx, qz) != (bx >> 2, bz >> 2));
                }
            }
        }
        assert!(moved > 1000, "граница не дрожит: {moved}");
    }

    #[test]
    fn single_block_edits_grow_and_shrink_the_palette() {
        let mut biomes = Biomes::Single(7);
        let mut want = vec![7u32; CELLS];
        for (n, i) in (0..CELLS).step_by(13).enumerate() {
            let id = n as u32 % 20;
            biomes.set(i, id);
            want[i] = id;
        }
        assert_eq!(biomes.cells(), want);
        assert_eq!(biomes, Biomes::from_cells(&want));
        for i in 0..CELLS {
            biomes.set(i, 3);
        }
        assert_eq!(biomes.uniform(), None);
        biomes.compact();
        assert_eq!(biomes.uniform(), Some(3));
    }

    #[test]
    fn wide_palette_goes_out_as_plain_ids() {
        let cells: Vec<u32> = (0..CELLS as u32).map(|i| i % 300).collect();
        let mut w = Writer::new();
        Biomes::from_cells(&cells).write(&mut w, 10);
        assert_eq!(w.buf[0], 10);
        let first = u64::from_be_bytes(w.buf[1..9].try_into().unwrap());
        assert_eq!((first >> 10) & 1023, 1);
        assert_eq!(w.buf.len(), 1 + CELLS.div_ceil(6) * 8);
    }
}
