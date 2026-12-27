//! Иллюзионист: лук из `/summon`, заклинания зеркала (метаданные 17 = 4 и
//! невидимость 1200 тиков) и слепоты на сложной сложности (5 и 400 тиков),
//! затем стрельба из лука.
//!
//! `illusioner_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::{Duration, Instant};

const X: i32 = 4100;
const Y: i32 = 100;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    cb_effect: i32,
    cb_chat: i32,
    illusioner_kind: i32,
    arrow_kind: i32,
    invis_id: i32,
    blind_id: i32,
    illusioner_id: Option<i32>,
    saw_spell_4: bool,
    saw_spell_5: bool,
    saw_invisibility: bool,
    saw_blindness: bool,
    arrows: u32,
    chat: String,
}

fn flatten(v: &Value, out: &mut String) {
    if let Some(s) = v.as_str() {
        out.push_str(s);
        return;
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        out.push_str(s);
    }
    for key in ["with", "extra"] {
        if let Some(args) = v.get(key).and_then(Value::as_array) {
            for arg in args {
                flatten(arg, out);
                out.push(' ');
            }
        }
    }
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn apply_meta(&mut self, body: &[u8]) {
        let Some(illusioner) = self.illusioner_id else {
            return;
        };
        let mut r = Reader::new(body);
        let Ok(entity) = r.var_int() else {
            return;
        };
        while let Ok(index) = r.u8() {
            if index == 0xff {
                break;
            }
            let Ok(kind) = r.var_int() else { break };
            match kind {
                0 | 8 => {
                    let Ok(b) = r.u8() else { return };
                    if entity == illusioner && index == 17 {
                        if b == 4 {
                            self.saw_spell_4 = true;
                        } else if b == 5 {
                            self.saw_spell_5 = true;
                        }
                    }
                }
                1 | 19 | 21 | 22 | 23 | 24 | 25 | 26 | 28 | 29 | 30 | 31 | 33 => {
                    if r.var_int().is_err() {
                        return;
                    }
                }
                2 => {
                    if r.bytes(8).is_err() {
                        return;
                    }
                }
                3 => {
                    if r.bytes(4).is_err() {
                        return;
                    }
                }
                4 => {
                    if r.string(32767).is_err() {
                        return;
                    }
                }
                6 => {
                    if r.bool().is_err() || r.string(32767).is_err() {
                        return;
                    }
                }
                7 => {
                    if r.var_int().is_err() || r.bytes(1).is_err() {
                        return;
                    }
                }
                11 | 16 | 20 | 35 | 36 | 37 | 38 => {
                    if r.var_int().is_err() {
                        return;
                    }
                }
                _ => return,
            }
        }
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.cb_meta {
                self.apply_meta(&body);
            } else if id == self.cb_effect {
                let (Ok(entity), Ok(effect)) = (r.var_int(), r.var_int()) else {
                    continue;
                };
                let (Ok(amplifier), Ok(duration)) = (r.var_int(), r.var_int()) else {
                    continue;
                };
                if effect == self.invis_id
                    && Some(entity) == self.illusioner_id
                    && amplifier == 0
                    && (1100..=1200).contains(&duration)
                {
                    self.saw_invisibility = true;
                }
                if effect == self.blind_id && amplifier == 0 && duration == 400 {
                    self.saw_blindness = true;
                }
            } else if id == self.cb_chat
                && let Ok(component) = text::read_component(&mut r)
            {
                flatten(&component, &mut self.chat);
                self.chat.push('\n');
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
            if let Event::EntitySpawned {
                entity_id, kind, ..
            } = ev
            {
                if kind == self.illusioner_kind {
                    self.illusioner_id = Some(entity_id);
                } else if kind == self.arrow_kind {
                    self.arrows += 1;
                }
            }
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let pid = |reg_name: &str, name: &str| {
        reg[reg_name]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let illusioner_kind = pid("minecraft:entity_type", "minecraft:illusioner");
    let arrow_kind = pid("minecraft:entity_type", "minecraft:arrow");
    let invis_id = pid("minecraft:mob_effect", "minecraft:invisibility");
    let blind_id = pid("minecraft:mob_effect", "minecraft:blindness");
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
    let cb_meta = cb("set_entity_data");
    let cb_effect = cb("update_mob_effect");
    let cb_chat = cb("system_chat");
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        cb_effect,
        cb_chat,
        illusioner_kind,
        arrow_kind,
        invis_id,
        blind_id,
        illusioner_id: None,
        saw_spell_4: false,
        saw_spell_5: false,
        saw_invisibility: false,
        saw_blindness: false,
        arrows: 0,
        chat: String::new(),
    };
    p.c.capture_also = vec![cb_meta, cb_effect, cb_chat];
    p.pump(1200).await;

    for line in [
        "difficulty hard".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        "clear @s".to_string(),
        "kill @e[type=!minecraft:player,distance=..64]".to_string(),
        "time set noon".to_string(),
        "gamerule mobGriefing true".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X - 4,
            Y - 1,
            Z - 4,
            X + 6,
            Y - 1,
            Z + 4
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 4,
            Z - 4,
            X + 6,
            Y + 4,
            Z + 4
        ),
        format!("tp @s {}.5 {Y} {}.5 90 0", X + 5, Z),
    ] {
        p.cmd(&line).await;
    }
    p.c.confirm_loaded().await.unwrap();
    p.cmd(&format!("summon minecraft:illusioner {X}.5 {Y} {Z}.5"))
        .await;
    for _ in 0..30 {
        if p.illusioner_id.is_some() {
            break;
        }
        p.pump(100).await;
    }
    assert!(p.illusioner_id.is_some(), "иллюзионист не появился");

    // `/summon` без NBT зовёт `finalizeSpawn`: в главной руке лук.
    p.chat.clear();
    p.cmd("data get entity @e[type=minecraft:illusioner,distance=..16,sort=nearest,limit=1]")
        .await;
    assert!(
        p.chat.contains("minecraft:bow"),
        "у иллюзиониста нет лука в руке: {}",
        p.chat
    );
    println!("illusioner bow ok");

    let deadline = Instant::now() + Duration::from_secs(15);
    while !(p.saw_spell_4 && p.saw_spell_5 && p.saw_invisibility && p.saw_blindness && p.arrows > 0)
        && Instant::now() < deadline
    {
        p.pump(100).await;
    }
    assert!(
        p.saw_spell_4,
        "метаданные 17 не приняли значение 4 (зеркало)"
    );
    assert!(
        p.saw_spell_5,
        "метаданные 17 не приняли значение 5 (слепота)"
    );
    assert!(
        p.saw_invisibility,
        "иллюзионист не получил невидимость на 1200 тиков"
    );
    assert!(p.saw_blindness, "цель не получила слепоту на 400 тиков");
    assert!(p.arrows > 0, "иллюзионист не выстрелил из лука");
    println!("illusioner mirror/blindness metadata and effects ok");
    println!("illusioner bow shot ok ({} arrows)", p.arrows);

    p.cmd("kill @e[type=!minecraft:player]").await;
    println!("illusioner_probe: ok");
}
