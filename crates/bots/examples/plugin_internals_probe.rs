//! JourneyMap и Veinminer на живом сервере: оба зовут внутренние классы
//! Minecraft, а не Bukkit API.
//!
//! JourneyMap после входа шлёт клиенту свои пакеты настроек. Veinminer по
//! удару киркой снимает всю жилу и отвечает на свою команду.
//!
//! `plugin_internals_probe <addr> <packets.json>` — нужны оба плагина.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::BTreeSet;
use std::time::Duration;

const VEIN: [i32; 3] = [100, 250, 100];

struct Probe {
    c: Client,
    table: PacketTable,
    seq: i32,
    chat_id: i32,
    channels: BTreeSet<String>,
    chat: String,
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
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.chat_id {
                if let Ok(text) = chunkwake_protocol::text::read_component(&mut r) {
                    self.chat.push_str(&text.to_string());
                }
            } else if let Ok(channel) = r.string(32767) {
                self.channels.insert(channel.to_string());
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet("chat_command");
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
    }

    async fn dig(&mut self, status: i32, p: [i32; 3]) {
        self.seq += 1;
        let at = ((i64::from(p[0]) & 0x3FF_FFFF) << 38)
            | ((i64::from(p[2]) & 0x3FF_FFFF) << 12)
            | (i64::from(p[1]) & 0xFFF);
        let mut w = self.packet("player_action");
        w.var_int(status).i64(at).u8(1).var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let (chat_id, payload) = (cb("system_chat"), cb("custom_payload"));
    let ids = Ids::load(&table).unwrap();
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![chat_id, payload];
    loop {
        if let Event::Position(_) = c.next_event().await.unwrap() {
            break;
        }
    }
    let mut p = Probe {
        c,
        table,
        seq: 0,
        chat_id,
        channels: BTreeSet::new(),
        chat: String::new(),
    };
    p.pump(5000).await;
    println!("channels: {:?}", p.channels);
    let journeymap = p.channels.iter().any(|c| c.starts_with("journeymap:"));

    let [x, y, z] = VEIN;
    p.cmd(&format!("tp boater {}.5 {y} {z}.5", x - 2)).await;
    p.pump(3000).await;
    p.cmd("gamemode survival").await;
    p.cmd(&format!(
        "fill {} {} {} {} {} {} minecraft:stone",
        x - 3,
        y - 1,
        z - 1,
        x + 4,
        y - 1,
        z + 1
    ))
    .await;
    p.cmd(&format!("tp boater {}.5 {y} {z}.5", x - 2)).await;
    p.cmd("clear boater").await;
    p.cmd("give boater minecraft:netherite_pickaxe").await;
    p.cmd("effect give boater minecraft:haste 60 250 true")
        .await;
    p.cmd(&format!(
        "fill {x} {y} {z} {} {} {z} minecraft:coal_ore",
        x + 3,
        y + 1
    ))
    .await;
    p.pump(800).await;
    p.dig(0, VEIN).await;
    p.dig(2, VEIN).await;
    p.pump(1500).await;
    p.chat.clear();
    p.cmd(&format!(
        "execute unless blocks {x} {y} {z} {} {} {z} {x} {} {z} all run tellraw @s \"VEIN_LEFT\"",
        x + 3,
        y + 1,
        y + 10
    ))
    .await;
    p.cmd("say CHECKED").await;
    let vein = p.chat.contains("CHECKED") && !p.chat.contains("VEIN_LEFT");
    p.chat.clear();
    p.cmd("veinminer blocks").await;
    p.pump(700).await;
    println!("/veinminer: {}", p.chat);
    let command = !p.chat.is_empty()
        && !p.chat.contains("unknown.command")
        && !p.chat.contains("unknown.argument");
    println!("journeymap={journeymap} vein={vein} command={command}");
    assert!(journeymap, "JourneyMap не прислал ни одного пакета");
    assert!(vein, "Veinminer снял не всю жилу");
    assert!(command, "команда Veinminer не отвечает");
    println!("plugin_internals_probe: ok");
}
