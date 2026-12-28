//! Физика бота против настоящего клиента, тик за тиком.
//!
//! Записи делает `scripts/real_client/walk.py`: клиент 26.4.1 на ванильном
//! сервере. Без данных ванили (`CHUNKWAKE_DATA`) проверка пропускается.

use chunkwake_bots::body::{Attribute, Body, Keys, Pose};
use chunkwake_bots::terrain::{BlockBook, Terrain};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Наибольшее расхождение места и скорости, блоков.
const TOLERANCE: f64 = 1.0e-9;

struct Row {
    pos: [f64; 3],
    vel: [f64; 3],
    /// На земле, упёрся, бежит, плывёт, присел, летит.
    flags: [bool; 6],
    pose: Pose,
}

fn numbers<T: std::str::FromStr>(text: &str) -> Vec<T> {
    text.split(' ').filter_map(|v| v.parse().ok()).collect()
}

fn row(text: &str) -> Row {
    let parts: Vec<&str> = text.split(' ').collect();
    let of = |from: usize| std::array::from_fn(|i| parts[from + i].parse().expect("число"));
    let flags = parts[6].as_bytes();
    Row {
        pos: of(0),
        vel: of(3),
        flags: std::array::from_fn(|i| flags[i] == b'1'),
        pose: match parts[7] {
            "STANDING" => Pose::Standing,
            "CROUCHING" => Pose::Crouching,
            "SWIMMING" => Pose::Swimming,
            other => panic!("поза {other}"),
        },
    }
}

/// Первое расхождение, если есть.
fn replay(book: &Arc<BlockBook>, text: &str) -> Result<usize, String> {
    let mut world = Terrain::new(Arc::clone(book));
    let (mut keys, mut rows, mut cells) = (Vec::new(), Vec::new(), Vec::new());
    let mut area = Vec::<i32>::new();
    let mut body = Body::new([0.0; 3]);
    for line in text.lines() {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "route" => {
                for leg in rest.split(';') {
                    let p: Vec<&str> = leg.split(' ').collect();
                    let look = |i: usize| p[i].parse::<f32>().expect("угол");
                    let one = Keys::parse(p[1], look(2), look(3));
                    keys.extend(vec![one; p[0].parse().expect("тики")]);
                }
            }
            "area" => area = numbers(rest),
            "cell" => {
                let (count, state) = rest.split_once(' ').expect("клетки");
                let id = book.find(state).expect("состояние");
                cells.extend(vec![id; count.parse().expect("число клеток")]);
            }
            "attribute" => {
                let (name, value) = rest.split_once(' ').expect("атрибут");
                let base = value.parse().expect("значение");
                let modifiers = Vec::new();
                body.attributes
                    .insert(name.to_owned(), Attribute { base, modifiers });
            }
            "effect" => {
                let (name, level) = rest.split_once(' ').expect("эффект");
                body.effects
                    .insert(name.to_owned(), level.parse().expect("уровень"));
            }
            "leather_boots" => body.leather_boots = true,
            "at" => rows.push(row(rest)),
            _ => {}
        }
    }
    for x in (area[0] - 32) >> 4..=(area[3] + 32) >> 4 {
        for z in (area[2] - 32) >> 4..=(area[5] + 64) >> 4 {
            world.open(x, z);
            // Плоский мир: под полосой и вокруг неё — трава на −61.
            for (dx, dz) in (0..256).map(|i| (i & 15, i >> 4)) {
                for y in area[1]..=-61 {
                    world.set([x * 16 + dx, y, z * 16 + dz], 1);
                }
            }
        }
    }
    let mut cells = cells.into_iter();
    for y in area[1]..=area[4] {
        for z in area[2]..=area[5] {
            for x in area[0]..=area[3] {
                world.set([x, y, z], cells.next().expect("клетка"));
            }
        }
    }
    let first = &rows[0];
    body.pos = first.pos;
    body.vel = first.vel;
    body.on_ground = first.flags[0];
    body.horizontal_collision = first.flags[1];
    body.pose = first.pose;
    body.abilities.may_fly = text.contains("# creative_flight");
    for (tick, want) in rows.iter().enumerate() {
        body.begin(&world);
        if tick == 0 {
            // Запись начата посреди тика: течение в неё уже вошло.
            body.vel = first.vel;
        }
        let flags = [
            body.on_ground,
            body.horizontal_collision,
            body.sprinting,
            body.swimming,
            body.crouching,
            body.abilities.flying,
        ];
        let off = (0..3)
            .map(|i| {
                (body.pos[i] - want.pos[i])
                    .abs()
                    .max((body.vel[i] - want.vel[i]).abs())
            })
            .fold(0.0, f64::max);
        if off > TOLERANCE || flags != want.flags || body.pose != want.pose {
            return Err(format!(
                "тик {tick} из {}, клавиши до него {:?}\n  клиент {:?} {:?} {:?} {:?}\n  бот    {:?} {:?} {flags:?} {:?}",
                rows.len(),
                tick.checked_sub(1).map(|i| keys[i]),
                want.pos,
                want.vel,
                want.flags,
                want.pose,
                body.pos,
                body.vel,
                body.pose,
            ));
        }
        if let Some(&keys) = keys.get(tick) {
            body.finish(&world, keys);
        }
    }
    Ok(rows.len())
}

#[test]
fn bot_moves_like_the_real_client() {
    let Some(root) = std::env::var_os("CHUNKWAKE_DATA").map(PathBuf::from) else {
        eprintln!("нет CHUNKWAKE_DATA — пропуск");
        return;
    };
    let book = BlockBook::load(&root).expect("данные ванили");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/walks");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("записи")
        .map(|f| f.expect("запись").path())
        .collect();
    files.sort();
    assert!(files.len() >= 25, "записей {}", files.len());
    let mut wrong = Vec::new();
    for file in files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let text = std::fs::read_to_string(&file).expect("запись");
        match replay(&book, &text) {
            Ok(ticks) => println!("{name}: {ticks} тиков совпали"),
            Err(why) => wrong.push(format!("{name}: {why}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
