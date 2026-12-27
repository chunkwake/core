//! `/datapack create|list|enable|disable`.
//!
//! `datapack_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::path::Path;
use std::time::Duration;

const PACK: &str = "chunkwake_probe_pack";

/// Датапаки мира, поднятого `scripts/live_probe.sh`. Умолчания нет нарочно:
/// проба удаляет файлы, а чужой мир трогать нельзя.
fn dir() -> std::path::PathBuf {
    let live = std::env::var("LIVE_DIR").expect("нужен LIVE_DIR: запуск через live_probe.sh");
    Path::new(&live).join("world/datapacks")
}

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    chat: String,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&text::plain_text(&component));
                    self.chat.push('\n');
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        self.chat.clear();
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(350).await;
    }
}

fn enabled() -> Vec<String> {
    let path = dir().join(".chunkwake-enabled.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat,
        chat: String::new(),
    };
    p.c.capture_also = vec![cb_chat];
    p.pump(2000).await;

    // Чистим следы прошлого прогона.
    let pack_dir = dir().join(PACK);
    let _ = std::fs::remove_dir_all(&pack_dir);
    let _ = std::fs::remove_file(dir().join(".chunkwake-enabled.json"));

    p.cmd(&format!("datapack create {PACK} Probe pack")).await;
    assert!(
        pack_dir.join("pack.mcmeta").is_file(),
        "пак не создан: {}",
        p.chat
    );
    let meta = std::fs::read_to_string(pack_dir.join("pack.mcmeta")).unwrap();
    assert!(meta.contains("Probe pack"), "описание не записано: {meta}");
    println!("datapack create ok");

    p.cmd("datapack list available").await;
    assert!(
        p.chat.contains(PACK),
        "list available не видит пак: {}",
        p.chat
    );
    println!("datapack list available ok");

    p.cmd(&format!("datapack disable file/{PACK}")).await;
    assert!(!enabled().iter().any(|n| n == PACK), "disable не записан");
    p.cmd("datapack list enabled").await;
    assert!(!p.chat.contains(PACK), "disable не применился: {}", p.chat);
    println!("datapack disable ok");

    p.cmd(&format!("datapack enable file/{PACK}")).await;
    assert!(enabled().iter().any(|n| n == PACK), "enable не записан");
    p.cmd("datapack list enabled").await;
    assert!(p.chat.contains(PACK), "enable не применился: {}", p.chat);
    println!("datapack enable ok");

    // Возвращаем исходное состояние: без файла включены все паки.
    let _ = std::fs::remove_dir_all(&pack_dir);
    let _ = std::fs::remove_file(dir().join(".chunkwake-enabled.json"));
    println!("datapack_probe: ok");
}
