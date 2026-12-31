//! Сверка окон генерации с миром ванили.
//!
//! `vanilla_windows <данные> <каталог мира> <seed> <измерение> <окна.txt> [ответы /locate]`
//!
//! Каталог — мир настоящего `server.jar` и `order.txt`: порядок, в котором он
//! декорировал чанки. Фичи на стыках чанков зависят от порядка, поэтому мы
//! декорируем чанки в том же, и отличием считается любая клетка. Строка окна —
//! `имя cx0 cz0 cx1 cz1` (включительно), строка ответа — `biome|structure имя x z`
//! от точки (0, 0). На каждое окно печатается JSON; запускает и сводит всё
//! `scripts/vanilla_worldgen.py`.
//!
//! `CHUNKWAKE_COLUMN=x,z,y0,y1` печатает столбец: наш и ванили.
//! `CHUNKWAKE_FEATURE_TRACE=1` с `CHUNKWAKE_TRACE_CHUNKS="x,z x,z"` вместо
//! сверки печатает в stderr вызовы фич этих чанков и всех связанных с ними.

use chunkwake_world::ChunkColumn;
use chunkwake_world::anvil::{self, Format, Names, RegionStore};
use chunkwake_world::nbt::{Compound, Tag};
use chunkwake_worldgen::Generator;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

type Chunks = HashMap<(i32, i32), Compound>;

struct FileNames<'a> {
    blocks: &'a chunkwake_data::world::Blocks,
    biomes: &'a HashMap<String, u32>,
    by_id: HashMap<u32, String>,
}

impl Names for FileNames<'_> {
    fn block_name(&self, id: u32) -> Option<(&str, &[(&str, &str)])> {
        self.blocks.state(id)
    }
    fn block_id(&self, name: &str, props: &[(String, String)]) -> Option<u32> {
        self.blocks.state_id(name, props)
    }
    fn block_default(&self, name: &str) -> Option<u32> {
        self.blocks.default_state(name).ok().map(|s| s as u32)
    }
    fn biome_name(&self, id: u32) -> Option<&str> {
        self.by_id.get(&id).map(String::as_str)
    }
    fn biome_id(&self, name: &str) -> Option<u32> {
        self.biomes.get(name).copied()
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 6 {
        eprintln!("usage: vanilla_windows <data> <world> <seed> <dimension> <windows> [located]");
        std::process::exit(2);
    }
    if let Err(e) = run(&a) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn load(dir: &Path, kind: &str, wanted: &BTreeSet<(i32, i32)>) -> Result<Chunks, String> {
    let store = RegionStore::new(dir.join(kind));
    let regions: BTreeSet<_> = wanted.iter().map(|(x, z)| (x >> 5, z >> 5)).collect();
    let mut out = HashMap::new();
    for (rx, rz) in regions {
        for (pos, root) in store.load_region(rx, rz)? {
            if wanted.contains(&pos) {
                out.insert(pos, root);
            }
        }
    }
    Ok(out)
}

/// Содержимое блок-сущности без служебных ключей.
fn tile(id: &str, nbt: &Compound) -> String {
    let mut keys: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in nbt {
        let empty = match v {
            Tag::Compound(c) => c.is_empty(),
            Tag::List(l) => l.is_empty(),
            _ => false,
        };
        if !empty && !matches!(k.as_str(), "x" | "y" | "z" | "id" | "keepPacked") {
            keys.insert(k.clone(), value(v));
        }
    }
    format!("{id} {keys:?}")
}

/// Значение тега с ключами по порядку.
fn value(tag: &Tag) -> String {
    match tag {
        Tag::Compound(c) => {
            let keys: BTreeMap<_, _> = c.iter().map(|(k, v)| (k.clone(), value(v))).collect();
            format!("{keys:?}")
        }
        Tag::List(l) => format!("{:?}", l.iter().map(value).collect::<Vec<_>>()),
        other => format!("{other:?}"),
    }
}

/// Сущность: вид и место с точностью до сотой.
fn entity(nbt: &Compound) -> Option<String> {
    let id = nbt.get("id")?.as_str()?;
    let pos: Vec<String> = nbt
        .get("Pos")?
        .as_list()?
        .iter()
        .map(|v| match v {
            Tag::Double(d) => format!("{d:.2}"),
            other => format!("{other:?}"),
        })
        .collect();
    Some(format!("{id} {}", pos.join(" ")))
}

fn entities(root: Option<&Compound>) -> BTreeSet<String> {
    root.and_then(|r| r.get("Entities"))
        .and_then(|t| t.as_list())
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| entity(t.as_compound()?))
        .collect()
}

