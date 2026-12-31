//! Ravager: удар по щиту оглушает (`StunTick`), затем рёв (`RoarTick`)
//! бьёт на 6 и отбрасывает не-игроков; `AttackTick`/`StunTick`/`RoarTick`
//! видны в NBT.
//!
//! `ravager_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::play::RELEASE_USE_ITEM;
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::{Duration, Instant};

const X: i32 = 3900;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_use_item: i32,
    sb_player_action: i32,
    sb_set_carried_item: i32,
    sb_client_command: i32,
    cb_chat: i32,
    chat: String,
    seq: i32,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(n) = v.as_i64() {
        return n.to_string();
    }
    if let Some(n) = v.as_f64() {
        return n.to_string();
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

/// Число поля из `data get entity`: `StunTick:40`, `Health:20.0f`.
fn field(text: &str, name: &str) -> Option<f64> {
    let key = format!("{name}:");
    let start = text.find(&key)? + key.len();
    let rest = &text[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Три числа из `Pos:[3900.5d,100.0d,8.5d]`.
fn pos_field(text: &str) -> Option<[f64; 3]> {
    let start = text.find("Pos:[")? + 5;
    let rest = &text[start..];
    let end = rest.find(']')?;
    let mut it = rest[..end].split(',');
    let mut next = || {
        let s = it.next()?;
        s.trim().trim_end_matches('d').parse::<f64>().ok()
    };
    Some([next()?, next()?, next()?])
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
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        self.drain();
    }

    async fn send_cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn cmd(&mut self, line: &str) {
        self.send_cmd(line).await;
        self.pump(180).await;
    }

    async fn cmd_quick(&mut self, line: &str) {
        self.send_cmd(line).await;
        self.pump(110).await;
    }

    async fn query(&mut self, target: &str) -> String {
        self.pump(50).await;
        self.chat.clear();
        self.send_cmd(&format!("data get entity {target}")).await;
        self.pump(110).await;
        self.chat.clone()
    }

    async fn use_air(&mut self, yaw: f32, pitch: f32) {
        self.seq += 1;
        let mut w = self.packet(self.sb_use_item);
        w.var_int(0).var_int(self.seq).f32(yaw).f32(pitch);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn release(&mut self) {
        self.seq += 1;
        let mut w = self.packet(self.sb_player_action);
        w.var_int(RELEASE_USE_ITEM).i64(0).u8(0).var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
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
        sb_use_item: sb("use_item"),
        sb_player_action: sb("player_action"),
        sb_set_carried_item: sb("set_carried_item"),
        sb_client_command: sb("client_command"),
        cb_chat,
        chat: String::new(),
        seq: 0,
    };
    p.c.capture_also = vec![cb_chat];
    // Возрождение после возможной смерти на входе (мир переживает прошлые
    // пробы) и безопасный режим до уборки старых сущностей.
    let mut respawn = p.packet(p.sb_client_command);
    respawn.var_int(0);
    p.c.send_raw(&respawn.buf).await.unwrap();
    p.pump(400).await;

    let setup = [
        "difficulty easy".to_string(),
        "gamemode creative".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "time set noon".to_string(),
        "gamerule natural_health_regeneration false".to_string(),
        "kill @e[type=!minecraft:player]".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 6,
            X + 24,
            Y - 1,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 6,
            X + 24,
            Y + 4,
            Z + 6
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 6, Z),
        format!(
            "summon minecraft:iron_golem {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
            X + 1,
            Z + 2
        ),
        format!(
            "summon minecraft:vindicator {}.5 {Y} {}.5 {{NoAI:1b,PersistenceRequired:1b}}",
            X + 1,
            Z + 4
        ),
        "item replace entity @s hotbar.0 with minecraft:shield 1".to_string(),
        "gamemode survival".to_string(),
        "data merge entity @s {Health:20.0f}".to_string(),
    ];
    for line in setup {
        p.cmd(&line).await;
    }
    // Выбираем щит в хотбаре и поднимаем его; урон с фронта блокируется.
    let mut slot = p.packet(p.sb_set_carried_item);
    slot.u16(0);
    p.c.send_raw(&slot.buf).await.unwrap();
    p.pump(150).await;
    p.use_air(90.0, 0.0).await;
    p.pump(400).await;

    let golem_before = p.query("@e[type=minecraft:iron_golem,limit=1]").await;
    assert!(
        (field(&golem_before, "Health").unwrap_or(0.0) - 100.0).abs() < 0.1,
        "железный голем не 100 HP: {golem_before}"
    );
    let vind_before = p.query("@e[type=minecraft:vindicator,limit=1]").await;
    assert!(
        (field(&vind_before, "Health").unwrap_or(0.0) - 24.0).abs() < 0.1,
        "виндикатор не 24 HP: {vind_before}"
    );

    let self_before = p.query("@s").await;
    assert!(
        (field(&self_before, "Health").unwrap_or(0.0) - 20.0).abs() < 0.1,
        "игрок не 20 HP перед ударом: {self_before}"
    );
    p.cmd(&format!(
        "summon minecraft:ravager {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
        X + 4,
        Z
    ))
    .await;

    // Ждём удар по щиту и оглушение. При неудачном броске (1/2) раввагер
    // только отбрасывает, но не оглушает — следующий удар снова бросает.
    let start = Instant::now();
    let mut last = String::new();
    let mut stun_tick = 0.0;
    while start.elapsed() < Duration::from_secs(20) {
        last = p.query("@e[type=minecraft:ravager,limit=1]").await;
        stun_tick = field(&last, "StunTick").unwrap_or(0.0);
        if stun_tick > 0.0 {
            break;
        }
    }
    assert!(
        stun_tick > 0.0,
        "раввагер не оглушён ударом в щит за 20 с: {last}"
    );
    println!("ravager stun ok (StunTick={stun_tick})");

    // Отпускаем щит, отходим на 4 блока от раввагера (вне ближней атаки,
    // но внутри рёва) и восстанавливаем здоровье до 20.
    let rav_pos =
        pos_field(&last).unwrap_or([f64::from(X) + 4.5, f64::from(Y), f64::from(Z) + 0.5]);
    p.release().await;
    let px = rav_pos[0] + 4.0;
    let pz = rav_pos[2];
    p.cmd_quick(&format!("tp @s {px} {Y} {pz} 90 0")).await;
    p.cmd_quick("data merge entity @s {Health:20.0f}").await;

    // Рёв: `StunTick == 0` → `RoarTick = 20`, урон 6 на 10-м тике.
    let start = Instant::now();
    let mut roar_seen = false;
    let mut health_after: Option<f64> = None;
    while start.elapsed() < Duration::from_secs(8) {
        let nbt = p.query("@e[type=minecraft:ravager,limit=1]").await;
        let roar = field(&nbt, "RoarTick").unwrap_or(0.0);
        if roar > 0.0 {
            roar_seen = true;
            if health_after.is_none() {
                let health = p.query("@s").await;
                health_after = field(&health, "Health");
                if health_after.is_some_and(|h| h < 19.5) {
                    break;
                }
            }
        } else if roar_seen {
            break;
        }
    }
    assert!(roar_seen, "раввагер не перешёл в рёв после стана");
    let ensure_window = Instant::now();
    while health_after.is_none_or(|h| h >= 19.5) && ensure_window.elapsed() < Duration::from_secs(2)
    {
        let health = p.query("@s").await;
        health_after = field(&health, "Health");
    }
    let health = health_after.expect("нет Health игрока после рёва");
    assert!(
        (health - 14.0).abs() < 0.5,
        "рёв должен снять 6 HP (20 → 14): {health}"
    );
    println!("ravager roar damage ok (Health={health})");

    // Не-игрок в 4 блоках получает 6 урона, иллагер — только отбрасывание.
    let golem_after = p.query("@e[type=minecraft:iron_golem,limit=1]").await;
    let golem_hp = field(&golem_after, "Health").unwrap_or(0.0);
    assert!(
        (golem_hp - 94.0).abs() < 0.5,
        "рёв должен снять 6 HP с железного голема (100 → 94): {golem_after}"
    );
    let vind_after = p.query("@e[type=minecraft:vindicator,limit=1]").await;
    let vind_hp = field(&vind_after, "Health").unwrap_or(0.0);
    assert!(
        (vind_hp - 24.0).abs() < 0.1,
        "рёв не должен ранить виндикатора-иллагера: {vind_after}"
    );
    println!("ravager roar targets ok (golem Health={golem_hp}, vindicator Health={vind_hp})");

    p.cmd("kill @e[type=minecraft:ravager,distance=..64]").await;
    println!("ravager_probe: ok");
}
