//! Evoker: `EvokerWololoSpellGoal` превращает синюю овцу в красную без
//! цели боя, а `EvokerAttackSpellGoal` спавнит `minecraft:evoker_fangs`.
//!
//! `evoker_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::{Duration, Instant};

const X: i32 = 3900;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    fang_type: i32,
    fang_spawns: u32,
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
            if id != self.cb_chat {
                continue;
            }
            let mut r = Reader::new(&body);
            if let Ok(component) = text::read_component(&mut r) {
                self.chat.push_str(&flatten(&component));
                self.chat.push('\n');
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
            if let Event::EntitySpawned { kind, .. } = ev
                && kind == self.fang_type
            {
                self.fang_spawns += 1;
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
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let fang_type = reg["minecraft:entity_type"]["entries"]["minecraft:evoker_fangs"]["protocol_id"]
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
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat,
        fang_type,
        fang_spawns: 0,
        chat: String::new(),
    };
    p.c.capture_also = vec![cb_chat];
    p.pump(1500).await;

    let setup = [
        "difficulty easy".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        "time set noon".to_string(),
        "gamerule mobGriefing true".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 6,
            X + 60,
            Y - 1,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 6,
            X + 60,
            Y + 4,
            Z + 6
        ),
        "kill @e[type=minecraft:sheep]".to_string(),
        "kill @e[type=minecraft:evoker]".to_string(),
        "kill @e[type=minecraft:vex]".to_string(),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 55, Z),
        format!(
            "summon minecraft:sheep {}.5 {Y} {}.5 {{Color:11b,NoAI:1b,PersistenceRequired:1b}}",
            X + 4,
            Z + 4
        ),
        format!("summon minecraft:evoker {X}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}"),
    ];
    for line in setup {
        p.cmd(&line).await;
    }

    // Wololo: игрок в 30 блоках, цели боя нет; синяя овца превращается в красную.
    let query = format!(
        "data get entity @e[type=minecraft:sheep,x={}.5,y={Y},z={}.5,distance=..4,limit=1]",
        X + 4,
        Z + 4
    );
    p.chat.clear();
    p.cmd(&query).await;
    assert!(p.chat.contains("Color:11b"), "овца не синяя: {}", p.chat);
    let start = Instant::now();
    while !p.chat.contains("Color:14b") && start.elapsed() < Duration::from_secs(10) {
        p.pump(250).await;
        p.chat.clear();
        p.cmd(&query).await;
    }
    assert!(
        p.chat.contains("Color:14b"),
        "Evoker не превратил синюю овцу в красную: {}",
        p.chat
    );
    println!("evoker wololo ok");

    // Fangs: игрок рядом становится целью; после призыва vexes эвокер
    // кастует атаку клыками и спавнит `minecraft:evoker_fangs`.
    p.cmd("kill @e[type=minecraft:sheep]").await;
    p.cmd("kill @e[type=minecraft:evoker]").await;
    p.cmd("kill @e[type=minecraft:vex]").await;
    p.cmd(&format!("tp @s {}.5 {Y} {}.5 90 0", X + 2, Z)).await;
    p.cmd(&format!(
        "summon minecraft:evoker {X}.5 {Y} {Z}.5 {{PersistenceRequired:1b}}"
    ))
    .await;
    let start = Instant::now();
    while p.fang_spawns == 0 && start.elapsed() < Duration::from_secs(18) {
        p.pump(300).await;
    }
    assert!(
        p.fang_spawns > 0,
        "Evoker не заспавнил evoker_fangs за 18 секунд"
    );
    println!("evoker fangs ok ({} fangs)", p.fang_spawns);
    println!("evoker_probe: ok");
}
