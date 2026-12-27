//! Живая проверка урона от падения игрока: что по пути прерывает падение
//! (лестница, паутина, вода, мёд), а что нет.
//!
//! `player_fall_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

const X: i32 = 5200;
const Z: i32 = 8;
const FLOOR: f64 = 100.0;

struct Bot {
    c: Client,
    chat: i32,
    step: i32,
    health: f32,
}

impl Bot {
    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        for (_, body) in std::mem::take(&mut self.c.captured_by) {
            self.health = Reader::new(&body).f32().unwrap();
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.chat).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn go(&mut self, to: [f64; 3], ground: bool) {
        let mut w = Writer::new();
        w.var_int(self.step);
        w.f64(to[0]).f64(to[1]).f64(to[2]).u8(u8::from(ground));
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(50).await;
    }

    /// Падение с десяти блоков через высоты `stops`; возвращает урон.
    async fn fall(&mut self, x: f64, stops: &[f64]) -> f32 {
        self.cmd("effect give @s minecraft:instant_health 1 5")
            .await;
        let z = f64::from(Z) + 0.5;
        self.cmd(&format!("tp @s {x} {} {z}", FLOOR + 10.0)).await;
        self.pump(250).await;
        let full = self.health;
        for &y in stops {
            self.go([x, FLOOR + y, z], y == 0.0).await;
        }
        self.pump(250).await;
        full - self.health
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let id = |dir, name| table.id(State::Play, dir, name).unwrap();
    let mut c = Client::connect(
        &a[1],
        "rider",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![id(Direction::Clientbound, "set_health")];
    let mut b = Bot {
        c,
        chat: id(Direction::Serverbound, "chat_command"),
        step: id(Direction::Serverbound, "move_player_pos"),
        health: 20.0,
    };
    b.pump(500).await;
    let (x, wall) = (f64::from(X) + 0.5, X + 1);
    for line in [
        "difficulty normal",
        "gamerule minecraft:spawn_mobs false",
        "gamerule minecraft:natural_health_regeneration false",
        "tp @s 5200.5 111 8.5",
    ] {
        b.cmd(line).await;
    }
    b.pump(1500).await;
    let slow: Vec<f64> = (0..20).map(|i| 9.5 - 0.5 * f64::from(i)).collect();
    // Один пакет на девять блоков: по пути между ними смотрит сервер.
    let quick = [9.5, 0.5, 0.0];
    let water = [
        format!("setblock {wall} 103 {Z} glass"),
        format!("setblock {X} 103 {Z} oak_wall_sign[facing=west]"),
        format!("fill {} 104 {} {wall} 104 {} glass", X - 1, Z - 1, Z + 1),
        format!("setblock {X} 104 {Z} water"),
    ];
    let mid = |block: &str| vec![format!("setblock {X} 104 {Z} {block}")];
    let mut good = true;
    for (what, blocks, x, stops, want) in [
        ("камень", vec![], x, &slow[..], 7.0),
        ("камень, рывком", vec![], x, &quick[..], 7.0),
        (
            "лестница на пути",
            mid("ladder[facing=west]"),
            x,
            &slow[..],
            1.0,
        ),
        (
            "лестница сбоку",
            vec![format!("setblock {wall} 104 {Z} ladder[facing=west]")],
            x + 0.4,
            &slow[..],
            7.0,
        ),
        ("паутина", mid("cobweb"), x, &slow[..], 0.0),
        ("вода на пути", water.to_vec(), x, &slow[..], 0.0),
        ("вода на пути, рывком", water.to_vec(), x, &quick[..], 0.0),
        (
            "сползание по мёду",
            vec![format!("fill {wall} 102 {Z} {wall} 106 {Z} honey_block")],
            x + 0.2625,
            &slow[..],
            0.0,
        ),
        (
            "сено на полу",
            vec![format!("setblock {X} 99 {Z} hay_block")],
            x,
            &slow[..],
            1.0,
        ),
    ] {
        b.cmd("gamemode creative").await;
        b.cmd("fill 5195 99 3 5205 99 13 stone").await;
        b.cmd("fill 5195 100 3 5205 112 13 air").await;
        for line in &blocks {
            b.cmd(line).await;
        }
        b.cmd("gamemode survival").await;
        let got = b.fall(x, stops).await;
        let ok = (got - want).abs() < 0.01;
        good &= ok;
        let mark = if ok { "ok  " } else { "FAIL" };
        println!("{mark} {what}: урон {got}, ждали {want}");
    }
    println!("player_fall: {}", if good { "ok" } else { "FAIL" });
    std::process::exit(i32::from(!good));
}