/// Готовый чанк нашей генерации.
struct Ours {
    states: Vec<u16>,
    biomes: Option<Vec<u32>>,
    tiles: BTreeMap<[i32; 3], String>,
    mobs: BTreeSet<String>,
}

/// Чанки `order`, связанные с `wanted` цепочкой соседей: остальные на них
/// повлиять не могут.
fn connected(order: &[(i32, i32)], wanted: &BTreeSet<(i32, i32)>) -> Vec<(i32, i32)> {
    let all: BTreeSet<_> = order.iter().copied().collect();
    let mut seen: BTreeSet<_> = wanted.intersection(&all).copied().collect();
    let mut queue: Vec<_> = seen.iter().copied().collect();
    while let Some((x, z)) = queue.pop() {
        // Область записи — 3×3, поэтому два чанка влияют друг на друга и через один.
        for p in (-2..=2).flat_map(|dx| (-2..=2).map(move |dz| (x + dx, z + dz))) {
            if all.contains(&p) && seen.insert(p) {
                queue.push(p);
            }
        }
    }
    order.iter().filter(|p| seen.contains(p)).copied().collect()
}

fn our_tiles(
    chunk: &chunkwake_worldgen::pipeline::Blocks,
    pos: (i32, i32),
) -> BTreeMap<[i32; 3], String> {
    chunk
        .block_entities
        .iter()
        .filter(|(p, _, _)| (p[0] >> 4, p[2] >> 4) == pos)
        .map(|(p, id, nbt)| (*p, tile(id, nbt)))
        .collect()
}

