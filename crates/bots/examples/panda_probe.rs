//! Панда: гены (`MAIN_GENE_ID` 21, `HIDDEN_GENE_ID` 22), флаги
//! (`DATA_ID_FLAGS` 23) и посадка от бамбука.
//!
//! `panda_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_interact: i32,
    sb_select: i32,
    cb_add_entity: i32,
    cb_meta: i32,
    cb_chat: i32,
    panda_type: i32,
    panda: Option<i32>,
    chat: String,
    brown: bool,
    lazy_hidden: bool,
    aggressive: bool,
    sitting: bool,
    sneezing: bool,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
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
            if id == self.cb_add_entity {
                let mut r = Reader::new(&body);
                let Ok(entity) = r.var_int() else { continue };
                if r.bytes(16).is_err() {
                    continue;
                }
                let Ok(ty) = r.var_int() else { continue };
                if ty == self.panda_type {
                    self.panda = Some(entity);
                }
            } else if id == self.cb_meta {
                // Гены: 21/22, BYTE (0). Флаги: 23, BYTE (0).
                if body.windows(3).any(|w| w == [21, 0, 4]) {
                    self.brown = true;
                }
                if body.windows(3).any(|w| w == [22, 0, 1]) {
                    self.lazy_hidden = true;
                }
                if self.brown && body.windows(3).any(|w| w == [21, 0, 6]) {
                    self.aggressive = true;
                }
                if body.windows(3).any(|w| w == [23, 0, 8]) {
                    self.sitting = true;
                }
                // `Panda.FLAG_SNEEZE` — бит 2 в `DATA_ID_FLAGS`.
                if body
                    .windows(3)
                    .any(|w| w[0] == 23 && w[1] == 0 && w[2] & 2 != 0)
                {
                    self.sneezing = true;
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
            let _ = ev;
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }

    async fn check(&mut self, condition: &str, marker: &str) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            self.chat.clear();
            self.cmd(&format!("execute {condition} run tellraw @s \"{marker}\""))
                .await;
            if self.chat.contains(marker) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(150).await;
        }
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(600).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let panda_type = reg["minecraft:entity_type"]["entries"]["minecraft:panda"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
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
    let cb_add_entity = cb("add_entity");
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_interact: sb("interact"),
        sb_select: sb("set_carried_item"),
        cb_add_entity,
        cb_meta,
        cb_chat,
        panda_type,
        panda: None,
        chat: String::new(),
        brown: false,
        lazy_hidden: false,
        aggressive: false,
        sitting: false,
        sneezing: false,
    };
    p.c.capture_also = vec![cb_add_entity, cb_meta, cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 2 true".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 12,
            Z - 12,
            X + 12,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 12,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
        format!(
            "summon minecraft:panda {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,InLove:600,MainGene:\"brown\",HiddenGene:\"lazy\"}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    assert!(p.brown, "MAIN_GENE_ID=brown (21) не синхронизирован");
    assert!(p.lazy_hidden, "HIDDEN_GENE_ID=lazy (22) не синхронизирован");
    println!("panda genes metadata ok");

    p.aggressive = false;
    p.cmd("data merge entity @e[type=minecraft:panda,limit=1] {MainGene:\"aggressive\"}")
        .await;
    p.pump(800).await;
    assert!(p.aggressive, "MAIN_GENE_ID=aggressive не синхронизирован");
    println!("panda gene merge ok");

    let Some(panda) = p.panda else {
        panic!("панда не появилась в add_entity");
    };
    p.cmd("item replace entity @s hotbar.0 with minecraft:bamboo")
        .await;
    assert!(
        p.check("if items entity @s hotbar.0 minecraft:bamboo", "BAMBOO_OK")
            .await,
        "бамбук не попал в руку: {:?}",
        p.chat
    );
    p.select(0).await;
    p.interact(panda).await;
    assert!(p.sitting, "DATA_ID_FLAGS=sitting (23) не синхронизирован");
    println!("panda sits on bamboo ok");

    // `Panda.PandaSneezeGoal`: слабый младенец чихает с шансом 1/500 за тик.
    p.sneezing = false;
    // Пять слабых младенцев: шанс 1/500 за тик на каждого, чтобы проба была
    // надёжной без ожидания многих минут.
    for i in 0..5 {
        p.cmd(&format!(
            "summon minecraft:panda {}.5 {Y} {Z}.5 {{Age:-24000,MainGene:\"weak\",HiddenGene:\"weak\",PersistenceRequired:1b}}",
            X + 6 + i
        ))
        .await;
    }
    let mut waited = 0;
    while waited < 30_000 && !p.sneezing {
        p.pump(250).await;
        waited += 250;
    }
    assert!(p.sneezing, "младенцы-панды не чихнули за 30 с");
    println!("panda sneeze ok");
    println!("panda_probe: ok");
}
