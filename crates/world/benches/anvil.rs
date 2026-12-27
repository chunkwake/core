//! Сохранение региона: NBT + zlib на чанк и запись в `.mca`.
//!
//! Автосейв идёт в блокирующем пуле, но держит диск и ядра: его цена видна
//! как рывок тика, если сохранение не успевает. Здесь меряются обе половины —
//! кодирование одного чанка и сохранение региона целиком.

use chunkwake_world::anvil::{self, Codec, Format, Names, RegionStore};
use chunkwake_world::{Biomes, ChunkColumn};
use criterion::{Criterion, criterion_group, criterion_main};
use std::collections::BTreeMap;
use std::hint::black_box;

/// Имена состояний: 0 — воздух, 1 — камень, 2/3 — трава со свойством.
struct Test;

const STONE: u32 = 1;
const GRASS: u32 = 2;
const DIRT: u32 = 3;

impl Names for Test {
    fn block_name(&self, id: u32) -> Option<(&str, &[(&str, &str)])> {
        Some(match id {
            0 => ("minecraft:air", &[][..]),
            STONE => ("minecraft:stone", &[][..]),
            GRASS => ("minecraft:grass_block", &[][..]),
            DIRT => ("minecraft:dirt", &[][..]),
            _ => return None,
        })
    }

    fn block_id(&self, name: &str, props: &[(String, String)]) -> Option<u32> {
        props.is_empty().then_some(0)?;
        Some(match name {
            "minecraft:air" => 0,
            "minecraft:stone" => STONE,
            "minecraft:grass_block" => GRASS,
            "minecraft:dirt" => DIRT,
            _ => return None,
        })
    }

    fn block_default(&self, name: &str) -> Option<u32> {
        self.block_id(name, &[])
    }

    fn biome_name(&self, id: u32) -> Option<&str> {
        match id {
            0 => Some("minecraft:plains"),
            1 => Some("minecraft:forest"),
            2 => Some("minecraft:river"),
            _ => None,
        }
    }

    fn biome_id(&self, name: &str) -> Option<u32> {
        (0..3).find(|&id| self.biome_name(id) == Some(name))
    }
}

const FORMAT: Format = Format {
    data_version: chunkwake_protocol::DATA_VERSION,
    min_section: -4,
};

/// Столбец с рельефом: секции камня, полоса земли и травы сверху, воздух выше.
/// Одинаковые секции сжимаются в одно состояние, поэтому столбец дешёвый,
/// а `chunk_to_nbt` меряет именно кодирование настоящей формы.
fn column() -> ChunkColumn {
    ChunkColumn::flat(&[(STONE, 64), (DIRT, 1), (GRASS, 1)], 24, 0, 2, 0, true)
}

fn save(c: &mut Criterion) {
    let names = Test;
    let column = column();
    let mut group = c.benchmark_group("anvil");
    group.bench_function("chunk_to_nbt", |b| {
        b.iter(|| black_box(anvil::chunk_to_nbt(&column, (3, -2), FORMAT, &names).unwrap()));
    });
    let mut mixed = column.clone();
    let cells: [u32; 4096] = std::array::from_fn(|i| (i % 4).min(2) as u32);
    let boundary = Biomes::from_cells(&cells);
    for section in mixed.sections.iter_mut().step_by(2) {
        section.biome = boundary.clone();
    }
    group.bench_function("chunk_to_nbt_mixed_biomes", |b| {
        b.iter(|| black_box(anvil::chunk_to_nbt(&mixed, (3, -2), FORMAT, &names).unwrap()));
    });
    let mut mixed_blocks = column.clone();
    // Вкрапления земли делают четыре каменные секции неоднородными.
    for y in (0..64).step_by(5) {
        for z in 0..16 {
            for x in (0..16).step_by(5) {
                mixed_blocks.set_block(x, y, z, DIRT);
            }
        }
    }
    group.bench_function("chunk_to_nbt_mixed_blocks", |b| {
        b.iter(|| black_box(anvil::chunk_to_nbt(&mixed_blocks, (3, -2), FORMAT, &names).unwrap()));
    });
    let chunks: Vec<_> = (0..64)
        .map(|i| {
            let pos = (i % 8, i / 8);
            (
                pos,
                anvil::chunk_to_nbt(&column, pos, FORMAT, &names).unwrap(),
            )
        })
        .collect();
    let chunk_nbt: Vec<_> = chunks.iter().map(|(_, nbt)| nbt.clone()).collect();
    // Чистое сжатие без диска: видно, сколько из сохранения — zlib.
    group.bench_function("compress_64", |b| {
        b.iter(|| black_box(anvil::compress_for_bench(&chunk_nbt)));
    });
    group.bench_function("compress_64_sequential", |b| {
        b.iter(|| black_box(anvil::compress_for_bench_sequential(&chunk_nbt)));
    });
    for (name, codec) in [
        ("save_region_64", Codec::Deflate),
        ("save_region_64_raw", Codec::None),
    ] {
        group.bench_function(name, |b| {
            let dir = std::env::temp_dir().join(format!("chunkwake-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let store = RegionStore::new(&dir).with_codec(codec);
            // Первая запись создаёт файл; меряется повторная, как у автосейва.
            store.save(&chunks).expect("первый сейв");
            b.iter(|| store.save(black_box(&chunks)).expect("сейв"));
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
    group.finish();

    // Загрузка региона: чтение 64 чанков, zlib и разбор NBT.
    let template = column.clone();
    let mut load = c.benchmark_group("anvil_load");
    load.bench_function("decode_64_chunks", |b| {
        let dir = std::env::temp_dir().join(format!("chunkwake-anvil-load-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RegionStore::new(&dir);
        store.save(&chunks).expect("сейв");
        b.iter(|| {
            let stored = store.load_region(0, 0).expect("регион");
            let mut out: BTreeMap<_, _> = BTreeMap::new();
            for (pos, nbt) in stored {
                let (c, _) = anvil::chunk_from_nbt(&nbt, &template, FORMAT, &names).expect("чанк");
                out.insert(pos, c);
            }
            black_box(out.len());
        });
        let _ = std::fs::remove_dir_all(&dir);
    });
    load.finish();
}

criterion_group!(benches, save);
criterion_main!(benches);
