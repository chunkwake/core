//! Счастливый гаст: упряжь, седоки, полёт, покой, поводки, ножницы, лечение,
//! детёныш из сушёного гаста и раздатчик.
//!
//! `happy_ghast_probe <addr> <packets.json> <registries.json> [ride|leash|life|dried]`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    sb: [i32; 6],
    cb_chat: i32,
    ghast_kind: i32,
    chat: String,
    /// Последний гаст, корова и седоки, о которых рассказал сервер.
    ghast: i32,
    cow: i32,
    cow_kind: i32,
    riders: Vec<i32>,
    seen: [f64; 3],
    /// Счётчики статистики и номера нужного.
    stats: std::collections::HashMap<(i32, i32), i32>,
    custom: i32,
    ghast_cm: i32,
}

impl Probe {
    async fn join(addr: &str, name: &str, table: &PacketTable, reg: &serde_json::Value) -> Self {
        let ids = Ids::load(table).unwrap();
        let mut c = Client::connect(
            addr,
            name,
            ids,
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap();
        let cb_chat = table
            .id(State::Play, Direction::Clientbound, "system_chat")
            .unwrap();
        c.capture_also = vec![cb_chat];
        let id = |registry: &str, n: &str| {
            reg[registry]["entries"][n]["protocol_id"].as_i64().unwrap() as i32
        };
        let kind = |n: &str| id("minecraft:entity_type", n);
        Self {
            c,
            sb: [
                "chat_command",
                "interact",
                "move_vehicle",
                "player_input",
                "set_carried_item",
                "move_player_rot",
            ]
            .map(|n| table.id(State::Play, Direction::Serverbound, n).unwrap()),
            cb_chat,
            ghast_kind: kind("minecraft:happy_ghast"),
            cow_kind: kind("minecraft:cow"),
            chat: String::new(),
            ghast: -1,
            cow: -1,
            riders: Vec::new(),
            seen: [0.0; 3],
            stats: std::collections::HashMap::default(),
            custom: id("minecraft:stat_type", "minecraft:custom"),
            ghast_cm: id("minecraft:custom_stat", "minecraft:happy_ghast_one_cm"),
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(event) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            match event {
                Ok(Event::EntitySpawned {
                    entity_id, kind, ..
                }) => {
                    if kind == self.ghast_kind {
                        self.ghast = entity_id;
                    } else if kind == self.cow_kind {
                        self.cow = entity_id;
                    }
                }
                Ok(Event::EntityPassengers {
                    vehicle,
                    passengers,
                }) if vehicle == self.ghast => self.riders = passengers,
                Ok(Event::Position(p)) => self.seen = p,
                Ok(Event::Stats { stats }) => self.stats.extend(stats),
                Ok(_) => {}
                Err(e) => {
                    println!("соединение: {e}");
                    std::process::exit(2);
                }
            }
        }
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat
                && let Ok(component) = text::read_component(&mut Reader::new(&body))
            {
                self.chat.push_str(&component.to_string());
                self.chat.push('\n');
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.sb[0]);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(60).await;
    }

    async fn all(&mut self, lines: &[&str]) {
        for line in lines {
            self.cmd(line).await;
        }
        self.pump(200).await;
    }

    async fn hold(&mut self, item: &str) {
        self.cmd(&format!(
            "item replace entity @s weapon.mainhand with minecraft:{item}"
        ))
        .await;
    }

    async fn click(&mut self, id: i32, sneaking: bool) {
        self.sneak(sneaking).await;
        let mut w = Writer::new();
        w.var_int(self.sb[1]).var_int(id).var_int(0).u8(0);
        w.bool(sneaking);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
        self.sneak(false).await;
    }

    async fn sneak(&mut self, on: bool) {
        let mut w = Writer::new();
        w.var_int(self.sb[3]).u8(if on { 0x20 } else { 0 });
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    /// Вести гаста из `from` на `step` за пакет.
    async fn fly(&mut self, from: [f64; 3], step: [f64; 3], packets: usize) -> [f64; 3] {
        let mut p = from;
        for _ in 0..packets {
            for i in 0..3 {
                p[i] += step[i];
            }
            let mut w = Writer::new();
            w.var_int(self.sb[2]).f64(p[0]).f64(p[1]).f64(p[2]);
            w.f32(0.0).f32(0.0).bool(false);
            self.c.send_raw(&w.buf).await.unwrap();
            // Седок каждый тик шлёт и свой взгляд.
            let mut w = Writer::new();
            w.var_int(self.sb[5]).f32(0.0).f32(0.0).u8(0);
            self.c.send_raw(&w.buf).await.unwrap();
            self.pump(50).await;
        }
        p
    }

    /// Ждать, пока `execute <cond>` не станет верным.
    async fn wait(&mut self, cond: &str, secs: u64) -> bool {
        for _ in 0..secs * 4 {
            self.chat.clear();
            self.cmd(&format!("execute {cond} run tellraw @a \"СБЫЛОСЬ\""))
                .await;
            self.pump(190).await;
            if self.chat.contains("СБЫЛОСЬ") {
                return true;
            }
        }
        println!("    {}", self.chat.trim());
        false
    }
}

struct Report {
    bad: usize,
}

impl Report {
    fn say(&mut self, name: &str, ok: bool) {
        self.bad += usize::from(!ok);
        println!("{} {name}", if ok { "ок " } else { "НЕТ" });
    }
}

const HARNESS: &str = "if entity @e[type=minecraft:happy_ghast,nbt={equipment:{body:{id:\"minecraft:blue_harness\"}}}]";
const G: &str = "@e[type=minecraft:happy_ghast,limit=1,sort=nearest]";

#[tokio::main]
async fn main() {
    chunkwake_bots::POLL_STATS.store(true, std::sync::atomic::Ordering::Relaxed);
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: serde_json::Value = serde_json::from_slice(&std::fs::read(&a[3]).unwrap()).unwrap();
    let mut p = Probe::join(&a[1], "probe", &table, &reg).await;
    let mut q = Probe::join(&a[1], "probe2", &table, &reg).await;
    p.pump(1500).await;
    q.pump(300).await;
    let mut r = Report { bad: 0 };
    let clean = [
        "kill @e[type=!minecraft:player,distance=..200]",
        "fill -8 100 -8 22 112 22 minecraft:air",
        "tp @s 0.5 100 0.5",
    ];
    p.all(&[
        "gamemode creative @a",
        "gamerule minecraft:spawn_mobs false",
        "time set noon",
        "weather clear",
        "fill -8 99 -8 22 99 22 minecraft:stone",
    ])
    .await;

    let part = a.get(4).map_or("all", String::as_str);
    let runs = |name: &str| part == "all" || part == name;
    if runs("ride") {
        ride(&mut p, &mut q, &mut r, &clean).await;
    }
    if runs("leash") {
        leash(&mut p, &mut r, &clean).await;
    }
    if runs("life") {
        life(&mut p, &mut r, &clean).await;
    }
    if runs("dried") {
        dried(&mut p, &mut r, &clean).await;
    }
    println!("{}", if r.bad == 0 { "PASS" } else { "FAIL" });
    std::process::exit(i32::from(r.bad > 0));
}

/// Упряжь, два седока, полёт, покой и ножницы по упряжи.
async fn ride(p: &mut Probe, q: &mut Probe, r: &mut Report, clean: &[&str]) {
    p.all(clean).await;
    q.cmd("tp @s 0.5 100 8.5").await;
    p.cmd("summon minecraft:happy_ghast 4.5 100.0 4.5 {NoAI:1b}")
        .await;
    p.pump(500).await;
    q.pump(500).await;
    r.say("гаст виден клиенту", p.ghast >= 0 && q.ghast == p.ghast);
    let ghast = p.ghast;
    p.click(ghast, false).await;
    r.say("без упряжи не сесть", p.riders.is_empty());
    p.hold("blue_harness").await;
    p.click(ghast, false).await;
    r.say("упряжь надета", p.wait(HARNESS, 3).await);
    p.hold("air").await;
    p.click(ghast, false).await;
    r.say("сел", p.riders == [p.c.entity_id]);
    q.click(ghast, false).await;
    p.pump(200).await;
    r.say(
        "второй седок",
        p.riders == [p.c.entity_id, q.c.entity_id] && q.riders == p.riders,
    );
    p.cmd(&format!("data merge entity {G} {{NoAI:0b}}")).await;
    let end = p.fly([4.5, 100.0, 4.5], [0.15, 0.3, 0.0], 40).await;
    let (x, y) = (end[0], end[1]);
    r.say(
        "полёт: гаст там, куда правит первый седок",
        p.wait(
            &format!(
                "positioned {x} {y} 4.5 if entity @e[type=minecraft:happy_ghast,distance=..1]"
            ),
            2,
        )
        .await,
    );
    r.say(
        "оба седока летят с ним",
        p.wait(
            &format!("positioned {x} {} 4.5 if entity @p[name=probe,distance=..3] if entity @p[name=probe2,distance=..3]", y + 3.5),
            2,
        )
        .await,
    );
    let stat = (p.custom, p.ghast_cm);
    let before = p.stats.get(&stat).copied().unwrap_or(0);
    p.fly(end, [0.0, 0.2, 0.0], 10).await;
    p.pump(300).await;
    let cm = p.stats.get(&stat).copied().unwrap_or(0) - before;
    println!("    +{cm} см");
    r.say("счётчик пути", (150..=250).contains(&cm));
    p.fly([end[0], y + 2.0, end[2]], [0.0, -0.2, 0.0], 10).await;
    // Далёкий полёт: чанки подгружаются за гастом, обратно — тоже.
    let far = p.fly(end, [5.0, 0.0, 0.0], 30).await;
    p.pump(1500).await;
    let chunk = ((far[0].floor() as i32) >> 4, (far[2].floor() as i32) >> 4);
    r.say(
        "чанки подгружаются в полёте",
        p.c.loaded.contains(&chunk) && p.c.loaded.contains(&(chunk.0 + 3, chunk.1)),
    );
    p.fly(far, [-5.0, 0.0, 0.0], 30).await;
    p.pump(1000).await;
    q.pump(1000).await;
    q.sneak(true).await;
    q.pump(200).await;
    q.sneak(false).await;
    p.pump(200).await;
    r.say(
        "второй слез на спину",
        p.riders == [p.c.entity_id] && (q.seen[1] - (y + 4.0)).abs() < 0.3,
    );
    r.say(
        "гаст ждёт стоящего на спине",
        q.wait(
            "if entity @e[type=minecraft:happy_ghast,nbt={still_timeout:10}]",
            2,
        )
        .await,
    );
    q.cmd("tp @s 0.5 100 8.5").await;
    p.sneak(true).await;
    p.sneak(false).await;
    p.pump(300).await;
    r.say("первый слез", p.riders.is_empty());
    // Гаст мог уйти: ставим его обратно и стрижём упряжь.
    p.cmd("tp @s 0.5 100 0.5").await;
    p.cmd(&format!("data merge entity {G} {{NoAI:1b}}")).await;
    p.cmd(&format!("tp {G} 4.5 100 4.5")).await;
    p.hold("shears").await;
    p.click(ghast, false).await;
    r.say(
        "ножницы снимают упряжь",
        p.wait(
            "if entity @e[type=minecraft:item,nbt={Item:{id:\"minecraft:blue_harness\"}}]",
            3,
        )
        .await
            && !p.wait(HARNESS, 1).await,
    );
}

/// Корова с руки — на гаста, гаст уносит её за собой.
async fn leash(p: &mut Probe, r: &mut Report, clean: &[&str]) {
    p.all(clean).await;
    p.all(&[
        "summon minecraft:happy_ghast 4.5 100.0 4.5 {NoAI:1b}",
        "summon minecraft:cow 2.5 100.0 -2.5 {NoAI:0b}",
    ])
    .await;
    p.pump(300).await;
    let (ghast, cow) = (p.ghast, p.cow);
    p.hold("lead").await;
    p.click(cow, false).await;
    p.hold("air").await;
    p.click(ghast, true).await;
    let tied = "as @e[type=minecraft:cow] on leasher if entity @s[type=minecraft:happy_ghast]";
    r.say("корова привязана к гасту", p.wait(tied, 3).await);
    for y in [104, 107, 110] {
        p.cmd(&format!("tp {G} 4.5 {y} 4.5")).await;
        p.pump(700).await;
    }
    r.say(
        "гаст поднял корову",
        p.wait(
            "positioned -8 101 -8 if entity @e[type=minecraft:cow,dx=30,dy=20,dz=30]",
            4,
        )
        .await
            && p.wait(tied, 1).await,
    );
    p.cmd(&format!("tp {G} 4.5 100 4.5")).await;
    p.hold("shears").await;
    p.click(ghast, false).await;
    r.say(
        "ножницы режут поводок",
        p.wait(
            "if entity @e[type=minecraft:item,nbt={Item:{id:\"minecraft:lead\"}}]",
            3,
        )
        .await
            && !p.wait(tied, 1).await,
    );
}

/// Лечение в облаках раз в секунду, рост от снежков, раздатчик.
async fn life(p: &mut Probe, r: &mut Report, clean: &[&str]) {
    p.all(clean).await;
    p.all(&[
        "tp @s 0.5 190 0.5",
        "summon minecraft:happy_ghast 4.5 193.0 4.5 {NoAI:1b,Health:10.0f}",
    ])
    .await;
    p.pump(3500).await;
    p.chat.clear();
    p.cmd(&format!("data get entity {G} Health")).await;
    p.pump(200).await;
    println!("    {}", p.chat.trim());
    r.say(
        "в облаках лечится",
        ["12.0", "13.0", "14.0"].iter().any(|h| p.chat.contains(h)),
    );

    // Детёныш растёт от снежков.
    p.all(clean).await;
    p.cmd("summon minecraft:happy_ghast 3.5 100.0 3.5 {Age:-24000,NoAI:1b}")
        .await;
    p.pump(300).await;
    p.hold("snowball").await;
    let baby = p.ghast;
    p.click(baby, false).await;
    p.chat.clear();
    p.cmd(&format!("data get entity {G} Age")).await;
    p.pump(200).await;
    println!("    {}", p.chat.trim());
    r.say("детёныш растёт от снежка", p.chat.contains("-21"));

    // Раздатчик надевает упряжь.
    p.all(clean).await;
    p.all(&[
        "summon minecraft:happy_ghast 4.5 100.0 4.5 {NoAI:1b}",
        "setblock 1 100 4 minecraft:dispenser[facing=east]{Items:[{Slot:0b,id:\"minecraft:blue_harness\",count:1}]}",
        "setblock 1 101 4 minecraft:redstone_block",
    ])
    .await;
    r.say("раздатчик надел упряжь", p.wait(HARNESS, 3).await);
}

/// Случайный тик заводит часы на 5000 тиков: ждём секунду, чтобы он точно выпал.
async fn soak(p: &mut Probe) {
    p.cmd("gamerule random_tick_speed 4096").await;
    p.pump(1000).await;
    p.all(&["gamerule random_tick_speed 0", "tick sprint 5000"])
        .await;
}

/// Сушёный гаст: сутки в воде — и гастёнок.
async fn dried(p: &mut Probe, r: &mut Report, clean: &[&str]) {
    p.all(clean).await;
    p.all(&[
        "setblock 4 100 4 minecraft:dried_ghast[facing=west,hydration=2,waterlogged=true]",
        "setblock 8 100 4 minecraft:dried_ghast[hydration=1]",
    ])
    .await;
    soak(p).await;
    r.say(
        "влажность растёт в воде и падает на суше",
        p.wait(
            "if block 4 100 4 minecraft:dried_ghast[hydration=3] if block 8 100 4 minecraft:dried_ghast[hydration=0]",
            20,
        )
        .await,
    );
    soak(p).await;
    r.say(
        "гастёнок ожил",
        p.wait(
            "if block 4 100 4 minecraft:water if entity @e[type=minecraft:happy_ghast]",
            20,
        )
        .await,
    );
    p.chat.clear();
    p.cmd(&format!("data get entity {G} Age")).await;
    p.pump(200).await;
    r.say("он детёныш", p.chat.contains("\"-"));
    println!("    {}", p.chat.trim());
}
