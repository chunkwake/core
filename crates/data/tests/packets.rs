use chunkwake_data::packets::{Direction, PacketTable, State};

/// Версия игры — из общего файла, крейт протокола здесь не зависимость.
#[allow(dead_code)]
mod version {
    include!("../../protocol/src/version.rs");
}

const FIXTURE: &str = include_str!("fixtures/packets.json");

#[test]
fn parses_and_strips_namespace() {
    let t = PacketTable::parse(FIXTURE).unwrap();
    assert_eq!(
        t.id(
            State::Configuration,
            Direction::Clientbound,
            "finish_configuration"
        )
        .unwrap(),
        3
    );
    // Одинаковое имя в разных направлениях — разные записи.
    assert_eq!(
        t.id(State::Login, Direction::Clientbound, "key").unwrap(),
        1
    );
    assert_eq!(
        t.id(State::Login, Direction::Serverbound, "hello").unwrap(),
        0
    );
    assert!(t.id(State::Play, Direction::Clientbound, "login").is_err());
}

#[test]
fn hardcoded_ids_match_fixture() {
    PacketTable::parse(FIXTURE)
        .unwrap()
        .verify_hardcoded()
        .unwrap();
}

#[test]
fn mismatch_is_reported() {
    let broken = FIXTURE.replace(
        r#""minecraft:login_finished": { "protocol_id": 2 }"#,
        r#""minecraft:login_finished": { "protocol_id": 9 }"#,
    );
    let err = PacketTable::parse(&broken)
        .unwrap()
        .verify_hardcoded()
        .unwrap_err()
        .to_string();
    assert!(err.contains("login_finished"), "{err}");
}

/// Проверка на реальных данных: `CHUNKWAKE_PACKETS_JSON=.../reports/packets.json`
/// или кэш, который собрал `build.rs`. Без неё расхождение имён всплывает только
/// при запуске сервера.
#[test]
fn real_packets_json_if_available() {
    let path = match std::env::var_os("CHUNKWAKE_PACKETS_JSON") {
        Some(path) => std::path::PathBuf::from(path),
        None => std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/vanilla-cache")
            .join(version::MC_VERSION)
            .join("reports/packets.json"),
    };
    if !path.exists() {
        return;
    }
    let t = PacketTable::load(&path).unwrap();
    t.verify_hardcoded().unwrap();
    assert!(t.len() > 100);
}
