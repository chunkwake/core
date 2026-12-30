//! Окна, которые открывает плагин: верстак, наковальня из `MenuType`,
//! торговец без сущности, чужой инвентарь, сундук, меню поверх меню.
//! Плагинная половина — `WindowsCheck` в `java/event-probe`.
//!
//! `windows_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    table: PacketTable,
    cb_chat: i32,
    cb_open: i32,
    cb_close: i32,
    cb_block: i32,
    /// Состояние клетки над сеном из последнего `block_update`.
    block: Option<i32>,
    chat: String,
    /// Последнее окно: номер, меню, заголовок.
    window: Option<(i32, i32, String)>,
    /// Сколько окон открыл сервер.
    opened: u32,
    bad: u32,
    total: u32,
}

impl Probe {
    fn packet(&self, name: &str) -> Writer {
        let id = self
            .table
            .id(State::Play, Direction::Serverbound, name)
            .unwrap();
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    async fn pump(&mut self, ms: u64) {
        let end = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(end, self.c.next_event()).await {}
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.cb_chat
                && let Ok(v) = text::read_component(&mut r)
            {
                self.chat.push_str(&v.to_string());
            } else if id == self.cb_open {
                let (window, menu) = (r.var_int().unwrap(), r.var_int().unwrap());
                let title = text::read_component(&mut r).unwrap().to_string();
                self.window = Some((window, menu, title));
                self.opened += 1;
            } else if id == self.cb_block {
                if r.i64().unwrap() == (202 << 38 | 203 << 12 | 101) {
                    self.block = r.var_int().ok();
                }
            } else if id == self.cb_close {
                self.window = None;
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet("chat_command");
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    async fn plugin(&mut self, what: &str) {
        self.cmd(&format!("eventprobe win {what}")).await;
    }

    async fn click(&mut self, slot: i16, button: u8, mode: i32) {
        let window = self.window.as_ref().map_or(0, |w| w.0);
        let mut w = self.packet("container_click");
        w.var_int(window).var_int(0);
        w.buf.extend_from_slice(&slot.to_be_bytes());
        w.buf.push(button);
        w.var_int(mode).var_int(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(200).await;
    }

    /// Правый щелчок по верхней грани блока.
    async fn use_on(&mut self, [x, y, z]: [i64; 3], sequence: i32) {
        let mut w = self.packet("use_item_on");
        w.var_int(0)
            .i64((x & 0x3FF_FFFF) << 38 | (z & 0x3FF_FFFF) << 12 | (y & 0xFFF))
            .var_int(1)
            .f32(0.5)
            .f32(1.0)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(sequence);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    /// Последнее состояние клетки 202 101 203 у клиента — воздух.
    fn check_air(&mut self, what: &str) {
        let ok = self.block == Some(0);
        self.check(what, ok);
    }

    async fn close(&mut self) {
        if let Some((window, ..)) = self.window.take() {
            let mut w = self.packet("container_close");
            w.var_int(window);
            self.c.send_raw(&w.buf).await.unwrap();
            self.pump(200).await;
        }
    }

    fn check(&mut self, what: &str, ok: bool) {
        self.total += 1;
        self.bad += u32::from(!ok);
        println!("{} {what}", if ok { "ok" } else { "BAD" });
        if !ok {
            println!("   окно: {:?}", self.window);
        }
    }

    /// Окно с таким меню и таким словом в заголовке.
    fn shown(&mut self, what: &str, menu: i32, title: &str) {
        let ok = self
            .window
            .as_ref()
            .is_some_and(|w| w.1 == menu && w.2.contains(title));
        self.check(what, ok);
    }

    /// Предмет в инвентаре бота.
    async fn has(&mut self, what: &str, slots: &str, item: &str, want: bool) {
        let word = format!("yes{}", self.total);
        self.chat.clear();
        self.cmd(&format!(
            "execute if items entity @s {slots} minecraft:{item} run tellraw @s \"{word}\""
        ))
        .await;
        let ok = self.chat.contains(&word) == want;
        self.check(what, ok);
    }
}

/// `BuiltInRegistries.MENU`.
const GENERIC_9X1: i32 = 0;
const GENERIC_9X2: i32 = 1;
const GENERIC_9X3: i32 = 2;
const GENERIC_9X5: i32 = 4;
const ANVIL: i32 = 9;
const CRAFTING: i32 = 13;
const MERCHANT: i32 = 20;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let id = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let (cb_chat, cb_open, cb_close) =
        (id("system_chat"), id("open_screen"), id("container_close"));
    let cb_block = id("block_update");
    let mut other = Client::connect(
        &a[1],
        "probe2",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    while !matches!(other.next_event().await.unwrap(), Event::Position(_)) {}
    tokio::spawn(async move { while other.next_event().await.is_ok() {} });
    let mut c = Client::connect(
        &a[1],
        "probe",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    while !matches!(c.next_event().await.unwrap(), Event::Position(_)) {}
    c.capture_also = vec![cb_chat, cb_open, cb_close, cb_block];
    let mut p = Probe {
        c,
        table,
        cb_chat,
        cb_open,
        cb_close,
        cb_block,
        block: None,
        chat: String::new(),
        window: None,
        opened: 0,
        bad: 0,
        total: 0,
    };
    p.pump(1500).await;
    p.cmd("clear @s").await;

    p.cmd("item replace entity @s hotbar.0 with minecraft:oak_log 3")
        .await;
    p.plugin("workbench").await;
    p.shown("окно верстака", CRAFTING, "crafting");
    // Верстак: 0 — результат, 1..9 — сетка, 10..36 — рюкзак, 37.. — пояс.
    p.click(37, 0, 0).await;
    p.click(1, 0, 0).await;
    p.click(0, 0, 1).await;
    p.has(
        "доски из верстака без блока",
        "container.*",
        "oak_planks",
        true,
    )
    .await;
    p.close().await;

    p.plugin("anvil").await;
    p.shown("наковальня с заголовком плагина", ANVIL, "Кузня");
    p.close().await;

    p.cmd("clear @s").await;
    p.cmd("item replace entity @s hotbar.0 with minecraft:emerald 5")
        .await;
    p.plugin("merchant").await;
    p.shown("окно торговца", MERCHANT, "Лавка");
    let mut w = p.packet("select_trade");
    w.var_int(0);
    p.c.send_raw(&w.buf).await.unwrap();
    p.pump(200).await;
    p.plugin("paid").await;
    p.click(2, 0, 0).await;
    // 3..29 — рюкзак, 30.. — пояс.
    p.click(35, 0, 0).await;
    p.has("алмаз куплен", "container.*", "diamond", true).await;
    p.close().await;
    p.has("сдача вернулась", "container.*", "emerald", true)
        .await;
    p.plugin("sold").await;

    p.cmd("clear probe2").await;
    p.cmd("item replace entity probe2 hotbar.3 with minecraft:apple 4")
        .await;
    p.plugin("invsee probe2").await;
    p.shown("чужой инвентарь", GENERIC_9X5, "inventory");
    p.click(3, 0, 1).await;
    p.has(
        "предмет забран у другого игрока",
        "container.*",
        "apple",
        true,
    )
    .await;
    p.close().await;

    p.plugin("chest").await;
    p.shown("настоящий сундук", GENERIC_9X3, "chest");
    p.click(4, 0, 1).await;
    p.has("золото из сундука", "container.*", "gold_ingot", true)
        .await;
    p.close().await;

    // Сундук с меткой плагина открывает сам игрок, лут кладёт событие.
    p.cmd("clear @s").await;
    p.cmd("fill 197 99 197 205 99 205 stone").await;
    p.cmd("tp @s 201.5 100 201.5 0 30").await;
    p.pump(1200).await;
    p.cmd("fill 197 99 197 205 99 205 stone").await;
    p.plugin("mark").await;
    p.use_on([200, 100, 203], 1).await;
    p.shown("помеченный сундук", GENERIC_9X3, "chest");
    p.plugin("marked").await;
    p.click(13, 0, 1).await;
    p.has("лут из события", "container.*", "diamond", true)
        .await;
    p.close().await;

    // Постановка, которую плагин в событии заменил воздухом.
    p.cmd("clear @s").await;
    p.cmd("item replace entity @s hotbar.0 with minecraft:carved_pumpkin 2")
        .await;
    p.block = None;
    p.use_on([202, 100, 203], 2).await;
    p.check_air("клиенту сразу воздух");
    p.plugin("built").await;
    p.has(
        "тыква потрачена одна",
        "hotbar.0",
        "carved_pumpkin[count=1]",
        true,
    )
    .await;

    // Блок уже в мире во время события: метка в нём остаётся, отмена всё возвращает.
    p.cmd("item replace entity @s hotbar.0 with minecraft:barrel 1")
        .await;
    p.use_on([202, 99, 203], 3).await;
    p.cmd("setblock 203 99 203 grass_block").await;
    p.cmd("setblock 203 100 203 short_grass").await;
    p.cmd("item replace entity @s hotbar.0 with minecraft:tnt 1")
        .await;
    p.use_on([203, 100, 203], 4).await;
    p.plugin("placed").await;
    p.has("отменённый блок не потрачен", "hotbar.0", "tnt", true)
        .await;

    // Запрет ломать в другом мире: событие приходит с миром игрока.
    p.cmd("execute in minecraft:the_nether run forceload add -8 -8 8 8")
        .await;
    p.cmd("execute in minecraft:the_nether run fill -4 101 -4 4 104 4 air")
        .await;
    p.cmd("execute in minecraft:the_nether run fill -4 100 -4 4 100 4 stone")
        .await;
    p.cmd("execute in minecraft:the_nether run setblock 0 101 2 sponge")
        .await;
    p.cmd("execute in minecraft:the_nether run tp @s 0.5 101 0.5 0 30")
        .await;
    p.pump(2500).await;
    p.cmd("gamemode creative").await;
    let mut w = p.packet("player_action");
    w.var_int(0).i64(2 << 12 | 101).u8(1).var_int(5);
    p.c.send_raw(&w.buf).await.unwrap();
    p.pump(400).await;
    p.cmd("gamemode survival").await;
    p.cmd("item replace entity @s hotbar.0 with minecraft:diamond_pickaxe")
        .await;
    p.plugin("broken").await;
    p.pump(400).await;
    p.plugin("mined").await;

    p.opened = 0;
    p.plugin("menus").await;
    p.shown("второе меню", GENERIC_9X2, "Другой заголовок");
    let opened = p.opened;
    p.check("сервер открыл два окна", opened == 2);
    p.close().await;
    p.plugin("closed").await;
    p.shown("первое меню снова", GENERIC_9X1, "A");
    p.click(0, 0, 0).await;
    let closed = p.window.is_none();
    p.check("меню закрыто плагином из клика", closed);
    p.has(
        "предмет меню не вынести",
        "container.*",
        "netherite_ingot",
        false,
    )
    .await;
    p.plugin("clicked").await;
    p.plugin("alive").await;
    p.cmd("kill @s").await;
    p.plugin("died").await;
    p.plugin("done").await;
    println!("windows done {} bad {}", p.total, p.bad);
}
