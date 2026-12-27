//! Shift-клики в окне торговли, торговля в приседе и голем против творческого.
//!
//! `trade_shift_probe <addr> <packets.json>`; работает и с `server.jar`.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

const AT: [i32; 3] = [40, 100, 40];

struct Probe {
    c: Client,
    table: PacketTable,
    chat: String,
    window: Option<i32>,
    mobs: Vec<(i32, i32)>,
    fails: u32,
}

impl Probe {
    fn packet(&self, name: &str) -> Writer {
        let mut w = Writer::new();
        w.var_int(
            self.table
                .id(State::Play, Direction::Serverbound, name)
                .unwrap(),
        );
        w
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(ev)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            match ev {
                Event::EntitySpawned {
                    entity_id, kind, ..
                } => self.mobs.push((entity_id, kind)),
                Event::OpenScreen { window, .. } => self.window = Some(window),
                _ => {}
            }
        }
        for (_, body) in std::mem::take(&mut self.c.captured_by) {
            if let Ok(v) = text::read_component(&mut Reader::new(&body)) {
                self.chat.push_str(&v.to_string());
            }
        }
    }

    async fn cmd(&mut self, line: &str) -> String {
        self.chat.clear();
        let mut w = self.packet("chat_command");
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(200).await;
        self.chat.clone()
    }

    async fn interact(&mut self, entity: i32, sneaking: bool) {
        let mut w = self.packet("interact");
        w.var_int(entity).var_int(0).u8(0).bool(sneaking);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    async fn click(&mut self, slot: u16, button: u8, mode: i32) {
        let window = self.window.unwrap_or(0);
        let mut w = self.packet("container_click");
        w.var_int(window)
            .var_int(-1)
            .u16(slot)
            .u8(button)
            .var_int(mode)
            .var_int(0)
            .bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    async fn close(&mut self) {
        let Some(window) = self.window.take() else {
            return;
        };
        let mut w = self.packet("container_close");
        w.var_int(window);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    /// Сколько предметов убрала бы `/clear … 0`: ничего не меняет.
    async fn count(&mut self, item: &str) -> i64 {
        let out = self.cmd(&format!("clear @s {item} 0")).await;
        out.split(|c: char| !c.is_ascii_digit())
            .find_map(|n| n.parse().ok())
            .unwrap_or(0)
    }

    async fn holds(&mut self, slot: &str, item: &str) -> bool {
        self.cmd(&format!("execute if items entity @s {slot} {item}"))
            .await
            .contains("pass")
    }

    fn check(&mut self, what: &str, ok: bool, seen: impl std::fmt::Debug) {
        println!("{} {what}: {seen:?}", if ok { "ok  " } else { "FAIL" });
        self.fails += u32::from(!ok);
    }

    fn last(&self, kind: i32) -> i32 {
        self.mobs.iter().rev().find(|m| m.1 == kind).unwrap().0
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let reg = std::path::Path::new(&a[2]).with_file_name("registries.json");
    let reg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(reg).unwrap()).unwrap();
    let ty = |n: &str| {
        reg["minecraft:entity_type"]["entries"][n]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let mut c = Client::connect(
        &a[1],
        "carter",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    while !matches!(c.next_event().await.unwrap(), Event::Position(_)) {}
    c.capture_also = vec![
        table
            .id(State::Play, Direction::Clientbound, "system_chat")
            .unwrap(),
    ];
    let mut p = Probe {
        c,
        table,
        chat: String::new(),
        window: None,
        mobs: Vec::new(),
        fails: 0,
    };
    let [x, y, z] = AT;
    p.pump(500).await;
    for line in [
        "difficulty normal".to_owned(),
        "gamemode creative".to_owned(),
        format!("tp @s {x}.5 {y} {z}.5"),
    ] {
        p.cmd(&line).await;
    }
    p.pump(1500).await;
    for line in [
        format!(
            "fill {} {} {} {} {} {} glass",
            x - 5,
            y - 1,
            z - 5,
            x + 5,
            y + 4,
            z + 5
        ),
        format!(
            "fill {} {y} {} {} {} {} air",
            x - 4,
            z - 4,
            x + 4,
            y + 3,
            z + 4
        ),
        format!("tp @s {x}.5 {y} {z}.5"),
        "clear @s".to_owned(),
        "gamemode survival".to_owned(),
        "give @s wheat 64".to_owned(),
        "give @s emerald 7".to_owned(),
        "give @s dirt 3".to_owned(),
    ] {
        p.cmd(&line).await;
    }
    p.cmd(&format!(
        "summon villager {}.5 {y} {z}.5 {{NoAI:1b,VillagerData:{{type:\"minecraft:plains\",profession:\"minecraft:farmer\",level:5}},Xp:250,Offers:{{Recipes:[{{buy:{{id:\"minecraft:wheat\",count:10}},sell:{{id:\"minecraft:emerald\",count:1}},uses:0,maxUses:16,xp:1,priceMultiplier:0.0f}},{{buy:{{id:\"minecraft:emerald\",count:2}},sell:{{id:\"minecraft:bread\",count:6}},uses:0,maxUses:2,xp:1,priceMultiplier:0.0f}}]}}}}",
        x + 2
    ))
    .await;
    p.pump(600).await;
    let villager = p.last(ty("minecraft:villager"));

    p.interact(villager, true).await;
    let opened = p.window.is_some();
    p.check("присед не мешает торговле", opened, p.window);

    // 38 — последний слот пояса; предметы лежат с первого слота пояса (30).
    p.click(32, 1, 1).await;
    let moved = p.holds("inventory.0", "dirt").await;
    p.check("shift+ПКМ из пояса уносит в инвентарь", moved, ());
    p.click(3, 1, 1).await;
    let back = p.holds("hotbar.2", "dirt").await;
    p.check("shift+ПКМ из инвентаря уносит в пояс", back, ());

    let mut w = p.packet("select_trade");
    w.var_int(0);
    p.c.send_raw(&w.buf).await.unwrap();
    p.pump(250).await;
    p.click(2, 1, 1).await;
    let got = p.count("emerald").await;
    p.check(
        "shift+ПКМ: шесть сделок по 10 пшеницы, изумрудов 13",
        got == 13,
        got,
    );
    let wheat = p.count("wheat").await;
    p.check(
        "на руках пшеницы нет, 4 лежат в оплате",
        wheat == 0 || wheat == 4,
        wheat,
    );

    let mut w = p.packet("select_trade");
    w.var_int(1);
    p.c.send_raw(&w.buf).await.unwrap();
    p.pump(250).await;
    p.click(2, 0, 1).await;
    let got = p.count("bread").await;
    p.check("shift+ЛКМ: запас кончился на двух сделках", got == 12, got);
    p.close().await;
    let got = p.count("emerald").await;
    p.check("оплата вернулась после закрытия", got == 9, got);

    let adv = p
        .cmd("execute if entity @s[advancements={adventure/trade_at_world_height=true}]")
        .await;
    p.check(
        "«Звёздный торговец» не выдан на высоте 100",
        !adv.contains("pass"),
        (),
    );
    let adv = p
        .cmd("execute if entity @s[advancements={adventure/trade=true}]")
        .await;
    p.check("«Не отходя от кассы!» выдано", adv.contains("pass"), ());

    p.cmd("advancement revoke @s everything").await;
    p.cmd("kill @e[type=villager]").await;
    p.cmd("gamemode creative").await;
    // Набор из `inventory_changed`: одной части брони мало.
    let armor = "execute if entity @s[advancements={nether/netherite_armor=true}]";
    p.cmd("give @s netherite_helmet").await;
    p.pump(1500).await;
    let one = p.cmd(armor).await;
    p.check(
        "одна часть незеритовой брони — не набор",
        !one.contains("pass"),
        (),
    );
    for part in ["chestplate", "leggings", "boots"] {
        p.cmd(&format!("give @s netherite_{part}")).await;
    }
    p.pump(1500).await;
    let all = p.cmd(armor).await;
    p.check(
        "четыре части — «Кольчуга из остатков»",
        all.contains("pass"),
        (),
    );

    p.cmd(&format!("summon iron_golem {}.5 {y} {z}.5", x + 2))
        .await;
    p.pump(500).await;
    p.cmd("damage @e[type=iron_golem,limit=1] 1 player_attack by @s")
        .await;
    p.pump(3000).await;
    let angry = p
        .cmd("execute on attacker if entity @s[type=iron_golem]")
        .await;
    p.check("голем не бьёт творческого", !angry.contains("pass"), ());
    p.cmd("gamemode survival").await;
    p.cmd("damage @e[type=iron_golem,limit=1] 1 player_attack by @s")
        .await;
    p.pump(4000).await;
    let angry = p
        .cmd("execute on attacker if entity @s[type=iron_golem]")
        .await;
    p.check("голем бьёт выживающего", angry.contains("pass"), ());
    p.cmd("gamemode creative").await;
    p.cmd("kill @e[type=iron_golem]").await;
    println!("trade_shift: {}", if p.fails == 0 { "ok" } else { "FAIL" });
}
