//! Испытательный спавнер: не-мобы, `custom_spawn_rules` и спавн на свету.
//!
//! `trial_spawner_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    chat: String,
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
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(350).await;
    }

    /// Есть ли рядом сущность вида `kind`.
    async fn sees(&mut self, kind: &str) -> bool {
        self.chat.clear();
        self.cmd(&format!(
            "execute if entity @e[type=minecraft:{kind},distance=..16] run tellraw @s \"seen\""
        ))
        .await;
        self.chat.contains("seen")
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

    let cage = |x: i32, entity: &str, rules: &str| {
        format!(
            "setblock {x} -60 100 minecraft:trial_spawner{{required_player_range:14,normal_config:{{\
             simultaneous_mobs:1f,total_mobs:1f,ticks_between_spawn:20,spawn_range:3,spawn_potentials:[\
             {{weight:1,data:{{entity:{{id:\"minecraft:{entity}\"}}{rules}}}}}]}}}}"
        )
    };
    for line in [
        "difficulty normal",
        "time set noon",
        "gamemode survival",
        "effect give @s minecraft:resistance 999 4 true",
        "tp @s 100.5 -60 104.5",
    ] {
        p.cmd(line).await;
    }
    p.pump(1000).await;
    // Свет блока 15 в поле недостижим: паук не появится.
    let dark = ",custom_spawn_rules:{block_light_limit:15,sky_light_limit:{min_inclusive:0,max_inclusive:15}}";
    p.cmd(&cage(96, "spider", dark)).await;
    // Обычному монстру спавнер разрешает и полдень.
    p.cmd(&cage(100, "husk", "")).await;
    p.cmd(&cage(104, "armor_stand", "")).await;
    let mut waited = 0;
    let (mut husk, mut stand) = (false, false);
    while waited < 20_000 && !(husk && stand) {
        p.pump(500).await;
        waited += 1000;
        husk |= p.sees("husk").await;
        stand |= p.sees("armor_stand").await;
    }
    assert!(husk, "кадавр не появился при свете");
    println!("trial spawner ignores light ok");
    assert!(stand, "стойка из spawn_data не появилась");
    println!("trial spawner spawns a non-mob ok");
    p.pump(3000).await;
    assert!(!p.sees("spider").await, "custom_spawn_rules не сработали");
    println!("custom_spawn_rules ok");
    println!("trial_spawner_probe: ok");
}
