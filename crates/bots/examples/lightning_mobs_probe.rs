//! Молния по мобам: `CopperGolem.thunderHit` откатывает окисление на шаг
//! (и сбрасывает таймер), `Turtle.thunderHit` убивает черепаху без огня.
//!
//! `lightning_mobs_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 2800;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    chat: String,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(n) = v.as_i64() {
        return n.to_string();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            let s = flatten(arg);
            if !out.is_empty() && !s.is_empty() {
                out.push(' ');
            }
            out.push_str(&s);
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
            if id == self.cb_chat {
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
        self.pump(250).await;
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
        cb_chat,
        chat: String::new(),
    };
    p.pump(2000).await;

    for line in [
        "difficulty peaceful".to_string(),
        "gamemode creative".to_string(),
        "effect clear @s".to_string(),
        "execute in minecraft:overworld run tp @s 2804.5 100 12.5 180 20".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 2,
            Z - 2,
            X + 8,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} 106 {} minecraft:air",
            X - 2,
            Z - 2,
            X + 8,
            Z + 6
        ),
        "kill @e[type=!minecraft:player,distance=..48]".to_string(),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    p.cmd(&format!(
        "summon minecraft:copper_golem {}.5 {Y} {}.5 \
         {{PersistenceRequired:1b,weather_state:\"oxidized\",next_weather_age:-2L}}",
        X, Z
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:turtle {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
        X + 4,
        Z
    ))
    .await;

    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:copper_golem,limit=1]")
        .await;
    assert!(
        p.chat.contains("weather_state:\"oxidized\"") && p.chat.contains("next_weather_age:-2L"),
        "исходное состояние голема не oxidized/-2L: {:?}",
        p.chat
    );
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:turtle,limit=1]")
        .await;
    assert!(
        p.chat.contains("minecraft:turtle"),
        "черепаха не заспавнилась: {:?}",
        p.chat
    );

    // Молния в голема: weathered и таймер пересчитан (не -2L).
    p.cmd(&format!(
        "summon minecraft:lightning_bolt {}.5 {Y} {}.5",
        X, Z
    ))
    .await;
    p.pump(600).await;
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:copper_golem,limit=1]")
        .await;
    assert!(
        p.chat.contains("weather_state:\"weathered\""),
        "молния не откатила окисление голема: {:?}",
        p.chat
    );
    assert!(
        !p.chat.contains("next_weather_age:-2L"),
        "молния не сбросила таймер окисления: {:?}",
        p.chat
    );

    // Молния в черепаху: смерть.
    p.cmd(&format!(
        "summon minecraft:lightning_bolt {}.5 {Y} {}.5",
        X + 4,
        Z
    ))
    .await;
    p.pump(800).await;
    p.chat.clear();
    p.cmd("execute if entity @e[type=minecraft:turtle,limit=1] run tellraw @s \"TURTLE_ALIVE\"")
        .await;
    assert!(
        !p.chat.contains("TURTLE_ALIVE"),
        "молния не убила черепаху: {:?}",
        p.chat
    );

    p.cmd("kill @e[type=!minecraft:player,distance=..48]").await;
    println!("lightning mobs probe: ok");
}
