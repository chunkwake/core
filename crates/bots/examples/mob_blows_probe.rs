//! Удар моба сверх урона: железный голем подкидывает цель, пещерный паук
//! травит и мобов, зомби с копьём таранит на бегу.
//!
//! `mob_blows_probe <addr> <packets.json>` — боту `probe` нужны права оператора.

use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::{Duration, Instant};

const X: i32 = 4_200;
const Y: i32 = 100;
const Z: i32 = 40;

fn flatten(v: &serde_json::Value, out: &mut String) {
    if let Some(s) = v.as_str() {
        out.push_str(s);
        return;
    }
    if let Some(s) = v.get("text").and_then(serde_json::Value::as_str) {
        out.push_str(s);
    }
    for key in ["with", "extra"] {
        if let Some(args) = v.get(key).and_then(serde_json::Value::as_array) {
            for arg in args {
                flatten(arg, out);
                out.push(' ');
            }
        }
    }
}

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
}

impl Probe {
    async fn pump(&mut self, ms: u64) -> String {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        let mut chat = String::new();
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat
                && let Ok(component) = text::read_component(&mut Reader::new(&body))
            {
                flatten(&component, &mut chat);
                chat.push(' ');
            }
        }
        chat
    }

    async fn cmd(&mut self, line: &str, ms: u64) -> String {
        let mut w = Writer::new();
        w.var_int(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(ms).await
    }

    /// Все числа ответа `/data get entity … path`.
    async fn numbers(&mut self, kind: &str, path: &str) -> Vec<f64> {
        let line = format!("data get entity @e[type=minecraft:{kind},limit=1] {path}");
        let reply = self.cmd(&line, 60).await;
        let data = reply.rsplit("data:").next().unwrap_or("").to_owned();
        data.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-')))
            .filter_map(|v| v.parse().ok())
            .collect()
    }

    async fn arena(&mut self, mobs: &[String]) {
        self.cmd("kill @e[type=!minecraft:player]", 200).await;
        for m in mobs {
            self.cmd(&format!("summon {m}"), 60).await;
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let cb_chat = table
        .id(State::Play, Direction::Clientbound, "system_chat")
        .unwrap();
    let c = Client::connect(
        &a[1],
        "probe",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        sb_command: table
            .id(State::Play, Direction::Serverbound, "chat_command")
            .unwrap(),
        cb_chat,
    };
    p.c.capture_also = vec![cb_chat];
    p.pump(1200).await;
    for line in [
        "difficulty hard".to_string(),
        "gamemode creative".to_string(),
        "gamerule doMobSpawning false".to_string(),
        "time set midnight".to_string(),
        format!("tp @s {X}.5 {} {}.5 0 60", Y + 6, Z - 9),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 16,
            Y - 1,
            Z - 10,
            X + 16,
            Y - 1,
            Z + 10
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 16,
            Z - 10,
            X + 16,
            Y + 8,
            Z + 10
        ),
    ] {
        p.cmd(&line, 200).await;
    }
    p.c.confirm_loaded().await.unwrap();

    // Голем: обычный толчок поднимает на ~1.2 блока, с подбросом — на три.
    let tough = "attributes:[{id:\"minecraft:max_health\",base:900.0}],Health:900f";
    p.arena(&[
        format!("minecraft:zombie {X}.5 {Y} {Z}.5 {{{tough}}}"),
        format!("minecraft:iron_golem {}.5 {Y} {Z}.5", X + 3),
    ])
    .await;
    let mut top = f64::from(Y);
    let start = Instant::now();
    while top < f64::from(Y) + 1.8 && start.elapsed() < Duration::from_secs(12) {
        if let [_, y, _] = p.numbers("zombie", "Pos").await[..] {
            top = top.max(y);
        }
    }
    assert!(top >= f64::from(Y) + 1.8, "голем не подкинул зомби: {top}");
    println!("iron golem throws up ok ({top:.2})");

    // Пещерный паук травит голема, а не только игроков.
    p.arena(&[
        format!("minecraft:cave_spider {X}.5 {Y} {Z}.5 {{{tough}}}"),
        format!("minecraft:iron_golem {}.5 {Y} {Z}.5 {{{tough}}}", X + 3),
    ])
    .await;
    let start = Instant::now();
    let mut poisoned = false;
    while !poisoned && start.elapsed() < Duration::from_secs(12) {
        let line = "data get entity @e[type=minecraft:iron_golem,limit=1] active_effects";
        poisoned = p.cmd(line, 100).await.contains("poison");
    }
    assert!(poisoned, "укус пещерного паука не отравил голема");
    println!("cave spider poisons mobs ok");

    // Копьё: житель без ИИ стоит, зомби разгоняется сквозь него.
    p.arena(&[
        format!("minecraft:villager {X}.5 {Y} {Z}.5 {{NoAI:1b,{tough}}}"),
        format!(
            "minecraft:zombie {}.5 {Y} {Z}.5 {{equipment:{{mainhand:{{id:\"minecraft:iron_spear\",count:1}}}}}}",
            X + 9
        ),
    ])
    .await;
    let first = p.numbers("villager", "Health").await[0];
    assert!(first > 800.0, "жителю не дали здоровья из NBT: {first}");
    let start = Instant::now();
    let mut health = first;
    while health >= first && start.elapsed() < Duration::from_secs(20) {
        if let Some(&h) = p.numbers("villager", "Health").await.first() {
            health = h;
        }
    }
    assert!(health < first, "зомби с копьём никого не задел");
    println!("zombie spear charge ok (hp {health})");
    p.arena(&[]).await;
    println!("mob_blows_probe: ok");
}
