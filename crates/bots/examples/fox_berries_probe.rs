//! Лиса: `Fox.FoxEatBerriesGoal` — идёт к `sweet_berry_bush[age>=2]`,
//! ждёт 40 тиков, срывает ягоды (`age=1`) и роняет `sweet_berries`.
//!
//! `fox_berries_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    chat: String,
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
                    self.chat.push_str(&component.to_string());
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

    async fn say(&mut self, line: &str, marker: &str) -> bool {
        self.chat.clear();
        self.cmd(&format!("{line} run tellraw @s \"{marker}\""))
            .await;
        self.chat.contains(marker)
    }

    async fn wait(&mut self, line: &str, marker: &str, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if self.say(line, marker).await {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(300).await;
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
    let c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat: cb("system_chat"),
        chat: String::new(),
    };
    p.c.capture_also = vec![p.cb_chat];
    p.pump(2000).await;

    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "effect give @s minecraft:regeneration 999 2 true".to_string(),
        "time set noon".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 16,
            Z - 16,
            X + 16,
            Z + 16
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 16,
            Z - 16,
            X + 16,
            Y + 5,
            Z + 16
        ),
        format!("setblock {X} 99 {Z} minecraft:dirt"),
        format!("setblock {X} {Y} {Z} minecraft:sweet_berry_bush[age=3]"),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 40, Z),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        format!(
            "summon minecraft:fox {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
            X - 4,
            Z
        ),
    ] {
        p.cmd(&line).await;
    }
    assert!(
        p.say(
            &format!("execute if block {X} {Y} {Z} minecraft:sweet_berry_bush[age=3]"),
            "bush_ready"
        )
        .await,
        "куст не поставился"
    );
    assert!(
        p.wait(
            &format!("execute if block {X} {Y} {Z} minecraft:sweet_berry_bush[age=1]"),
            "berries_eaten",
            35
        )
        .await,
        "лиса не сорвала ягоды"
    );
    println!("fox ate sweet berries ok");
    assert!(
        p.wait(
            &format!(
                "execute if entity @e[type=minecraft:item,x={},y={},z={},dx=4,dy=4,dz=4]",
                X - 2,
                Y,
                Z - 2
            ),
            "berries_dropped",
            10
        )
        .await,
        "ягоды не выпали"
    );
    p.chat.clear();
    p.cmd(&format!(
        "data get entity @e[type=minecraft:item,limit=1,x={},y={},z={},dx=4,dy=4,dz=4] Item.id",
        X - 2,
        Y,
        Z - 2
    ))
    .await;
    assert!(
        p.chat.contains("sweet_berries"),
        "выпавший предмет не sweet_berries: {}",
        p.chat
    );
    println!("sweet berries dropped ok");
    p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
    println!("fox_berries_probe: ok");
}
