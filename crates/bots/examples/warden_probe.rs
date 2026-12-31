//! Скалк-крикун и страж: крикун с `can_summon=true` глух к самим вибрациям,
//! кричит от сенсора рядом и от шага игрока, отвечает тьмой, а с четвёртого
//! предупреждения поднимает стража (`minecraft:warden`) из земли.
//!
//! `warden_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

const X: i32 = 2624;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_use_on: i32,
    cb_add: i32,
    cb_chat: i32,
    cb_level_event: i32,
    cb_effect: i32,
    warden_type: i32,
    warden_seen: bool,
    /// Страж появился, выбираясь из земли (`data` = 1).
    emerging: bool,
    shrieks: u32,
    effects: u32,
    seq: i32,
    chat: String,
}

fn flatten(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(serde_json::Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let key = v.get("translate").and_then(serde_json::Value::as_str);
    let mut out = key.unwrap_or_default().to_owned();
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
            if id == self.cb_add {
                let mut r = Reader::new(&body);
                let Ok(_entity) = r.var_int() else { continue };
                if r.bytes(16).is_err() {
                    continue;
                }
                let Ok(ty) = r.var_int() else { continue };
                if ty == self.warden_type {
                    self.warden_seen = true;
                    // Позиция, скорость (сжатая) и три угла, затем `data`.
                    self.emerging = body.last() == Some(&1);
                }
            } else if id == self.cb_level_event {
                if matches!(Reader::new(&body).i32(), Ok(3007)) {
                    self.shrieks += 1;
                }
            } else if id == self.cb_effect {
                self.effects += 1;
            } else if id == self.cb_chat {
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
        self.pump(180).await;
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(100).await;
    }

    async fn use_on(&mut self, pos: [i32; 3]) {
        self.seq += 1;
        let mut w = self.packet(self.sb_use_on);
        w.var_int(0)
            .i64(chunkwake_protocol::play::pack_block_pos(pos))
            .var_int(1)
            .f32(0.5)
            .f32(0.5)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }

    async fn shrieking(&mut self) -> bool {
        self.chat.clear();
        self.cmd(&format!(
            "execute if block {X} {Y} {Z} minecraft:sculk_shrieker[shrieking=true]"
        ))
        .await;
        self.chat.contains("conditional.pass")
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let warden_type = reg["minecraft:entity_type"]["entries"]["minecraft:warden"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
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
    let cb_add = cb("add_entity");
    let cb_chat = cb("system_chat");
    let (cb_level_event, cb_effect) = (cb("level_event"), cb("update_mob_effect"));
    c.capture_also = vec![cb_add, cb_chat, cb_level_event, cb_effect];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_select: sb("set_carried_item"),
        sb_use_on: sb("use_item_on"),
        cb_add,
        cb_chat,
        cb_level_event,
        cb_effect,
        warden_type,
        warden_seen: false,
        emerging: false,
        shrieks: 0,
        effects: 0,
        seq: 0,
        chat: String::new(),
    };
    p.pump(2000).await;

    for line in [
        "difficulty easy".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        format!("execute in minecraft:overworld run tp @s {X}.5 {Y} {Z}.5 180 20"),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 4,
            Z - 4,
            X + 10,
            Z + 4
        ),
        format!(
            "fill {} {Y} {} {} 110 {} minecraft:air",
            X - 4,
            Z - 4,
            X + 10,
            Z + 4
        ),
        format!(
            "setblock {X} {Y} {Z} minecraft:sculk_shrieker[can_summon=true,shrieking=false,waterlogged=false]"
        ),
        "item replace entity @s hotbar.0 with minecraft:stone 64".to_string(),
    ] {
        p.cmd(&line).await;
    }
    p.select(0).await;
    p.pump(600).await;
    p.c.confirm_loaded().await.unwrap();
    p.pump(300).await;

    // Без сенсора крикун вибраций не слышит.
    p.use_on([X + 4, 99, Z]).await;
    p.pump(1000).await;
    assert_eq!(p.shrieks, 0, "крикун отозвался на вибрацию без сенсора");

    p.cmd(&format!(
        "setblock {} {Y} {Z} minecraft:sculk_sensor",
        X + 2
    ))
    .await;
    p.effects = 0;
    for i in 1..=4 {
        if i == 2 {
            // Шаг на самого крикуна, без сенсора.
            let top = [f64::from(X) + 0.5, f64::from(Y) + 0.5, f64::from(Z) + 0.5];
            p.cmd(&format!("tp @s {} {} {}", top[0], top[1], top[2]))
                .await;
            p.c.move_to(top).await.unwrap();
        } else {
            p.use_on([X + 4, 99, Z + i]).await;
        }
        p.pump(1500).await;
        assert_eq!(p.shrieks, i as u32, "крик {i} не прозвучал один раз");
        assert!(p.shrieking().await, "крикун не перешёл в shrieking");
        if i == 1 {
            assert_eq!(p.effects, 0, "тьма пришла раньше ответа");
        }
        if i == 2 {
            p.cmd(&format!("tp @s {X}.5 {Y} {}.5", Z + 2)).await;
        }
        // 90 тиков крика, а предупреждение остывает 200.
        p.pump(3600).await;
        assert!(p.effects >= 1, "после крика не наступила тьма");
        assert!(!p.shrieking().await, "крик не кончился");
        if i < 4 {
            assert!(!p.warden_seen, "страж вышел раньше четвёртого крика");
            p.pump(5500).await;
        }
    }
    assert!(p.warden_seen, "страж не появился после 4 предупреждений");
    assert!(p.emerging, "страж не выбирается из земли");
    p.chat.clear();
    p.cmd("execute if entity @e[type=minecraft:warden]").await;
    assert!(p.chat.contains("conditional.pass"), "страж не найден");
    println!("warden_probe: ok");
}
