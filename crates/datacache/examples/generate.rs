//! Кэш ванильных данных отдельно от сборки: `generate <java> <server.jar> <каталог>`.
//!
//! Нужен при переходе на новую версию: данные двух версий лежат рядом, и их
//! можно сравнить, не трогая кэш работающего сервера.

use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 {
        eprintln!("generate <java> <server.jar> <каталог>");
        std::process::exit(2);
    }
    let jar = Path::new(&a[2]);
    let text = chunkwake_datacache::version_json(jar).unwrap();
    let version: serde_json::Value = serde_json::from_str(&text).unwrap();
    let name = version["name"].as_str().unwrap();
    let dir = chunkwake_datacache::ensure_generated_with(
        Path::new(&a[1]),
        jar,
        name,
        Path::new(&a[3]),
        &|line| println!("{line}"),
    )
    .unwrap();
    std::fs::write(dir.join("version.json"), text).unwrap();
    println!("{}", dir.display());
}
