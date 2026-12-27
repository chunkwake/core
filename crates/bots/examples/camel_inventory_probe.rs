//! Horse/Camel inventory probe: `HorseInventoryMenu` slots 0 (saddle) and
//! 1 (body armor). Opens the menu by sneak-interacting, moves items in, and
//! checks the server-side `equipment` NBT.
//!
//! `camel_inventory_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const PICKUP: i32 = 0;
const QUICK_MOVE: i32 = 1;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_interact: i32,
    sb_click: i32,
    sb_close: i32,
    cb_chat: i32,
    cb_mount: i32,
    chat: String,
    mounts: Vec<(i32, i32, i32)>,
    /// `(entity_id, entity_type, pos)` из `add_entity`.
    entities: Vec<(i32, i32, [f64; 3])>,
    pos: Option<[f64; 3]>,
    camel_type: i32,
    horse_type: i32,
    seq: i32,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return s.to_owned();
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            out.push_str(&flatten(arg));
            out.push(' ');
        }
    }
    out
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_mount {
                let mut r = Reader::new(&body);
                if let (Ok(window), Ok(columns), Ok(entity)) =
                    (r.var_int(), r.var_int(), r.var_int())
                {
                    self.mounts.push((window, columns, entity));
                }
            } else if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&flatten(&component));
                    self.chat.push('\n');
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let ev = match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(ev)) => ev,
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            };
            match ev {
                Event::EntitySpawned {
                    entity_id,
                    kind,
                    pos,
                    ..
                } => self.entities.push((entity_id, kind, pos)),
                Event::Position(pos) => self.pos = Some(pos),
                _ => {}
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn interact(&mut self, entity: i32, sneaking: bool) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(sneaking);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn click(&mut self, window: i32, slot: u16, mode: i32) {
        self.seq += 1;
        let mut w = self.packet(self.sb_click);
        w.var_int(window)
            .var_int(self.seq)
            .u16(slot)
            .u8(0)
            .var_int(mode)
            .var_int(0)
            .bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(2000).await;
    }

    async fn close(&mut self, window: i32) {
        let mut w = self.packet(self.sb_close);
        w.var_int(window);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(2000).await;
    }

    async fn data(&mut self, query: &str) -> String {
        self.pump(100).await;
        self.chat.clear();
        let mut w = self.packet(self.sb_command);
        w.string(&format!("data get entity {query}"));
        self.c.send_raw(&w.buf).await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while self.chat.trim().is_empty() && tokio::time::Instant::now() < deadline {
            self.pump(100).await;
        }
        std::mem::take(&mut self.chat)
    }

    /// Открывает инвентарь животного и возвращает `(window, columns)`.
    async fn open_mount(&mut self, entity: i32) -> (i32, i32) {
        self.wait_chunks_quiet().await;
        self.mounts.clear();
        self.interact(entity, true).await;
        for _ in 0..60 {
            self.pump(200).await;
            if let Some((window, columns, _)) =
                self.mounts.iter().copied().find(|(_, _, e)| *e == entity)
            {
                return (window, columns);
            }
        }
        panic!("mount_screen_open не пришёл для {entity}")
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let type_id = |name: &str| {
        reg["minecraft:entity_type"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let camel_type = type_id("minecraft:camel");
    let horse_type = type_id("minecraft:horse");
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_chat = cb("system_chat");
    let cb_mount = cb("mount_screen_open");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_select: sb("set_carried_item"),
        sb_interact: sb("interact"),
        sb_click: sb("container_click"),
        sb_close: sb("container_close"),
        cb_chat,
        cb_mount,
        chat: String::new(),
        mounts: Vec::new(),
        entities: Vec::new(),
        pos: None,
        camel_type,
        horse_type,
        seq: 0,
    };
    p.c.capture_also = vec![cb_chat, cb_mount];
    p.pump(2000).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        "execute at @s run fill ~-10 ~-1 ~-10 ~10 ~-1 ~10 minecraft:stone".to_string(),
        "execute at @s run fill ~-10 ~ ~-10 ~10 ~6 ~10 minecraft:air".to_string(),
    ] {
        p.cmd(&line).await;
    }
    // Дать серверу закончить стриминг чанков, иначе spawn-события теряются.
    p.pump(8000).await;
    p.c.confirm_loaded().await.unwrap();
    p.cmd("item replace entity @s hotbar.0 with minecraft:saddle")
        .await;
    p.select(0).await;
    p.entities.clear();
    p.cmd("summon minecraft:camel ~3 ~ ~ {NoAI:1b,PersistenceRequired:1b}")
        .await;
    p.pump(1000).await;
    let camel = p
        .camel_entity()
        .await
        .unwrap_or_else(|| panic!("верблюд не найден: {:?}", p.entities));
    p.entities.clear();
    p.cmd("summon minecraft:horse ~-3 ~ ~ {NoAI:1b,PersistenceRequired:1b,Tame:1b}")
        .await;
    p.pump(1000).await;
    let horse = p
        .horse_entity()
        .await
        .unwrap_or_else(|| panic!("лошадь не найдена"));
    let (window, columns) = p.open_mount(camel).await;
    assert_eq!(columns, 0, "у верблюда не должно быть сундука");
    // hotbar.0 в окне без сундука — слот 2 + 27 = 29.
    p.click(window, 29, PICKUP).await;
    p.click(window, 0, PICKUP).await;
    p.close(window).await;
    let eq = p.data("@e[type=minecraft:camel,limit=1] equipment").await;
    assert!(eq.contains("minecraft:saddle"), "седло не надето: {eq}");
    println!("camel inventory saddle ok");

    // Броня лошади в слот 1 верблюда не проходит.
    p.cmd("item replace entity @s hotbar.0 with minecraft:diamond_horse_armor")
        .await;
    p.select(0).await;
    let (window, _) = p.open_mount(camel).await;
    p.click(window, 29, PICKUP).await;
    p.click(window, 1, PICKUP).await;
    p.close(window).await;
    let eq = p.data("@e[type=minecraft:camel,limit=1] equipment").await;
    assert!(
        !eq.contains("minecraft:diamond_horse_armor"),
        "верблюд не должен носить лошадиную броню: {eq}"
    );
    println!("camel rejects horse armor ok");

    // Лошадь: shift-клик из инвентаря кладёт седло в 0, броню в 1.
    p.cmd("item replace entity @s hotbar.0 with minecraft:saddle")
        .await;
    p.select(0).await;
    let (window, _) = p.open_mount(horse).await;
    p.click(window, 29, QUICK_MOVE).await;
    p.cmd("item replace entity @s hotbar.0 with minecraft:diamond_horse_armor")
        .await;
    p.select(0).await;
    p.click(window, 29, QUICK_MOVE).await;
    p.close(window).await;
    let eq = p.data("@e[type=minecraft:horse,limit=1] equipment").await;
    assert!(eq.contains("minecraft:saddle"), "седло не надето: {eq}");
    assert!(
        eq.contains("minecraft:diamond_horse_armor"),
        "броня не надета: {eq}"
    );
    println!("horse inventory saddle and armor ok");
    println!("camel_inventory_probe: ok");
}

impl Probe {
    /// Ждёт, пока сервер закончит стриминг чанков (иначе interact стоит в очереди).
    async fn wait_chunks_quiet(&mut self) {
        let mut last = self.c.chunks_in;
        let mut quiet = 0;
        for _ in 0..120 {
            self.pump(500).await;
            if self.c.chunks_in == last {
                quiet += 1;
                if quiet >= 3 {
                    return;
                }
            } else {
                last = self.c.chunks_in;
                quiet = 0;
            }
        }
    }

    async fn camel_entity(&mut self) -> Option<i32> {
        self.find_entity(self.camel_type).await
    }

    async fn horse_entity(&mut self) -> Option<i32> {
        self.find_entity(self.horse_type).await
    }

    /// Ждёт `add_entity` нужного вида.
    async fn find_entity(&mut self, kind: i32) -> Option<i32> {
        for _ in 0..150 {
            if let Some(found) = self.nearest(kind) {
                return Some(found);
            }
            self.pump(100).await;
        }
        None
    }

    fn nearest(&self, kind: i32) -> Option<i32> {
        let at = self.pos?;
        self.entities
            .iter()
            .filter(|(_, k, _)| *k == kind)
            .min_by(|a, b| {
                let d =
                    |p: [f64; 3]| -> f64 { (0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f64>() };
                d(a.2).total_cmp(&d(b.2))
            })
            .filter(|(_, _, p)| (0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f64>() < 24.0 * 24.0)
            .map(|(id, _, _)| *id)
    }
}
