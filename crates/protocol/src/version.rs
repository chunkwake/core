// Версия игры, под которую собрано ядро: `version.json` ванильного `server.jar`.
//
// Единственное место, где она прописана на стороне Rust. Файл подключает и
// `crates/data/build.rs` (через `include!`), поэтому здесь только константы.

/// `name`: версия Minecraft.
pub const MC_VERSION: &str = "26.4.1";
/// `protocol_version`: версия сетевого протокола.
pub const PROTOCOL_VERSION: i32 = 779;
/// `world_version`: `DataVersion` чанков, игроков и `level.dat`.
pub const DATA_VERSION: i32 = 5141;
