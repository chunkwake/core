//! `summoned_entity` для дракона Края: убить дракона, поставить четыре
//! кристалла по сторонам портала и получить `end/respawn_dragon`.
//!
//! `adv_dragon_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::collections::HashMap;
use std::time::Duration;

const ADV: &str = "minecraft:end/respawn_dragon";
const CRITERION: &str = "summoned_dragon";

fn pack_pos([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3ffffff) << 38) | ((z as i64 & 0x3ffffff) << 12) | (y as i64 & 0xfff)
}

struct Probe {
    c: Client,
    sb_command: i32,
    sb_use_on: i32,
    sb_select: i32,
    cb_add_entity: i32,
    cb_chat: i32,
    chat: String,
    dragon_type: i32,
    dragon: Option<i32>,
    seq: i32,
    adv: HashMap<String, Vec<String>>,
}

fn flatten(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(n) = v.as_i64() {
        return n.to_string();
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

    /// Условие `/execute` в Крае.
    async fn holds(&mut self, condition: &str) -> bool {
        self.chat.clear();
        self.cmd(&format!(
            "execute in minecraft:the_end {condition} run tellraw @s \"holds\""
        ))
        .await;
        self.chat.contains("holds")
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&flatten(&component));
                    self.chat.push('\n');
                }
                continue;
            }
            if id != self.cb_add_entity {
                continue;
            }
            let mut r = Reader::new(&body);
            let Ok(entity) = r.var_int() else { continue };
            if r.bytes(16).is_err() {
                continue;
            }
            let Ok(ty) = r.var_int() else { continue };
            if ty == self.dragon_type {
                self.dragon = Some(entity);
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
            if let Event::Advancements {
                reset, progress, ..
            } = ev
            {
                if reset {
                    self.adv.clear();
                }
                for (id, criteria) in progress {
                    if criteria.is_empty() {
                        self.adv.remove(&id);
                    } else {
                        self.adv.entry(id).or_default().extend(criteria);
                    }
                }
            }
        }
        self.drain();
    }

    fn done(&self) -> bool {
        self.adv
            .get(ADV)
            .is_some_and(|v| v.iter().any(|c| c == CRITERION))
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
        self.pump(120).await;
    }

    async fn use_on(&mut self, pos: [i32; 3]) {
        self.seq += 1;
        let mut w = self.packet(self.sb_use_on);
        w.var_int(0)
            .i64(pack_pos(pos))
            .var_int(1)
            .f32(0.5)
            .f32(1.0)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(500).await;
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
    let dragon_type =
        reg["minecraft:entity_type"]["entries"]["minecraft:ender_dragon"]["protocol_id"]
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
    let cb_add_entity = cb("add_entity");
    let cb_chat = cb("system_chat");
    c.capture_also = vec![cb_add_entity, cb_chat];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_use_on: sb("use_item_on"),
        sb_select: sb("set_carried_item"),
        cb_add_entity,
        cb_chat,
        chat: String::new(),
        dragon_type,
        dragon: None,
        seq: 0,
        adv: HashMap::new(),
    };
    p.pump(2000).await;

    let setup: Vec<String> = vec![
        "difficulty normal".into(),
        "gamemode creative".into(),
        "effect clear @s".into(),
        // Площадка в Крае и сам игрок.
        // Сначала переходим в Край (загружает чанки), только потом правим блоки.
        "execute in minecraft:the_end run tp @s 24.5 127 24.5 0 20".into(),
        "execute in minecraft:the_end run fill 20 126 20 28 126 28 minecraft:stone".into(),
        format!("advancement revoke @s only {ADV}"),
        "advancement grant @s only minecraft:end/kill_dragon".into(),
    ];
    for line in setup {
        p.cmd(&line).await;
    }
    p.pump(1500).await;

    // Естественный дракон и неактивный портал (`scanState`).
    for _ in 0..100 {
        if p.holds("if entity @e[type=minecraft:ender_dragon]").await {
            break;
        }
        p.pump(200).await;
    }
    let mut ring = None;
    for y in 50..80 {
        if p.holds(&format!(
            "if block 3 {y} 0 minecraft:bedrock if block 0 {y} 3 minecraft:bedrock if block 1 {y} 0 minecraft:air"
        ))
        .await
        {
            ring = Some(y);
        }
    }
    let y = ring.expect("нет неактивного портала");
    println!("natural fight ok (portal y={y})");

    // Смерть: портал, яйцо и первый шлюз.
    p.cmd("execute in minecraft:the_end run kill @e[type=minecraft:ender_dragon]")
        .await;
    p.pump(1200).await;
    let active = format!("if block 1 {y} 0 minecraft:end_portal");
    assert!(p.holds(&active).await, "портал не открылся");
    let egg = format!("if block 0 {} 0 minecraft:dragon_egg", y + 4);
    assert!(p.holds(&egg).await, "нет драконьего яйца");
    let mut gateway = None;
    for n in 0..20 {
        let a = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 20.0 * f64::from(n));
        let at = [
            (96.0 * a.cos()).floor() as i32,
            (96.0 * a.sin()).floor() as i32,
        ];
        let block = format!("if block {} 75 {} minecraft:end_gateway", at[0], at[1]);
        if p.holds(&block).await {
            assert!(gateway.is_none(), "открылось больше одного шлюза");
            gateway = Some(at);
        }
    }
    let gateway = gateway.expect("шлюз не открылся");
    println!("dragon death ok (gateway {gateway:?})");

    // Четыре кристалла на бедроке портала.
    p.cmd("execute in minecraft:the_end run item replace entity @s hotbar.0 with minecraft:end_crystal 4")
        .await;
    // Предыдущие пробы могли оставить выбранным другой слот.
    p.select(0).await;
    p.dragon = None;
    for (x, z) in [(3, 0), (-3, 0), (0, 3), (0, -3)] {
        p.cmd(&format!(
            "execute in minecraft:the_end run tp @s {}.5 {} {}.5 0 20",
            x * 2,
            y + 1,
            z * 2
        ))
        .await;
        p.pump(250).await;
        p.use_on([x, y, z]).await;
    }
    p.pump(1000).await;
    assert!(
        !p.holds(&active).await,
        "портал не погас на время возрождения"
    );
    let aimed = "if entity @e[type=minecraft:end_crystal,nbt={beam_target:[I;0,128,0]}]";
    assert!(p.holds(aimed).await, "лучи не направлены в небо");
    assert!(p.dragon.is_none(), "дракон прилетел без возрождения");
    // Стадии: 100 тиков, десять шипов по 40 и ещё 100.
    let from = tokio::time::Instant::now();
    while p.dragon.is_none() && from.elapsed() < Duration::from_secs(45) {
        p.pump(250).await;
    }
    let took = from.elapsed().as_secs_f32();
    let dragon = p
        .dragon
        .expect("add_entity возрождённого дракона не пришёл");
    assert!((24.0..36.0).contains(&took), "возрождение заняло {took} с");
    p.pump(500).await;
    assert!(p.done(), "respawn_dragon не закрылся: {:?}", p.adv.get(ADV));
    let left = "if entity @e[type=minecraft:end_crystal,x=0,y=60,z=0,distance=..12]";
    assert!(!p.holds(left).await, "кристаллы портала не взорвались");
    let beams = "if entity @e[type=minecraft:end_crystal,nbt={Invulnerable:1b}]";
    assert!(
        !p.holds(beams).await,
        "кристаллы шипов остались неуязвимыми"
    );
    println!("respawned dragon entity {dragon} after {took:.1} s");

    // Шлюз переносит на внешние острова и ставит там обратный.
    p.cmd(&format!(
        "execute in minecraft:the_end run tp @s {} 75 {}",
        f64::from(gateway[0]) + 0.5,
        f64::from(gateway[1]) + 0.5
    ))
    .await;
    let mut out = false;
    for _ in 0..40 {
        p.pump(250).await;
        out = !p.holds("if entity @a[x=0,y=75,z=0,distance=..600]").await;
        if out {
            break;
        }
    }
    assert!(out, "шлюз не перенёс на внешние острова");
    println!("gateway travel ok");

    // Возвращаем игрока в Верхний мир: иначе следующие пробы работают в Крае
    // (там нет небесного света и другая местность).
    p.cmd("execute in minecraft:overworld run tp @s 0.5 100 0.5 0 0")
        .await;
    p.pump(600).await;
    println!("adv_dragon: ok");
}
