//! `/locate biome` без сервера: ответ и время поиска.
//!
//! `locate_probe <данные> <seed> <x> <y> <z> <биом>...`

use chunkwake_worldgen::Generator;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = std::path::PathBuf::from(&a[1]);
    let seed: i64 = a[2].parse().unwrap();
    let origin = [3, 4, 5].map(|i| a[i].parse::<i32>().unwrap());
    let generator = Generator::load_with_version(&data, seed, None).unwrap();
    for name in &a[6..] {
        let started = std::time::Instant::now();
        let found = generator.find_biome(name, origin, 6400);
        println!("{name}: {found:?}, {:?}", started.elapsed());
    }
}
