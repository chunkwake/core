//! Икра лягушки: откладывание после размножения и вылупление головастиков.
//!
//! `frogspawn_probe <addr> <packets.json>`
//!
//! Проверка идёт по пакетам мира (`add_entity`), а не по ответам команд: так
//! проба не зависит от чата, а появление головастиков видит обычный клиент.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

const X: i32 = 3200;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    tadpole_type: i32,
    /// Кто появился рядом: `(тип, позиция)`.
    spawned: Vec<(i32, [f64; 3])>,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self, ev: Event) {
        if let Event::EntitySpawned { kind, pos, .. } = ev {
            self.spawned.push((kind, pos));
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
            self.drain(ev);
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    async fn set_block(&mut self, pos: [i32; 3], name: &str) {
        self.cmd(&format!("setblock {} {} {} {name}", pos[0], pos[1], pos[2]))
            .await;
    }

    /// Ждёт появления головастика в 16 блоках от пруда.
    async fn wait_tadpole(&mut self, timeout: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
        let center = [f64::from(X + 2), f64::from(Y), f64::from(Z)];
        let near = |p: [f64; 3]| {
            (p[0] - center[0]).abs() <= 16.0
                && (p[1] - center[1]).abs() <= 16.0
                && (p[2] - center[2]).abs() <= 16.0
        };
        loop {
            if self
                .spawned
                .iter()
                .any(|&(kind, pos)| kind == self.tadpole_type && near(pos))
            {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(250).await;
        }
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
    let tadpole_type = reg["minecraft:entity_type"]["entries"]["minecraft:tadpole"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        tadpole_type,
        spawned: Vec::new(),
    };
    p.pump(2000).await;
    for line in [
        "difficulty peaceful".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        "tick rate 20".to_string(),
        "gamerule random_tick_speed 0".to_string(),
        "gamerule spawn_mobs false".to_string(),
        "gamerule spawn_monsters false".to_string(),
        format!("forceload add {} {}", X, Z),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 10,
            Y - 1,
            Z - 10,
            X + 10,
            Y - 1,
            Z + 10
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:air",
            X - 10,
            Y,
            Z - 10,
            X + 10,
            Y + 6,
            Z + 10
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X, Z),
    ] {
        p.cmd(&line).await;
    }
    p.pump(8000).await;
    p.c.confirm_loaded().await.unwrap();

    // Пруд 1x2 на уровне ног: обе лягушки из пары стоят у воды. Сверху воздух.
    for z in [Z, Z + 1] {
        p.set_block([X + 2, Y - 1, z], "minecraft:water").await;
        p.set_block([X + 2, Y, z], "minecraft:air").await;
    }

    // 1. Прямая проверка вылупления: икра на воде, ускоренные тики.
    p.spawned.clear();
    p.set_block([X + 2, Y, Z], "minecraft:frogspawn").await;
    p.cmd("tick rate 10000").await;
    let hatched = p.wait_tadpole(90).await;
    p.cmd("tick rate 20").await;
    assert!(hatched, "головастики не вылупились");
    println!("frogspawn hatches tadpoles ok");
    p.cmd("kill @e[type=minecraft:tadpole,distance=..64]").await;

    // 2. Размножение: две лягушки в любви рядом с прудом мечут икру.
    p.spawned.clear();
    p.cmd(&format!(
        "summon minecraft:frog {}.5 {Y} {}.5 {{PersistenceRequired:1b,InLove:600}}",
        X + 1,
        Z
    ))
    .await;
    p.cmd(&format!(
        "summon minecraft:frog {}.5 {Y} {}.5 {{PersistenceRequired:1b,InLove:600}}",
        X + 1,
        Z + 1
    ))
    .await;
    p.cmd("tick rate 10000").await;
    let hatched = p.wait_tadpole(180).await;
    p.cmd("tick rate 20").await;
    // Правила хранятся в мире: вернуть ванильные значения.
    for rule in [
        "random_tick_speed 3",
        "spawn_mobs true",
        "spawn_monsters true",
    ] {
        p.cmd(&format!("gamerule {rule}")).await;
    }
    assert!(hatched, "икра после размножения не вылупилась");
    println!("frog breeding lays frogspawn ok");
    println!("frogspawn_probe: ok");
}
