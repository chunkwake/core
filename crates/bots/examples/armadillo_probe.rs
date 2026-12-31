//! Броненосец: `Armadillo.ARMADILLO_STATE` (индекс 18, сериализатор 36) —
//! `ROLLING`/`SCARED`/`UNROLLING`/`IDLE`, сброс `armadillo_scute` и еда
//! паучьим глазом.
//!
//! `armadillo_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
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
    sb_action: i32,
    cb_meta: i32,
    cb_chat: i32,
    cb_event: i32,
    chat: String,
    armadillo_type: i32,
    armadillo: Option<i32>,
    rolling: bool,
    scared: bool,
    unrolling: bool,
    idle_again: bool,
    /// `entity_event` 64 — `ArmadilloBallUp` выглянул из шара.
    peek: bool,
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
            if id == self.cb_meta {
                // Метаданные с одним состоянием: entity id, 18, 36, state, ff.
                if body.windows(3).any(|w| w == [18, 36, 1]) {
                    self.rolling = true;
                }
                if body.windows(3).any(|w| w == [18, 36, 2]) {
                    self.scared = true;
                }
                if body.windows(3).any(|w| w == [18, 36, 3]) {
                    self.unrolling = true;
                }
                if self.unrolling && body.windows(3).any(|w| w == [18, 36, 0]) {
                    self.idle_again = true;
                }
            } else if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&flatten(&component));
                    self.chat.push('\n');
                }
            } else if id == self.cb_event
                && body.len() >= 5
                && self.armadillo == Some(i32::from_be_bytes(body[0..4].try_into().unwrap()))
                && body[4] == 64
            {
                self.peek = true;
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
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
                && kind == self.armadillo_type
            {
                self.armadillo = Some(entity_id);
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }

    async fn sprint(&mut self, on: bool) {
        let mut w = self.packet(self.sb_action);
        w.var_int(0).var_int(if on { 1 } else { 2 }).var_int(0);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(200).await;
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
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let armadillo_type =
        reg["minecraft:entity_type"]["entries"]["minecraft:armadillo"]["protocol_id"]
            .as_i64()
            .unwrap() as i32;
    let c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    let cb_event = cb("entity_event");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_action: sb("player_command"),
        cb_meta,
        cb_chat,
        cb_event,
        chat: String::new(),
        armadillo_type,
        armadillo: None,
        rolling: false,
        scared: false,
        unrolling: false,
        idle_again: false,
        peek: false,
    };
    p.c.capture_also = vec![cb_meta, cb_chat, cb_event];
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
            "summon minecraft:armadillo {}.5 {Y} {Z}.5 {{PersistenceRequired:1b,scute_time:1}}",
            X + 3
        ),
    ] {
        p.cmd(&line).await;
    }
    p.pump(800).await;

    // `armadillo_scute` сбрасывается по `scute_time`.
    assert!(
        p.check("if entity @e[type=minecraft:item,distance=..8]", "SCUTE_OK")
            .await,
        "броненосец не сбросил scute: {:?}",
        p.chat
    );
    println!("armadillo scute drop ok");

    // Спринт игрока в 3 блоках пугает: ROLLING.
    p.sprint(true).await;
    let mut waited = 0;
    while waited < 8_000 && !p.rolling {
        p.pump(200).await;
        waited += 200;
    }
    assert!(p.rolling, "броненосец не свернулся в шар");

    // Без угрозы: ROLLING → SCARED → UNROLLING → IDLE.
    p.sprint(false).await;
    let mut waited = 0;
    while waited < 12_000 && !(p.scared && p.unrolling && p.idle_again) {
        p.pump(200).await;
        waited += 200;
    }
    assert!(p.scared, "нет состояния SCARED");
    assert!(p.unrolling, "нет состояния UNROLLING");
    assert!(p.idle_again, "нет возврата в IDLE");
    println!("armadillo rolling/scared/unrolling/idle ok");

    // `Armadillo.isScaredBy`: нежить в 7/2/7 пугает без спринта игрока.
    p.rolling = false;
    p.scared = false;
    p.unrolling = false;
    p.idle_again = false;
    p.peek = false;
    // Хуск не горит на солнце, поэтому угроза не исчезнет.
    p.cmd(&format!(
        "summon minecraft:husk {}.5 {Y} {Z}.5 {{NoAI:1b,PersistenceRequired:1b}}",
        X + 5
    ))
    .await;
    let mut waited = 0;
    while waited < 8_000 && !p.rolling {
        p.pump(200).await;
        waited += 200;
    }
    assert!(p.rolling, "броненосец не испугался нежити");

    // `ArmadilloBallUp.tick`: в SCARED на земле раз в 50+100..=400 тиков
    // приходит событие 64 (выглядывание).
    let mut waited = 0;
    while waited < 26_000 && !(p.scared && p.peek) {
        p.pump(250).await;
        waited += 250;
    }
    assert!(p.scared, "нет состояния SCARED при нежити");
    assert!(p.peek, "нет события 64 (peek)");
    println!("armadillo fears undead and peeks ok");
    println!("armadillo_probe: ok");
}
