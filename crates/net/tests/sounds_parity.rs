//! Все звуки в исходниках есть в реестре ванили.
//!
//! Неизвестное имя клиент молча пропускает, и опечатка живёт годами. Оракул —
//! `reports/registries.json` из кэша данных; без него тест пропускается, как
//! `packets_parity`.

use std::path::{Path, PathBuf};

const GROUPS: [&str; 7] = [
    "ambient.", "block.", "enchant.", "entity.", "event.", "item.", "weather.",
];
/// Начала имён, которые код дописывает сам, и выдуманные имена из тестов.
const PARTIAL: [&str; 1] = ["block.a.fall"];

fn registry() -> Option<serde_json::Value> {
    let data = std::env::var("CHUNKWAKE_DATA").map(PathBuf::from).ok();
    let cache = Path::new("../../target/vanilla-cache").join(chunkwake_protocol::MC_VERSION);
    let dir = data.into_iter().chain([cache]);
    let mut files = dir.map(|d| d.join("reports/registries.json"));
    let text = files.find_map(|file| std::fs::read_to_string(file).ok())?;
    serde_json::from_str(&text).ok()
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Имена звуков из литералов: точка внутри, без подстановок и не обрывок.
fn sounds(text: &str) -> impl Iterator<Item = &str> {
    text.split("\"minecraft:").skip(1).filter_map(|rest| {
        let name = rest.split('"').next()?;
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._".contains(c);
        let whole = name.chars().all(plain) && !name.ends_with(['.', '_']);
        let group = GROUPS.iter().any(|g| name.starts_with(g));
        (whole && group && name.matches('.').count() > 1 && !PARTIAL.contains(&name))
            .then_some(name)
    })
}

/// Урон и смерть слышны у каждого вида, взрослого и детёныша.
#[test]
fn every_mob_has_a_voice() {
    use chunkwake_mobs::{Mob, Species};
    let Some(registry) = registry() else {
        eprintln!("нет reports/registries.json — пропуск");
        return;
    };
    let known = &registry["minecraft:sound_event"]["entries"];
    let mut missing = std::collections::BTreeSet::new();
    for species in Species::ALL {
        // Кристалл не живой: голоса у него нет.
        if species == Species::EndCrystal {
            continue;
        }
        let mut mob = Mob::new(species, [0.5, 64.0, 0.5], 1);
        for age in [0, -24_000] {
            mob.age = age;
            for kind in ["hurt", "death"] {
                let sound = mob.sound(kind);
                if known.get(&sound).is_none() {
                    missing.insert(sound);
                }
            }
        }
    }
    assert!(missing.is_empty(), "нет в реестре: {missing:#?}");
}

#[test]
fn every_sound_in_the_sources_exists() {
    let Some(registry) = registry() else {
        eprintln!("нет reports/registries.json — пропуск");
        return;
    };
    let known = &registry["minecraft:sound_event"]["entries"];
    let mut files = Vec::new();
    for name in ["net", "mechanics", "mobs", "server"] {
        sources(&Path::new("..").join(name).join("src"), &mut files);
    }
    let (mut checked, mut missing) = (0, Vec::new());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for name in sounds(&text) {
            checked += 1;
            if known.get(format!("minecraft:{name}")).is_none() {
                missing.push(format!("{}: {name}", file.display()));
            }
        }
    }
    assert!(checked > 300, "литералы звуков не найдены: {checked}");
    assert!(missing.is_empty(), "нет в реестре: {missing:#?}");
}
