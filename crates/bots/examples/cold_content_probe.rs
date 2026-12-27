//! Новое содержимое 26.4: хрупкий лёд, сосульки, заморозка, ледяной шар,
//! обмороженный и превращения в рыхлом снегу, плейлист проигрывателя.
//!
//! `cold_content_probe <addr> <packets.json> <registries.json> [имя сценария]`. Каждый
//! сценарий — команды подготовки и условие `execute`, которого бот ждёт.
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_use: i32,
    cb_chat: i32,
    cb_open: i32,
    cb_data: i32,
    chat: String,
    /// Последнее открытое окно: тип меню и свойство 0.
    window: (i32, i16),
}

fn flatten(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    let mut out = String::new();
    for key in ["text", "translate"] {
        if let Some(s) = v.get(key).and_then(serde_json::Value::as_str) {
            out.push_str(s);
        }
    }
    if let Some(args) = v.get("with").and_then(serde_json::Value::as_array) {
        for arg in args {
            out.push(' ');
            out.push_str(&flatten(arg));
        }
    }
    out
}

impl Probe {
    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(event) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            if let Err(e) = event {
                println!("соединение: {e}");
                std::process::exit(2);
            }
        }
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.cb_open {
                r.var_int().unwrap();
                self.window = (r.var_int().unwrap(), i16::MIN);
            } else if id == self.cb_data {
                r.var_int().unwrap();
                if r.u16().unwrap() == 0 {
                    self.window.1 = r.u16().unwrap() as i16;
                }
            }
            if id == self.cb_chat
                && let Ok(component) = text::read_component(&mut Reader::new(&body))
            {
                self.chat.push_str(&flatten(&component));
                self.chat.push('\n');
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(60).await;
    }

    /// Клик пустой рукой по верхней грани блока.
    async fn click(&mut self, pos: [i32; 3]) {
        let mut w = Writer::new();
        w.var_int(self.sb_use).var_int(0);
        w.i64(chunkwake_protocol::play::pack_block_pos(pos));
        w.var_int(1).f32(0.5).f32(1.0).f32(0.5);
        w.u8(0).u8(0).var_int(1);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    /// Ждать, пока `execute <cond>` не станет верным.
    async fn wait(&mut self, cond: &str, secs: u64) -> bool {
        for _ in 0..secs * 4 {
            self.chat.clear();
            self.cmd(&format!("execute {cond} run tellraw @s \"СБЫЛОСЬ\""))
                .await;
            self.pump(190).await;
            if self.chat.contains("СБЫЛОСЬ") {
                return true;
            }
        }
        false
    }
}

struct Case {
    name: &'static str,
    setup: Vec<String>,
    cond: &'static str,
    secs: u64,
    want: bool,
}

fn case(name: &'static str, setup: &[&str], cond: &'static str, secs: u64, want: bool) -> Case {
    Case {
        name,
        setup: setup.iter().map(|s| (*s).to_owned()).collect(),
        cond,
        secs,
        want,
    }
}

