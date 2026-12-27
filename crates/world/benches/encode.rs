//! Кодирование тела чанка: карты высот, палитры секций и упаковка.
//!
//! Это путь `level_chunk_with_light`: тело собирается один раз на чанк и
//! сжимается отдельно, поэтому мс на чанк здесь умножаются на 96 чанков
//! пачки при входе игрока.

use chunkwake_world::{
    Biomes, ChunkColumn, OCEAN_FLOOR, Section, set_fluid_states, set_height_classes,
};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const AIR: u32 = 0;
const STONE: u32 = 1;
const DIRT: u32 = 2;
const GRASS: u32 = 3;
const WATER: u32 = 4;
const COAL: u32 = 5;

/// Столбец с рельефом, рудами и водой: палитра каждой секции — 4–6 записей,
/// как у настоящего чанка (не однородный камень и не шум).
fn column() -> ChunkColumn {
    let mut states = vec![AIR; 24 * 4096];
    let at = |x: usize, y: usize, z: usize| (y * 16 + z) * 16 + x;
    for y in 0..60 {
        for z in 0..16 {
            for x in 0..16 {
                let state = match y {
                    0..=45 => STONE,
                    46..=52 => DIRT,
                    53..=56 => GRASS,
                    _ => AIR,
                };
                states[at(x, y, z)] = state;
            }
        }
    }
    // Руда в камне: без неё палитра секции — один камень.
    for y in (0..40).step_by(3) {
        for z in 0..16 {
            for x in (0..16).step_by(4) {
                states[at(x, y, z)] = COAL;
            }
        }
    }
    // Вода в углублениях поверхности: ещё одна запись палитры.
    for z in 0..8 {
        for x in 0..8 {
            states[at(x, 57, z)] = WATER;
        }
    }
    ChunkColumn::from_blocks(&states, 0, 8, 0, true)
}

fn encode(c: &mut Criterion) {
    // Чтобы `fluids()` реально считал воду, а не выходил по отсутствию таблицы.
    set_fluid_states(vec![false, false, false, false, true, false, false]);
    let column = column();
    let mut mixed = column.clone();
    // В половине секций проходит граница трёх биомов.
    let cells: [u32; 4096] = std::array::from_fn(|i| match i % 4 {
        0 => 1,
        1 | 2 => 9,
        _ => 17,
    });
    let boundary = Biomes::from_cells(&cells);
    for section in mixed.sections.iter_mut().step_by(2) {
        section.biome = boundary.clone();
    }

    let mut group = c.benchmark_group("chunk_encode");
    group.bench_function("encode_body", |b| {
        b.iter(|| black_box(column.encode_body()));
    });
    group.bench_function("encode_biomes", |b| {
        b.iter(|| black_box(column.encode_biomes()));
    });
    group.bench_function("encode_biomes_mixed", |b| {
        b.iter(|| black_box(mixed.encode_biomes()));
    });
    group.finish();
}

fn heightmaps(c: &mut Criterion) {
    const LEAVES: u32 = 6;
    // У воды нет бита дна, у листьев — только бит поверхности.
    let solid = 0b111 | OCEAN_FLOOR;
    set_height_classes(vec![0, solid, solid, solid, 0b111, solid, 1]);
    let mut column = column();
    for z in 0..16 {
        for x in 0..16 {
            if (x + z) % 4 == 0 {
                column.set_block(x, 58, z, LEAVES);
            }
        }
    }
    let mut group = c.benchmark_group("chunk_heightmaps");
    group.bench_function("save", |b| {
        b.iter(|| black_box(column.heightmaps_for_save()));
    });
    group.bench_function("client", |b| {
        b.iter(|| black_box(column.client_heightmaps()));
    });
    group.finish();
}

/// `Section::sample` вызывается на каждую тикающую секцию каждый тик.
fn section_sample(c: &mut Criterion) {
    let nibble = Section::from_blocks((0..4096u32).map(|i| (i * 7) % 16).collect(), 0);
    let narrow = Section::from_blocks((0..4096u32).map(|i| (i * 37) % 200).collect(), 0);
    let mut group = c.benchmark_group("section_sample");
    for (name, section) in [("nibble", &nibble), ("narrow", &narrow)] {
        group.bench_function(name, |b| {
            b.iter(|| {
                let mut hits = 0u32;
                let mut cell = 0usize;
                section.sample(
                    3,
                    |state| state & 1 == 0,
                    || {
                        cell = cell.wrapping_mul(2654435761).wrapping_add(12345);
                        cell
                    },
                    |_, state| hits = hits.wrapping_add(state),
                );
                black_box(hits)
            });
        });
    }
    group.finish();
}

criterion_group!(benches, encode, heightmaps, section_sample);
criterion_main!(benches);
