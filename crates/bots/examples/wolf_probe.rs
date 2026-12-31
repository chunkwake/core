//! Волк: приручение костью, следование за владельцем и телепорт при
//! расстоянии больше 12 блоков (`FollowOwnerGoal`).
//!
//! `wolf_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::{Duration, Instant};

const X: i32 = 2900;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_interact: i32,
    cn_add: i32,
    cb_chat: i32,
    wolf_type: i32,
    wolf: Option<i32>,
    chat: String,
}

fn flatten(v: &serde_json::Value) -> String {
    let mut out = match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    if let Some(s) = v.get("text").and_then(|t| t.as_str()) {
        out.push_str(s);
    }
    for list in ["with", "extra"] {
        for part in v.get(list).and_then(|l| l.as_array()).into_iter().flatten() {
            out.push_str(&flatten(part));
        }
    }
    // Чат раскладывает NBT по кускам с пробелами.
    out.retain(|ch| ch != ' ');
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
            if id == self.cn_add {
                let mut r = Reader::new(&body);
                let Ok(entity) = r.var_int() else { continue };
                if r.bytes(16).is_err() {
                    continue;
                }
                let Ok(ty) = r.var_int() else { continue };
                if ty == self.wolf_type {
                    self.wolf = Some(entity);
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
                Ok(Err(_)) => break,
                Err(_) => break,
            };
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
                && kind == self.wolf_type
            {
                self.wolf = Some(entity_id);
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }

    async fn interact(&mut self, entity: i32) {
        let mut w = self.packet(self.sb_interact);
        w.var_int(entity).var_int(0).u8(0).bool(false);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let wolf_type = reg["minecraft:entity_type"]["entries"]["minecraft:wolf"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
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
    let cn_add = cb("add_entity");
    let cb_chat = cb("system_chat");
    c.capture_also = vec![cn_add, cb_chat];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_interact: sb("interact"),
        cn_add,
        cb_chat,
        wolf_type,
        wolf: None,
        chat: String::new(),
    };
    p.pump(1500).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 6,
            X + 26,
            Y - 1,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 6,
            X + 26,
            Y + 5,
            Z + 6
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 2, Z),
        "item replace entity @s hotbar.0 with minecraft:bone 64".to_string(),
        format!("summon minecraft:wolf {X}.5 {Y} {Z}.5"),
    ] {
        p.cmd(&line).await;
    }
    p.pump(500).await;
    let wolf = p.wolf.expect("add_entity волка не пришёл");

    // Приручение костью (шанс 1/3 на кость).
    p.chat.clear();
    for _ in 0..32 {
        p.interact(wolf).await;
        p.cmd("data get entity @e[type=minecraft:wolf,limit=1]")
            .await;
        if p.chat.contains("Tame:1b") {
            break;
        }
    }
    assert!(
        p.chat.contains("Tame:1b"),
        "волк не приручился: {:?}",
        p.chat
    );
    println!("wolf tamed ok");

    // Пустая рука переключает посадку: волк встаёт и идёт за владельцем.
    p.cmd("clear @s").await;
    p.interact(wolf).await;
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:wolf,limit=1]")
        .await;
    assert!(
        p.chat.contains("Sitting:0b"),
        "волк не встал после ПКМ пустой рукой: {:?}",
        p.chat
    );

    // Владелец уходит на 20 блоков: следопыт телепортируется в радиусе 5.
    p.cmd(&format!("tp @s {}.5 {Y} {}.5", X + 22, Z)).await;
    let start = Instant::now();
    p.chat.clear();
    loop {
        p.cmd("execute if entity @e[type=minecraft:wolf,distance=..5] run tellraw @s \"WOLF_FOLLOW_OK\"")
            .await;
        if p.chat.contains("WOLF_FOLLOW_OK") || start.elapsed() > Duration::from_secs(8) {
            break;
        }
        p.pump(250).await;
    }
    assert!(
        p.chat.contains("WOLF_FOLLOW_OK"),
        "волк не телепортировался к владельцу: {:?}",
        p.chat
    );
    println!("wolf teleport-follow ok");
    println!("wolf_probe: ok");
}
