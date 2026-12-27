//! Дракон Края: удары по частям тела (`id + 1…+8`), облёт острова, посадка и
//! дыхание в `SITTING_FLAMING` (несколько облаков подряд), смерть с опытом.
//!
//! `dragon_phases_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_add: i32,
    cb_meta: i32,
    cb_chat: i32,
    cloud_type: i32,
    breath_particle: i32,
    clouds: std::collections::HashSet<i32>,
    chat: String,
    breath_clouds: i32,
    sb_attack: i32,
    dragon_type: i32,
    orb_type: i32,
    dragon: i32,
    orbs: i32,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.cb_add {
                let (Ok(entity), Ok(_uuid)) = (r.var_int(), r.bytes(16)) else {
                    continue;
                };
                let kind = r.var_int().ok();
                if kind == Some(self.cloud_type) {
                    self.clouds.insert(entity);
                } else if kind == Some(self.dragon_type) {
                    self.dragon = entity;
                } else if kind == Some(self.orb_type) {
                    self.orbs += 1;
                }
            } else if id == self.cb_meta {
                let Ok(entity) = r.var_int() else { continue };
                if !self.clouds.contains(&entity) {
                    continue;
                }
                while let Ok(index) = r.u8() {
                    let Ok(kind) = r.var_int() else { break };
                    match kind {
                        0 => {
                            if r.u8().is_err() {
                                break;
                            }
                        }
                        1 => {
                            if r.var_int().is_err() {
                                break;
                            }
                        }
                        3 => {
                            if r.f32().is_err() {
                                break;
                            }
                        }
                        8 => {
                            if r.bool().is_err() {
                                break;
                            }
                        }
                        16 => {
                            if index == 10
                                && r.var_int().ok() == Some(self.breath_particle)
                                && self.clouds.remove(&entity)
                            {
                                self.breath_clouds += 1;
                            }
                        }
                        _ => break,
                    }
                }
            } else if id == self.cb_chat
                && let Ok(component) = text::read_component(&mut r)
            {
                flatten(&component, &mut self.chat);
                self.chat.push(' ');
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
        self.pump(250).await;
    }

    async fn dragon_health(&mut self) -> Option<f64> {
        self.chat.clear();
        self.cmd("execute in minecraft:the_end run data get entity @e[type=minecraft:ender_dragon,limit=1] Health")
            .await;
        // Аргументы `commands.data.entity.get`: последнее число — здоровье.
        let last = self.chat.split_whitespace().rev();
        last.filter_map(|w| w.parse().ok()).next()
    }

    /// Удар полным замахом по части `part` (0 — голова); сколько снял.
    async fn strike(&mut self, part: i32) -> f64 {
        let before = self.dragon_health().await.expect("дракона нет");
        self.pump(1500).await;
        let mut w = self.packet(self.sb_attack);
        w.var_int(self.dragon + 1 + part);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
        before - self.dragon_health().await.unwrap_or(0.0)
    }

    async fn dragon_pos(&mut self) -> Option<[f64; 3]> {
        self.chat.clear();
        self.cmd("execute in minecraft:the_end run data get entity @e[type=minecraft:ender_dragon,limit=1]")
            .await;
        let i = self.chat.rfind("Pos:[")? + "Pos:[".len();
        let rest = &self.chat[i..];
        let end = rest.find(']')?;
        let mut it = rest[..end].split(',');
        let x = it.next()?.trim_end_matches('d').parse().ok()?;
        let y = it.next()?.trim_end_matches('d').parse().ok()?;
        let z = it.next()?.trim_end_matches('d').parse().ok()?;
        Some([x, y, z])
    }
}