fn cases() -> Vec<Case> {
    let snow = "fill 10 100 10 12 102 12 minecraft:powder_snow";
    // `Skeleton.tick` считает холод до движения: в первый тик он ещё не в
    // снегу, и записанный счётчик сбрасывается. Поэтому он дописывается потом.
    let turns = |name, who: &str, tag: &str, cond| Case {
        name,
        setup: vec![
            snow.to_owned(),
            format!("summon minecraft:{who} 11.5 100.0 11.5 {{PersistenceRequired:1b}}"),
            format!(
                "data merge entity @e[type=minecraft:{who},limit=1,sort=nearest] {{FreezingTime:1,{tag}:20}}"
            ),
        ],
        cond,
        secs: 8,
        want: true,
    };
    // Столб для сталактита: вода в стеклянном стакане над корнем.
    let hanging = |root: &str, tip: &str| {
        vec![
            "fill 5 106 5 7 108 7 minecraft:glass".to_owned(),
            format!("setblock 6 106 6 minecraft:{root}"),
            "setblock 6 107 6 minecraft:water".to_owned(),
            format!("setblock 6 105 6 minecraft:{tip}[vertical_direction=down]"),
        ]
    };
    let grows = |name, root, tip, cond| Case {
        name,
        setup: hanging(root, tip)
            .into_iter()
            .chain([
                "gamerule random_tick_speed 1500".to_owned(),
                "tick sprint 3000".to_owned(),
            ])
            .collect(),
        cond,
        secs: 25,
        want: true,
    };
    vec![
        grows(
            "капельник растёт",
            "dripstone_block",
            "pointed_dripstone",
            "if block 6 104 6 minecraft:pointed_dripstone[vertical_direction=down] unless block 6 105 6 minecraft:pointed_dripstone[thickness=tip]",
        ),
        grows(
            "под капельником растёт сталагмит",
            "dripstone_block",
            "pointed_dripstone",
            "if block 6 100 6 minecraft:pointed_dripstone[vertical_direction=up]",
        ),
        grows(
            "сосулька растёт",
            "packed_ice",
            "icicle",
            "if block 6 104 6 minecraft:icicle[vertical_direction=down] if block 6 100 6 minecraft:air",
        ),
        case(
            "сосулька тает у света",
            &[
                "setblock 6 106 6 minecraft:packed_ice",
                "setblock 6 105 6 minecraft:icicle[vertical_direction=down,thickness=frustum]",
                "setblock 6 104 6 minecraft:icicle[vertical_direction=down]",
                "setblock 7 104 6 minecraft:glowstone",
                "gamerule random_tick_speed 1500",
            ],
            "if block 6 104 6 minecraft:air",
            15,
            true,
        ),
        turns(
            "зомби мёрзнет",
            "zombie",
            "FrostbiteConversionTime",
            "if entity @e[type=minecraft:frostbite,distance=..40]",
        ),
        turns(
            "кадавр мёрзнет",
            "husk",
            "FrostbiteConversionTime",
            "if entity @e[type=minecraft:zombie,distance=..40]",
        ),
        turns(
            "утопленник мёрзнет",
            "drowned",
            "FrostbiteConversionTime",
            "if entity @e[type=minecraft:zombie,distance=..40]",
        ),
        turns(
            "скелет мёрзнет",
            "skeleton",
            "StrayConversionTime",
            "if entity @e[type=minecraft:stray,distance=..40]",
        ),
        case(
            "зомби в кожаных сапогах не мёрзнет",
            &[
                snow,
                "summon minecraft:zombie 11.5 100.0 11.5 {PersistenceRequired:1b,equipment:{feet:{id:\"minecraft:leather_boots\",count:1}}}",
            ],
            "if entity @e[type=minecraft:zombie,distance=..40,nbt={FreezingTime:-1}]",
            4,
            true,
        ),
        case(
            "обмороженный тонет",
            &[
                "fill 9 100 9 13 104 13 minecraft:glass",
                "fill 10 100 10 12 103 12 minecraft:water",
                "summon minecraft:frostbite 11.5 100.0 11.5 {PersistenceRequired:1b,InWaterTime:1,DrownedConversionTime:20}",
            ],
            "if entity @e[type=minecraft:zombie,distance=..40]",
            8,
            true,
        ),
        case(
            "обмороженный бросает шар",
            &[
                "gamemode survival",
                "effect give @s minecraft:resistance 60 4",
                "summon minecraft:frostbite 12.5 100.0 0.5 {PersistenceRequired:1b,equipment:{mainhand:{id:\"minecraft:ice_ball\",count:1}}}",
            ],
            "if entity @e[type=minecraft:ice_ball,distance=..40]",
            10,
            true,
        ),
        case(
            "удар обмороженного морозит",
            &[
                "gamemode survival",
                "effect give @s minecraft:regeneration 60 4",
                "summon minecraft:frostbite 2.5 100.0 0.5 {PersistenceRequired:1b}",
            ],
            "if predicate {condition:\"minecraft:entity_properties\",entity:\"this\",predicate:{effects:{\"minecraft:freezing\":{}}}}",
            10,
            true,
        ),
        case(
            "заморозка ранит",
            &["gamemode survival", "effect give @s minecraft:freezing 30"],
            "unless entity @s[nbt={Health:20.0f}]",
            12,
            true,
        ),
        case(
            "хрупкий лёд ломается под коровой",
            &[
                "setblock 6 101 6 minecraft:air",
                "fill 5 103 5 7 103 7 minecraft:brittle_ice",
                "fill 5 104 5 7 105 7 minecraft:barrier hollow",
                "fill 6 104 6 6 105 6 minecraft:air",
                "summon minecraft:cow 6.5 104.0 6.5 {PersistenceRequired:1b}",
            ],
            "if block 6 103 6 minecraft:air",
            12,
            true,
        ),
        case(
            "хрупкий лёд держит обмороженного",
            &[
                "fill 5 103 5 7 103 7 minecraft:brittle_ice",
                "summon minecraft:frostbite 6.5 104.0 6.5 {PersistenceRequired:1b,NoGravity:0b}",
            ],
            "unless block 6 103 6 minecraft:brittle_ice",
            5,
            false,
        ),
        case(
            "сосулька срывается без опоры",
            &[
                "setblock 6 106 6 minecraft:stone",
                "setblock 6 105 6 minecraft:icicle[vertical_direction=down]",
                "setblock 6 106 6 minecraft:air",
            ],
            "if block 6 105 6 minecraft:air",
            4,
            true,
        ),
        case(
            "сундук сверху включает плейлист",
            &[
                "setblock 6 100 6 minecraft:jukebox",
                "setblock 6 101 6 minecraft:chest{Items:[{Slot:3b,id:\"minecraft:music_disc_11\",count:1},{Slot:9b,id:\"minecraft:music_disc_cat\",count:1}]}",
            ],
            "if block 6 100 6 minecraft:jukebox[playlist_mode=true,has_record=true]{playlist_position:3,RecordItem:{id:\"minecraft:music_disc_11\"}}",
            3,
            true,
        ),
        case(
            "плейлист переходит к следующей",
            &["*", "tick sprint 1500"],
            "if block 6 100 6 minecraft:jukebox{playlist_position:9,RecordItem:{id:\"minecraft:music_disc_cat\"}} if block 6 101 6 minecraft:chest{Items:[{Slot:9b,id:\"minecraft:music_disc_11\"}]}",
            30,
            true,
        ),
        case(
            "окно плейлиста",
            &["*", "clear @s", "tp @s 4.5 100 6.5", "ОКНО"],
            "if entity @s",
            2,
            true,
        ),
        case(
            "без сундука режим гаснет",
            &["*", "setblock 6 101 6 minecraft:air"],
            "if block 6 100 6 minecraft:jukebox[playlist_mode=false,has_record=true]",
            3,
            true,
        ),
    ]
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let mut c = Client::connect(
        &a[1],
        "probe",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_chat = table
        .id(State::Play, Direction::Clientbound, "system_chat")
        .unwrap();
    let cb = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let (cb_open, cb_data) = (cb("open_screen"), cb("container_set_data"));
    c.capture_also = vec![cb_chat, cb_open, cb_data];
    // `MenuType.JUKEBOX` из реестра сборки.
    let registries: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&a[3]).unwrap()).unwrap();
    let menu = registries["minecraft:menu"]["entries"]["minecraft:jukebox"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let mut p = Probe {
        c,
        sb_command: table
            .id(State::Play, Direction::Serverbound, "chat_command")
            .unwrap(),
        sb_use: table
            .id(State::Play, Direction::Serverbound, "use_item_on")
            .unwrap(),
        cb_chat,
        cb_open,
        cb_data,
        chat: String::new(),
        window: (-1, i16::MIN),
    };
    p.pump(1500).await;
    let mut bad = 0;
    for case in cases() {
        if a.get(4)
            .is_some_and(|only| !case.name.contains(only.as_str()))
        {
            continue;
        }
        let keep = case.setup.first().is_some_and(|s| s == "*");
        if !keep {
            for line in [
                "gamemode creative",
                "difficulty normal",
                "time set midnight",
                "weather clear",
                "gamerule minecraft:spawn_mobs false",
                "gamerule random_tick_speed 3",
                "effect clear @s",
                "kill @e[type=!minecraft:player,distance=..200]",
                "tp @s 0.5 100 0.5",
                "fill -3 100 -3 18 110 18 minecraft:air",
                "fill -3 99 -3 18 99 18 minecraft:stone",
            ] {
                p.cmd(line).await;
            }
        }
        p.chat.clear();
        let mut window = true;
        for line in case.setup.iter().filter(|s| *s != "*") {
            if line == "ОКНО" {
                p.click([6, 101, 6]).await;
                window = p.window == (menu, 9);
                println!("    меню {}, позиция {}", p.window.0, p.window.1);
            } else {
                p.cmd(line).await;
            }
        }
        p.pump(100).await;
        let said = p.chat.trim().replace('\n', " | ");
        let got = p.wait(case.cond, case.secs).await;
        let ok = got == case.want && window;
        bad += i32::from(!ok);
        println!("{} {}", if ok { "ок " } else { "НЕТ" }, case.name);
        if !ok {
            println!("    {said}");
            // Что есть на самом деле.
            for line in [
                "execute as @e[type=!minecraft:player,distance=..40,limit=1] run data get entity @s",
                "time query gametime",
                "tick query",
                "data get block 6 100 6",
                "data get block 6 101 6",
            ] {
                p.chat.clear();
                p.cmd(line).await;
                p.pump(150).await;
                println!("    {line}: {}", p.chat.trim());
            }
        }
    }
    println!(
        "{}",
        if bad == 0 {
            "всё сошлось"
        } else {
            "есть расхождения"
        }
    );
    std::process::exit(i32::from(bad != 0));
}