fn run(a: &[String]) -> Result<(), String> {
    let data = PathBuf::from(&a[1]);
    let seed: i64 = a[3].parse().map_err(|e| format!("seed: {e}"))?;
    let dim = a[4].as_str();
    let work = Path::new(&a[2]);
    let root = work.join(format!("world/dimensions/minecraft/{dim}"));
    let text = std::fs::read_to_string(&a[5]).map_err(|e| format!("{}: {e}", a[5]))?;
    let mut windows = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let p: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| -> Result<i32, String> {
            p.get(i)
                .and_then(|v| v.parse().ok())
                .ok_or(format!("окно: {line}"))
        };
        windows.push((p[0].to_owned(), n(1)?, n(2)?, n(3)?, n(4)?));
    }
    let wanted: BTreeSet<(i32, i32)> = windows
        .iter()
        .flat_map(|(_, x0, z0, x1, z1)| {
            (*x0..=*x1).flat_map(move |x| (*z0..=*z1).map(move |z| (x, z)))
        })
        .collect();

    let registries =
        chunkwake_data::registries::RegistryData::load(&data).map_err(|e| e.to_string())?;
    let biomes: HashMap<String, u32> = registries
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
    let (settings, stone, liquid) = match dim {
        "the_nether" => ("minecraft:nether", "minecraft:netherrack", "minecraft:lava"),
        "the_end" => ("minecraft:end", "minecraft:end_stone", "minecraft:air"),
        _ => ("minecraft:overworld", "minecraft:stone", "minecraft:water"),
    };
    let mut noise = Generator::load_settings(&data, seed, None, settings)?;
    noise.bind_biomes(biomes.clone());
    // Мир выше шума: у Ада и Края `dimension_type` на 256 блоков.
    let (min_y, height) = (noise.min_y, noise.height.max(256) as usize);
    let blocks = chunkwake_data::world::Blocks::load(&data).map_err(|e| e.to_string())?;
    let state = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
    let noise = std::sync::Arc::new(noise);
    let build = || {
        use chunkwake_worldgen::pipeline::Overworld;
        Overworld::new_for(noise.clone(), &state, &biomes, stone, liquid)?
            .with_world_height(height as i32)
            .with_features(&data, &blocks.states(), &state, &biomes)
    };
    let world = build()?;
    let path = work.join("order.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let order: Vec<(i32, i32)> = text
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p.first() == Some(&dim))
                .then(|| Some((p.get(1)?.parse().ok()?, p.get(2)?.parse().ok()?)))?
        })
        .collect();
    if let Ok(list) = std::env::var("CHUNKWAKE_TRACE_CHUNKS") {
        let mut chunks = BTreeSet::new();
        for item in list.split_whitespace() {
            let (x, z) = item.split_once(',').ok_or("нужны x,z")?;
            let at = |v: &str| v.parse::<i32>().map_err(|e| e.to_string());
            chunks.insert((at(x)?, at(z)?));
        }
        for (x, z) in connected(&order, &chunks) {
            world.predecorate(x, z);
        }
        return Ok(());
    }
    let names = FileNames {
        blocks: &blocks,
        biomes: &biomes,
        by_id: biomes.iter().map(|(k, v)| (*v, k.clone())).collect(),
    };
    let version = std::fs::read_to_string(data.join("version.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["world_version"].as_i64())
        .ok_or("version.json: нет world_version")?;
    let format = Format {
        data_version: version as i32,
        min_section: min_y / 16,
    };
    let template =
        ChunkColumn::from_blocks(&vec![0u32; height * 256], 0, 15, 7, dim == "overworld");
    let short = |id: u32| {
        names.block_name(id).map_or("?".to_owned(), |(n, props)| {
            let base = n.trim_start_matches("minecraft:");
            if props.is_empty() {
                return base.to_owned();
            }
            let text: Vec<_> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{base}[{}]", text.join(","))
        })
    };
    // Растёкшаяся жидкость: у ванили её двигает `postProcessGeneration`, у нас сервер.
    let flowing = |id: u32| {
        names
            .block_name(id)
            .is_some_and(|(_, props)| props.iter().any(|(k, v)| *k == "level" && *v != "0"))
    };

    if let Some(path) = a.get(6) {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let mut wrong = Vec::new();
        let mut count = 0;
        for line in text.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            let [kind, name, x, z] = p.as_slice() else {
                continue;
            };
            let ours = match *kind {
                "structure" => world.locate_structure(name, [0, 64, 0], &Default::default()),
                _ => world.locate_biome(name, [0, 64, 0]),
            };
            count += 1;
            let theirs = [x.parse::<i32>().unwrap_or(0), z.parse::<i32>().unwrap_or(0)];
            if ours.map(|p| [p[0], p[2]]) != Some(theirs) {
                wrong.push(format!("{kind} {name}: ваниль {theirs:?}, наше {ours:?}"));
            }
        }
        println!("{}", json!({"locate": count, "wrong": wrong}));
    }

    let vanilla = load(&root, "region", &wanted)?;
    let vanilla_entities = load(&root, "entities", &wanted)?;
    let column: Option<[i32; 4]> = std::env::var("CHUNKWAKE_COLUMN").ok().and_then(|v| {
        let v: Vec<i32> = v.split(',').filter_map(|p| p.parse().ok()).collect();
        v.try_into().ok()
    });
    // `CHUNKWAKE_DIFFS=1`: каждый отличающийся блок отдельной строкой.
    let every = std::env::var_os("CHUNKWAKE_DIFFS").is_some();
    // Декорация в порядке ванили. Чанк, у которого декорированы все соседи,
    // больше никто не изменит: он сразу забирается, и память не растёт.
    let mut decorated: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut ready: HashMap<(i32, i32), Ours> = HashMap::new();
    for (cx, cz) in connected(&order, &wanted) {
        world.predecorate(cx, cz);
        decorated.insert((cx, cz));
        for p in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz))) {
            let around = |r: (i32, i32)| {
                (-1..=1).all(|dx| (-1..=1).all(|dz| decorated.contains(&(r.0 + dx, r.1 + dz))))
            };
            if wanted.contains(&p)
                && !ready.contains_key(&p)
                && around(p)
                && let Some(c) = world.chunk(p.0, p.1)
            {
                let mut states: Vec<u16> = c.states.iter().map(|&s| s as u16).collect();
                states.resize(height * 256, 0);
                ready.insert(
                    p,
                    Ours {
                        states,
                        biomes: c.biomes.clone(),
                        tiles: our_tiles(&c, p),
                        mobs: c.entities.iter().filter_map(entity).collect(),
                    },
                );
            }
        }
    }
    let mut done: BTreeSet<(i32, i32)> = BTreeSet::new();
    for (name, x0, z0, x1, z1) in windows {
        let (mut chunks, mut missing, mut flows, mut bad, mut biome_bad) =
            (0, 0, 0usize, 0usize, 0usize);
        let mut pairs: BTreeMap<(u32, u32), (usize, [i32; 3])> = BTreeMap::new();
        let mut biome_pairs: BTreeMap<(u32, u32), (usize, [i32; 3])> = BTreeMap::new();
        let mut tiles = Vec::new();
        let mut mobs = Vec::new();
        let (mut tiles_seen, mut mobs_seen) = (0, 0);
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                // Окна перекрываются, а чанк генератор отдаёт один раз.
                if !done.insert((cx, cz)) {
                    continue;
                }
                let full = |n: &&Compound| {
                    n.get("status").or(n.get("Status")).and_then(|s| s.as_str())
                        == Some("minecraft:full")
                };
                let (Some(root), Some(ours)) =
                    (vanilla.get(&(cx, cz)).filter(full), ready.remove(&(cx, cz)))
                else {
                    missing += 1;
                    continue;
                };
                let (theirs, _) = anvil::chunk_from_nbt(root, &template, format, &names)?;
                chunks += 1;
                if let Some([x, z, y0, y1]) = column
                    && (x >> 4, z >> 4) == (cx, cz)
                {
                    let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
                    for y in (y0..=y1).rev() {
                        let i = (y - min_y) as usize;
                        println!(
                            "{y:>4} {} | {}",
                            short(ours.states[(i * 16 + lz) * 16 + lx].into()),
                            short(theirs.block(lx, i, lz))
                        );
                    }
                }
                for y in 0..height {
                    for z in 0..16 {
                        for x in 0..16 {
                            let p = theirs.block(x, y, z);
                            let o = u32::from(ours.states[(y * 16 + z) * 16 + x]);
                            if p != o {
                                if flowing(p) {
                                    flows += 1;
                                    continue;
                                }
                                bad += 1;
                                let at = [cx * 16 + x as i32, min_y + y as i32, cz * 16 + z as i32];
                                if every {
                                    eprintln!("diff {at:?} {} | {}", short(o), short(p));
                                }
                                pairs.entry((o, p)).or_insert((0, at)).0 += 1;
                            }
                        }
                    }
                }
                if let Some(cells) = &ours.biomes {
                    let ours = world.generator().block_biomes(cx, cz, cells);
                    for (sy, (ours, theirs)) in ours.iter().zip(&theirs.sections).enumerate() {
                        if *ours == theirs.biome {
                            continue;
                        }
                        for i in 0..4096 {
                            let (b, v) = (ours.get(i), theirs.biome.get(i));
                            if v != b {
                                biome_bad += 1;
                                let at = [
                                    cx * 16 + (i % 16) as i32,
                                    min_y + (sy * 16 + i / 256) as i32,
                                    cz * 16 + (i / 16 % 16) as i32,
                                ];
                                biome_pairs.entry((b, v)).or_insert((0, at)).0 += 1;
                            }
                        }
                    }
                }
                let list = |c: &ChunkColumn| -> BTreeMap<[i32; 3], String> {
                    c.block_entities
                        .iter()
                        .map(|(p, be)| (*p, tile(&be.id, &be.nbt)))
                        .collect()
                };
                let listed = list(&theirs);
                let keys: BTreeSet<_> = listed.keys().chain(ours.tiles.keys()).copied().collect();
                for p in keys {
                    tiles_seen += 1;
                    if listed.get(&p) != ours.tiles.get(&p) {
                        tiles.push(json!([p, ours.tiles.get(&p), listed.get(&p)]));
                    }
                }
                let theirs = entities(vanilla_entities.get(&(cx, cz)));
                mobs_seen += theirs.len();
                for e in theirs.difference(&ours.mobs) {
                    mobs.push(format!("нет: {e}"));
                }
                for e in ours.mobs.difference(&theirs) {
                    mobs.push(format!("лишнее: {e}"));
                }
            }
        }
        let mut top: Vec<_> = pairs.into_iter().collect();
        top.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
        let top: Vec<_> = top
            .into_iter()
            .take(40)
            .map(|((o, v), (n, at))| json!([n, short(o), short(v), at]))
            .collect();
        let biome_name = |id: u32| names.by_id.get(&id).cloned().unwrap_or_default();
        let biome_top: Vec<_> = biome_pairs
            .into_iter()
            .map(|((o, v), (n, at))| json!([n, biome_name(o), biome_name(v), at]))
            .collect();
        println!(
            "{}",
            json!({
                "window": name, "chunks": chunks, "missing": missing,
                "flows": flows,  "blocks": bad, "pairs": top, "biomes": biome_bad,
                "biome_pairs": biome_top, "tiles_seen": tiles_seen, "tiles": tiles,
                "mobs_seen": mobs_seen, "mobs": mobs,
            })
        );
    }
    Ok(())
}