fn flatten(v: &serde_json::Value, out: &mut String) {
    if v.is_number() {
        out.push_str(&v.to_string());
        return;
    }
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

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let pid = |reg_name: &str, name: &str| {
        reg[reg_name]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let cb_add = cb("add_entity");
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![cb_add, cb_meta, cb_chat];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_add,
        cb_meta,
        cb_chat,
        cloud_type: pid("minecraft:entity_type", "minecraft:area_effect_cloud"),
        breath_particle: pid("minecraft:particle_type", "minecraft:dragon_breath"),
        clouds: std::collections::HashSet::new(),
        chat: String::new(),
        breath_clouds: 0,
        sb_attack: sb("attack"),
        dragon_type: pid("minecraft:entity_type", "minecraft:ender_dragon"),
        orb_type: pid("minecraft:entity_type", "minecraft:experience_orb"),
        dragon: 0,
        orbs: 0,
    };
    p.pump(1500).await;

    for line in [
        "difficulty easy".to_string(),
        "gamemode creative".to_string(),
        "effect clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
        "execute in minecraft:the_end run fill -8 69 -8 8 69 8 minecraft:stone".to_string(),
        "execute in minecraft:the_end run fill -8 70 -8 8 120 8 minecraft:air".to_string(),
        "execute in minecraft:the_end run tp @s 0.5 70 6.5 180 0".to_string(),
        "execute in minecraft:the_end run kill @e[type=minecraft:ender_dragon]".to_string(),
        "execute in minecraft:the_end run kill @e[type=minecraft:end_crystal]".to_string(),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();

    // Части тела: голова в 6.5 блоках по курсу. Алмазный меч снимает 7:
    // голове всё, телу четверть и единица.
    p.cmd("execute in minecraft:the_end run tp @s 0.5 70 9.5 180 0")
        .await;
    p.c.confirm_loaded().await.unwrap();
    p.cmd("item replace entity @s weapon.mainhand with minecraft:diamond_sword")
        .await;
    p.cmd("execute in minecraft:the_end run summon minecraft:ender_dragon 0.5 70 0.5 {NoAI:1b,DragonPhase:0,Rotation:[180f,0f]}")
        .await;
    p.pump(500).await;
    let head = p.strike(0).await;
    p.cmd("execute in minecraft:the_end run tp @s 0.5 70 4.5 180 0")
        .await;
    p.c.confirm_loaded().await.unwrap();
    let body = p.strike(2).await;
    assert!((head - 7.0).abs() < 0.01, "удар в голову снял {head}");
    assert!((body - 2.75).abs() < 0.01, "удар в туловище снял {body}");
    println!("dragon parts ok (head {head}, body {body})");
    p.cmd("execute in minecraft:the_end run kill @e[type=minecraft:ender_dragon]")
        .await;
    p.cmd("execute in minecraft:the_end run kill @e[type=minecraft:end_crystal]")
        .await;
    p.cmd("execute in minecraft:the_end run tp @s 0.5 70 6.5 180 0")
        .await;
    p.c.confirm_loaded().await.unwrap();

    // `DragonHoldingPatternPhase`: облёт колец в стороне от центра.
    p.cmd("execute in minecraft:the_end run summon minecraft:ender_dragon 0.5 110 0.5 {PersistenceRequired:1b,DragonPhase:0}")
        .await;
    let mut far: f64 = 0.0;
    for _ in 0..40 {
        p.pump(250).await;
        let pos = p.dragon_pos().await.expect("дракон не появился");
        far = far.max(pos[0].hypot(pos[2]));
        if far > 18.0 {
            break;
        }
    }
    assert!(far > 18.0, "дракон не облетает остров: {far:.1}");
    println!("dragon flight ok (r={far:.1})");

    // Игрока в творческом режиме сидящий дракон не замечает.
    p.cmd("effect give @s minecraft:resistance infinite 5")
        .await;
    p.cmd("gamemode survival").await;
    // Посадка и дыхание: облако появляется только в sitting flaming.
    let mut waited = 0;
    while p.breath_clouds == 0 && waited < 400 {
        p.pump(250).await;
        waited += 1;
    }
    assert!(p.breath_clouds > 0, "дракон не дышал после посадки");
    let pos = p.dragon_pos().await.expect("дракон исчез");
    let radius = (pos[0] * pos[0] + pos[2] * pos[2]).sqrt();
    assert!(
        pos[1] <= 76.0 && radius < 8.0,
        "дыхание не в sitting flaming: {pos:?} (r={radius:.1})"
    );
    println!(
        "dragon landing + breath ok (y={}, r={radius:.1}, clouds={})",
        pos[1], p.breath_clouds
    );

    // Следующий цикл scanning → attacking → flaming снова дышит.
    let before = p.breath_clouds;
    let mut waited = 0;
    while p.breath_clouds <= before && waited < 200 {
        p.pump(250).await;
        waited += 1;
    }
    assert!(
        p.breath_clouds > before,
        "повторного дыхания в фазах нет: {}",
        p.breath_clouds
    );
    println!("dragon flaming cycle ok (clouds={})", p.breath_clouds);

    // Смертельный удар: 1 HP, полёт к подиуму, 200 тиков смерти и опыт.
    p.cmd("execute in minecraft:the_end run kill @e[type=minecraft:ender_dragon]")
        .await;
    p.cmd("execute in minecraft:the_end run tp @s 0.5 70 9.5 180 0")
        .await;
    p.c.confirm_loaded().await.unwrap();
    p.cmd("execute in minecraft:the_end run summon minecraft:ender_dragon 0.5 70 0.5 {NoAI:1b,Health:5f,DragonPhase:0,Rotation:[180f,0f]}")
        .await;
    p.pump(500).await;
    let lost = p.strike(0).await;
    assert!((lost - 4.0).abs() < 0.01, "должен остаться 1 HP: -{lost}");
    p.orbs = 0;
    p.cmd("execute in minecraft:the_end run data merge entity @e[type=minecraft:ender_dragon,limit=1] {NoAI:0b}")
        .await;
    let mut waited = 0;
    while p.dragon_health().await.is_some() && waited < 160 {
        p.pump(250).await;
        waited += 1;
    }
    assert!(waited < 160, "дракон не умер");
    // Тело поднимается ещё 200 тиков и с 155-го раздаёт опыт.
    p.pump(11_000).await;
    assert!(p.orbs > 0, "дракон не отдал опыт");
    println!("dragon death ok (orbs={})", p.orbs);
    println!("dragon_phases_probe: ok");
}
