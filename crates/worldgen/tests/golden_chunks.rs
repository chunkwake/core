//! Золотой тест генерации: блоки чанков не меняются ни на бит.
//!
//! Оптимизации генерации (аллокации, объёмы, поверхность) не имеют права
//! менять мир: тест считает хеш блоков по квадрату чанков и сверяет с
//! эталоном. Без данных игры (`CHUNKWAKE_DATA` или `target/release/generated`)
//! тест пропускается — как бенчмарки, которым нужен настоящий мир.

use chunkwake_worldgen::pipeline::Overworld;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Сид и квадрат, для которого зафиксирован эталон.
const SEED: i64 = 12345;
const RADIUS: i32 = 3;

/// Эталонные хеши по чанкам `(cx, cz)`, сид 12345, данные 26.4.1.
///
/// Если тест упал, значит генерация изменилась. Так можно только если мир
/// намеренно исправлен: тогда хеши пересчитываются вместе с обоснованием
/// в сообщении коммита.
///
/// Последний раз пересчитаны все чанки при переходе на 26.4.1: у ванили
/// изменились границы климата, руды, синус `Mth` в карверах и поверхность.
/// До записи генерация сверена с `server.jar` на сидах 1 и 2026
/// (`docs/vanilla-parity.md`).
const GOLDEN: &[((i32, i32), u64)] = &[
    ((0, 0), 0x178d81763630f023),
    ((-1, -1), 0x800c8e6da17943cd),
    ((-1, 0), 0x46bee9d001b0e554),
    ((-1, 1), 0xa1a6313d19dee94b),
    ((0, -1), 0x9d5a13ffd16db331),
    ((0, 1), 0x6c4c32093fc39373),
    ((1, -1), 0x44f7bb06e1fe6372),
    ((1, 0), 0x1ae1235b43f354e9),
    ((1, 1), 0xb842c24a11baf3d4),
    ((-2, -2), 0xce31d874d651b807),
    ((-2, -1), 0x6a9e49ba328800b3),
    ((-2, 0), 0xf61d479fc25f6b6a),
    ((-2, 1), 0x332b734737c4fc3d),
    ((-2, 2), 0x04ce977753a202d6),
    ((-1, -2), 0xb44bd73f77e7fde4),
    ((-1, 2), 0x8e3c2e70efdba03b),
    ((0, -2), 0xb96c2742430c62a4),
    ((0, 2), 0x1f4d86df4ca2335c),
    ((1, -2), 0xa2ef02deb6442092),
    ((1, 2), 0x38e288c74671da9a),
    ((2, -2), 0x694e115fce5599da),
    ((2, -1), 0x82dd9e83a33ecc8d),
    ((2, 0), 0xd2c6e7b13e37ab91),
    ((2, 1), 0xbf4b0d8905e06d62),
    ((2, 2), 0x3b6dfe13a4e886aa),
    ((-3, -3), 0xc836daaaae1ecb83),
    ((-3, -2), 0xbbcfadf2ac37381b),
    ((-3, -1), 0x8815ca6dd4b8301d),
    ((-3, 0), 0x5fe625d748ae4fd8),
    ((-3, 1), 0x68ddf5975bc1643c),
    ((-3, 2), 0x0933f1394aab5ac2),
    ((-3, 3), 0x925d7a06854b224a),
    ((-2, -3), 0x2c8a9e0180fb695a),
    ((-2, 3), 0x516791b3c208c9fa),
    ((-1, -3), 0xad8d8cf7486c121a),
    ((-1, 3), 0x7c0dbcf8fd55c763),
    ((0, -3), 0xb6c2c677d68f2cbd),
    ((0, 3), 0xe1ada22798315e9b),
    ((1, -3), 0xc63ea929051edc9d),
    ((1, 3), 0xd8a52f529a8a02fb),
    ((2, -3), 0xf99ee27d4486f925),
    ((2, 3), 0x0a2d13a46266944d),
    ((3, -3), 0x26b854fe1d29b96b),
    ((3, -2), 0xa2ac278a7fa766a2),
    ((3, -1), 0xda6d0464cbc68f3c),
    ((3, 0), 0x14b67188cbc171a7),
    ((3, 1), 0x2be0679e07890a09),
    ((3, 2), 0x7c547b63413dc29f),
    ((3, 3), 0x328de1a9c40653f3),
];

fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CHUNKWAKE_DATA") {
        let dir = PathBuf::from(dir);
        if dir.join("reports/light.csv").is_file() {
            return Some(dir);
        }
    }
    let cache = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/vanilla-cache/26.4.1");
    cache.join("reports/light.csv").is_file().then_some(cache)
}

/// FNV-1a по состояниям: дешёвый и достаточно чувствительный к одной клетке.
fn hash(states: &[u32]) -> u64 {
    let mut h: u64 = 0xcbf29ce4_84222325;
    for &s in states {
        for b in s.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
    }
    h
}

#[test]
fn chunk_blocks_match_golden() {
    let Some(data) = data_dir() else {
        eprintln!("золотой тест генерации: нет данных, пропуск");
        return;
    };
    let registries = chunkwake_data::registries::RegistryData::load(&data).unwrap();
    let biome_ids: HashMap<String, u32> = registries
        .synchronized
        .iter()
        .find(|r| r.name == "worldgen/biome")
        .map(|r| {
            r.entries
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), i as u32))
                .collect()
        })
        .unwrap_or_default();
    let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
    let mut noise = chunkwake_worldgen::Generator::load_with_version(&data, SEED, None).unwrap();
    noise.bind_biomes(biome_ids.clone());
    let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
    let ow = Overworld::new(Arc::new(noise), &state, &biome_ids).unwrap();

    // Порядок важен: декорация зависит от порядка запросов, поэтому квадрат
    // обходится так же, как его генерирует сервер (кольцами от центра).
    let mut got = Vec::new();
    for ring in 0..=RADIUS {
        for cx in -ring..=ring {
            for cz in -ring..=ring {
                if cx.abs().max(cz.abs()) != ring {
                    continue;
                }
                // Прото-чанк без декорации: фичи зависят от порядка и от
                // соседей, а эталон должен ловить рельеф и поверхность.
                let chunk = ow.proto_for_test(cx, cz);
                got.push(((cx, cz), hash(&chunk.states)));
            }
        }
    }

    let want: HashMap<(i32, i32), u64> = GOLDEN.iter().copied().collect();
    assert_eq!(got.len(), want.len(), "число чанков");
    let mut bad = Vec::new();
    for (pos, h) in &got {
        match want.get(pos) {
            Some(w) if w == h => {}
            Some(w) => bad.push(format!("{pos:?}: {h:#018x} != {w:#018x}")),
            None => bad.push(format!("{pos:?}: нет в эталоне")),
        }
    }
    assert!(bad.is_empty(), "генерация изменилась:\n{}", bad.join("\n"));
}

/// `/locate biome` на сиде 8430756900859687929: откуда, какой биом, где его
/// находит ванильный сервер 26.4.1.
const BIOMES: &[([i32; 3], &str, [i32; 3])] = &[
    ([-1077, 62, -9384], "ice_caves", [-789, -2, -9736]),
    ([-1077, 62, -9384], "lush_caves", [-373, -2, -10152]),
    ([-1077, 62, -9384], "dripstone_caves", [-821, -2, -9160]),
    ([-1077, 62, -9384], "deep_dark", [-1429, -2, -8744]),
    ([-1077, 62, -9384], "plains", [-1205, 62, -9224]),
    ([-1077, 62, -9384], "desert", [-6581, 62, -11144]),
    ([0, 64, 0], "ice_caves", [0, 0, 0]),
    ([0, 64, 0], "lush_caves", [224, 0, -192]),
    ([0, 64, 0], "dripstone_caves", [-352, 0, 352]),
    ([0, 64, 0], "deep_dark", [-1024, 0, -1056]),
    ([0, 64, 0], "plains", [-640, 64, -640]),
    ([0, 64, 0], "desert", [2880, 128, -2048]),
];

#[test]
fn biomes_are_found_where_vanilla_finds_them() {
    let Some(data) = data_dir() else {
        eprintln!("поиск биомов: нет данных, пропуск");
        return;
    };
    let generator =
        chunkwake_worldgen::Generator::load_with_version(&data, 8430756900859687929, None).unwrap();
    for (from, name, want) in BIOMES {
        let found = generator.find_biome(&format!("minecraft:{name}"), *from, 6400);
        assert_eq!(found, Some(*want), "{name} от {from:?}");
    }
}
