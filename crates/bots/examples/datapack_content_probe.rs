//! Игровые данные датапака мира и компоненты результата крафта.
//!
//! Пак лежит в `scripts/probe_datapack`, `live_probe.sh` кладёт его в мир:
//! `DATAPACK=scripts/probe_datapack OPS=boater … datapack_content_probe {addr} {packets}`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_click: i32,
    sb_place: i32,
    cb_chat: i32,
    chat: String,
    seq: i32,
    book: Vec<(i32, u8)>,
}

fn flatten(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(serde_json::Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(serde_json::Value::as_array) {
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
            if id != self.cb_chat {
                continue;
            }
            let mut r = Reader::new(&body);
            if let Ok(component) = text::read_component(&mut r) {
                self.chat.push_str(&flatten(&component));
                self.chat.push(' ');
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
            if let Event::RecipeBookAdd { entries, .. } = ev {
                self.book.extend(entries);
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(350).await;
    }

    async fn data(&mut self, query: &str) -> String {
        self.pump(120).await;
        self.chat.clear();
        self.cmd(&format!("data get entity {query}")).await;
        if self.chat.trim().is_empty() {
            self.pump(250).await;
            self.cmd(&format!("data get entity {query}")).await;
        }
        self.chat.clone()
    }

    async fn place(&mut self, window: i32, display: i32) {
        let mut w = self.packet(self.sb_place);
        w.var_int(window).var_int(display).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(500).await;
    }

    async fn click(&mut self, window: i32, slot: u16) {
        self.seq += 1;
        let mut w = self.packet(self.sb_click);
        w.var_int(window)
            .var_int(self.seq)
            .u16(slot)
            .u8(0)
            .var_int(0)
            .var_int(0)
            .bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
    }

    async fn give_recipe(&mut self, id: &str) -> i32 {
        self.cmd(&format!("recipe take @s {id}")).await;
        self.book.clear();
        self.cmd(&format!("recipe give @s {id}")).await;
        self.book.last().map(|e| e.0).expect("рецепт не выдан")
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_chat = cb("system_chat");
    c.capture_also = vec![cb_chat];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_click: sb("container_click"),
        sb_place: sb("place_recipe"),
        cb_chat,
        chat: String::new(),
        seq: 0,
        book: Vec::new(),
    };
    p.pump(2000).await;

    p.cmd("gamemode survival").await;
    p.cmd("clear @s").await;

    // Рецепт пака: тег пака в ингредиенте, имя у результата.
    p.cmd("give @s minecraft:sponge 1").await;
    // Губка выдала достижение `probe:first`: лут, рецепт и функцию.
    // Первое обращение разбирает все достижения: отладочной сборке нужно время.
    let mut inventory = String::new();
    for _ in 0..12 {
        p.pump(500).await;
        inventory = p.data("@s Inventory").await;
        if inventory.contains("minecraft:diamond") {
            break;
        }
    }
    assert!(
        inventory.contains("count:3") && inventory.contains("minecraft:diamond"),
        "нет награды loot: {inventory}"
    );
    let tags = p.data("@s Tags").await;
    assert!(
        tags.contains("greeted"),
        "функция награды не выполнена: {tags}"
    );
    println!("advancement rewards from the datapack ok");

    let display = p.give_recipe("probe:gem").await;
    p.place(0, display).await;
    p.click(0, 0).await;
    p.click(0, 40).await;
    let inventory = p.data("@s Inventory").await;
    assert!(
        inventory.contains("minecraft:emerald") && inventory.contains("Самоцвет"),
        "результат рецепта пака: {inventory}"
    );
    println!("datapack recipe with result components ok");

    // Ванильное рагу: эффект цветка лежит в компонентах результата.
    p.cmd("clear @s").await;
    for item in ["bowl", "brown_mushroom", "red_mushroom", "poppy"] {
        p.cmd(&format!("give @s minecraft:{item} 1")).await;
    }
    let display = p.give_recipe("minecraft:suspicious_stew_from_poppy").await;
    p.place(0, display).await;
    p.click(0, 0).await;
    p.click(0, 40).await;
    let inventory = p.data("@s Inventory").await;
    assert!(
        inventory.contains("minecraft:suspicious_stew") && inventory.contains("night_vision"),
        "рагу без эффекта: {inventory}"
    );
    println!("crafted suspicious stew keeps its effect ok");
    println!("datapack_content_probe: ok");
}
