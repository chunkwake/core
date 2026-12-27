//! Живая проверка звуков блока: шаги игрока слышат другие и только рядом,
//! ковёр звучит вместе с полом, крадущегося и идущего по шерсти сенсор не
//! слышит; падение, установка, шаги мобов, снежок и холодный серный куб.
//!
//! `step_sounds_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::HashMap;
use std::time::Duration;

const X: i32 = 5200;
const Z: i32 = 8;

struct Bot {
    c: Client,
    ids: HashMap<&'static str, i32>,
    names: HashMap<i32, String>,
    /// Имя, громкость, тон.
    heard: Vec<(String, f32, f32)>,
    pushed: usize,
    seq: i32,
    at: [f64; 3],
}

impl Bot {
    async fn join(
        addr: &str,
        name: &str,
        table: &PacketTable,
        names: HashMap<i32, String>,
    ) -> Self {
        let mut ids = HashMap::new();
        for n in [
            "chat_command",
            "player_input",
            "move_player_pos",
            "use_item_on",
        ] {
            ids.insert(n, table.id(State::Play, Direction::Serverbound, n).unwrap());
        }
        for n in ["sound", "set_entity_motion"] {
            ids.insert(n, table.id(State::Play, Direction::Clientbound, n).unwrap());
        }
        let mut c = Client::connect(
            addr,
            name,
            Ids::load(table).unwrap(),
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap();
        c.capture_also = vec![ids["sound"], ids["set_entity_motion"]];
        Self {
            c,
            ids,
            names,
            heard: Vec::new(),
            pushed: 0,
            seq: 0,
            at: [0.0; 3],
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.ids["set_entity_motion"] {
                self.pushed += usize::from(r.var_int().unwrap() == self.c.entity_id);
                continue;
            }
            let sound = r.var_int().unwrap() - 1;
            // `/playsound` шлёт имя вместо номера.
            let named = (sound < 0).then(|| {
                let name = r.string(256).unwrap().to_owned();
                if r.u8().unwrap() != 0 {
                    r.f32().unwrap();
                }
                name
            });
            let _source = r.var_int().unwrap();
            for _ in 0..3 {
                r.i32().unwrap();
            }
            let (volume, pitch) = (r.f32().unwrap(), r.f32().unwrap());
            let name = named.or_else(|| self.names.get(&sound).cloned());
            let name = name.unwrap_or_default();
            self.heard
                .push((name.replace("minecraft:", ""), volume, pitch));
        }
    }

    fn packet(&self, name: &str) -> Writer {
        let mut w = Writer::new();
        w.var_int(self.ids[name]);
        w
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet("chat_command");
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn go(&mut self, to: [f64; 3], ground: bool) {
        let mut w = self.packet("move_player_pos");
        w.f64(to[0]).f64(to[1]).f64(to[2]).u8(u8::from(ground));
        self.c.send_raw(&w.buf).await.unwrap();
        self.at = to;
        self.pump(50).await;
    }

    async fn sneak(&mut self, on: bool) {
        let mut w = self.packet("player_input");
        w.u8(if on { 0x20 } else { 0 });
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(60).await;
    }

    async fn teleport(&mut self, to: [f64; 3]) {
        self.cmd(&format!("tp @s {} {} {}", to[0], to[1], to[2]))
            .await;
        self.at = to;
        self.pump(200).await;
    }

    /// Десять блоков по X с шагом 0.2; `z` — дорожка.
    async fn walk(&mut self, z: i32, y: f64) {
        for i in 0..=50 {
            let x = f64::from(X) + 2.5 + f64::from(i) * 0.2;
            self.go([x, y, f64::from(z) + 0.5], true).await;
        }
    }

    async fn place_on(&mut self, pos: [i32; 3]) {
        self.seq += 1;
        let packed = (i64::from(pos[0]) & 0x3FF_FFFF) << 38
            | (i64::from(pos[2]) & 0x3FF_FFFF) << 12
            | (i64::from(pos[1]) & 0xFFF);
        let mut w = self.packet("use_item_on");
        w.var_int(0)
            .i64(packed)
            .var_int(1)
            .f32(0.5)
            .f32(1.0)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(300).await;
    }

    fn times(&self, name: &str) -> usize {
        self.heard.iter().filter(|h| h.0 == name).count()
    }

    fn one(&self, name: &str) -> Option<(f32, f32)> {
        self.heard.iter().find(|h| h.0 == name).map(|h| (h.1, h.2))
    }

    fn clear(&mut self) {
        self.heard.clear();
        self.pushed = 0;
    }
}

struct Report(bool);

impl Report {
    fn check(&mut self, ok: bool, what: &str, seen: impl std::fmt::Debug) {
        println!("{} {what}: {seen:?}", if ok { "ok  " } else { "FAIL" });
        self.0 &= ok;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = std::path::Path::new(&a[2]);
    let table = PacketTable::load(path).unwrap();
    let text = std::fs::read_to_string(path.with_file_name("registries.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let names: HashMap<i32, String> = json["minecraft:sound_event"]["entries"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (v["protocol_id"].as_i64().unwrap() as i32, k.clone()))
        .collect();
    let mut ear = Bot::join(&a[1], "boater", &table, names.clone()).await;
    let mut leg = Bot::join(&a[1], "rider", &table, names).await;
    let mut r = Report(true);
    ear.pump(500).await;
    leg.pump(500).await;
    let (near, far) = ([5202.5, 100.0, 6.5], [5202.5, 100.0, 48.5]);
    for line in [
        "difficulty normal",
        "gamemode creative",
        "gamerule minecraft:spawn_mobs false",
        "time set noon",
        "tp @s 5202.5 101 6.5",
        "tp rider 5202.5 101 8.5",
    ] {
        ear.cmd(line).await;
    }
    leg.cmd("gamemode creative").await;
    ear.pump(2500).await;
    leg.pump(300).await;
    for line in [
        format!("fill {} 99 {} {} 99 {} stone", X - 2, Z - 6, X + 20, Z + 8),
        format!("fill {} 100 {} {} 112 {} air", X - 2, Z - 6, X + 20, Z + 8),
        format!(
            "fill {X} 100 {} {} 100 {} white_carpet",
            Z + 2,
            X + 16,
            Z + 2
        ),
        format!("fill {X} 99 {} {} 99 {} white_wool", Z + 4, X + 16, Z + 4),
        "fill 5200 99 46 5206 99 50 stone".into(),
        "kill @e[type=!player]".into(),
    ] {
        ear.cmd(&line).await;
    }
    ear.teleport(near).await;
    leg.teleport([f64::from(X) + 2.5, 100.0, f64::from(Z) + 0.5])
        .await;

    // Шаги: слышит другой, сам идущий от сервера — нет.
    ear.clear();
    leg.clear();
    leg.walk(Z, 100.0).await;
    ear.pump(300).await;
    let step = "block.stone.step";
    r.check(
        (5..=7).contains(&ear.times(step)),
        "шаги рядом слышны",
        ear.times(step),
    );
    r.check(
        ear.one(step)
            .is_some_and(|(v, p)| (v - 0.15).abs() < 1e-4 && p == 1.0),
        "громкость и тон шага",
        ear.one(step),
    );
    r.check(
        leg.times(step) == 0,
        "свои шаги сервер не шлёт",
        leg.times(step),
    );

    leg.sneak(true).await;
    ear.clear();
    leg.walk(Z, 100.0).await;
    ear.pump(300).await;
    r.check(
        ear.times(step) == 0,
        "крадущийся не слышен",
        ear.times(step),
    );
    leg.sneak(false).await;

    ear.clear();
    leg.walk(Z + 2, 100.0625).await;
    ear.pump(300).await;
    let (carpet, under) = (ear.one("block.wool.step"), ear.one(step));
    r.check(
        carpet.is_some_and(|c| (c.0 - 0.15).abs() < 1e-4)
            && under.is_some_and(|u| (u.0 - 0.05).abs() < 1e-4 && (u.1 - 0.8).abs() < 1e-4),
        "ковёр звучит вместе с полом",
        (carpet, under),
    );

    ear.teleport(far).await;
    ear.clear();
    leg.walk(Z, 100.0).await;
    ear.pump(300).await;
    r.check(
        ear.times(step) == 0,
        "за 40 блоков шагов нет",
        ear.times(step),
    );
    ear.teleport(near).await;

    // Сенсор: шаг слышит, подкрадывание и шерсть — нет.
    let click = "block.sculk_sensor.clicking";
    let sensor = format!("setblock {} 100 {} sculk_sensor", X + 8, Z + 6);
    let off = format!("setblock {} 100 {} air", X + 8, Z + 6);
    for (sneak, z, want) in [
        (false, Z + 2, false),
        (false, Z, true),
        (true, Z, false),
        (false, Z + 4, false),
    ] {
        ear.cmd(&off).await;
        leg.teleport([f64::from(X) + 2.5, 100.1, f64::from(z) + 0.5])
            .await;
        leg.sneak(sneak).await;
        ear.cmd(&sensor).await;
        ear.pump(2500).await;
        ear.clear();
        leg.walk(z, if z == Z + 2 { 100.0625 } else { 100.0 }).await;
        ear.pump(600).await;
        let n = ear.times(click);
        r.check(
            (n > 0) == want,
            &format!("сенсор: дорожка {}, крадётся {sneak}", z - Z),
            n,
        );
        leg.sneak(false).await;
    }
    ear.cmd(&off).await;

    // Установка: набор блока, а не догадка по имени.
    for (item, sound, volume, pitch) in [
        ("white_wool", "block.wool.place", 1.0, 0.8),
        ("iron_block", "block.iron.place", 1.0, 0.8),
        (
            "powder_snow_bucket",
            "item.bucket.empty_powder_snow",
            1.0,
            0.8,
        ),
    ] {
        leg.cmd(&format!(
            "item replace entity @s weapon.mainhand with {item}"
        ))
        .await;
        leg.teleport([f64::from(X) + 2.5, 100.0, f64::from(Z) + 0.5])
            .await;
        ear.clear();
        leg.place_on([X + 4, 99, Z]).await;
        ear.pump(300).await;
        let got = ear.one(sound);
        r.check(
            got.is_some_and(|g| (g.0 - volume).abs() < 1e-4 && (g.1 - pitch).abs() < 1e-4),
            &format!("установка {item}"),
            (got, &ear.heard),
        );
        ear.cmd(&format!("setblock {} 100 {Z} air", X + 4)).await;
    }

    // Падение с восьми блоков: голос игрока и звук пола.
    leg.cmd("gamemode survival").await;
    leg.cmd("effect give @s minecraft:instant_health 1 5").await;
    leg.teleport([f64::from(X) + 3.5, 108.0, f64::from(Z) + 0.5])
        .await;
    ear.clear();
    for i in 1..=16 {
        let y = 108.0 - f64::from(i) * 0.5;
        leg.go([f64::from(X) + 3.5, y, f64::from(Z) + 0.5], i == 16)
            .await;
    }
    ear.pump(300).await;
    let fall = (
        ear.one("entity.player.big_fall"),
        ear.one("block.stone.fall"),
    );
    r.check(
        fall.0.is_some() && fall.1.is_some(),
        "падение слышно",
        (fall, &ear.heard),
    );

    // Снежок не ранит, но толкает; стрела — тоже.
    for shot in ["snowball", "arrow"] {
        leg.cmd("effect give @s minecraft:instant_health 1 5").await;
        leg.teleport([f64::from(X) + 3.5, 100.0, f64::from(Z) + 0.5])
            .await;
        leg.pump(1200).await;
        leg.clear();
        ear.cmd(&format!(
            "summon {shot} {}.5 101 {Z}.5 {{Motion:[-1.0d,0.0d,0.0d]}}",
            X + 7
        ))
        .await;
        leg.pump(900).await;
        r.check(
            leg.pushed > 0,
            &format!("{shot} толкает игрока"),
            leg.pushed,
        );
    }
    leg.cmd("gamemode creative").await;

    // Корова идёт за пшеницей и ступает своим голосом, зомби — своим.
    ear.cmd("item replace entity @s weapon.mainhand with wheat")
        .await;
    ear.cmd(&format!("summon cow {}.5 100 {}.5", X + 11, Z - 1))
        .await;
    ear.clear();
    ear.pump(5000).await;
    let cow = ear.times("entity.cow.step") + ear.times("entity.cow_moody.step");
    r.check(cow > 2, "шаги коровы", cow);
    ear.cmd("kill @e[type=!player]").await;

    // Житель: скользит по камню и падает.
    ear.clear();
    ear.cmd(&format!(
        "summon villager {}.5 100 {}.5 {{Motion:[1.5d,0.0d,0.0d]}}",
        X + 4,
        Z - 1
    ))
    .await;
    ear.cmd(&format!("summon villager {}.5 109 {}.5", X + 8, Z - 1))
        .await;
    ear.pump(2000).await;
    let villager = (ear.times(step), ear.times("entity.generic.big_fall"));
    r.check(villager.0 > 0 && villager.1 == 1, "житель слышен", villager);
    ear.cmd("kill @e[type=!player]").await;

    // Холодный куб морозит стоячую воду под собой.
    for line in [
        "fill 5206 98 11 5212 98 16 stone".to_string(),
        "fill 5206 99 11 5212 99 16 water".to_string(),
        "setblock 5209 99 13 stone".to_string(),
        "summon sulfur_cube 5209.5 100 13.5 {Size:1,NoAI:1b,OnGround:1b}".to_string(),
    ] {
        ear.cmd(&line).await;
    }
    ear.pump(800).await;
    ear.cmd("item replace entity @e[type=sulfur_cube,limit=1] armor.body with blue_ice")
        .await;
    for how in ["предмет дали командой", "куб появился с предметом"]
    {
        ear.pump(500).await;
        ear.clear();
        // Морозит только стоящий на земле (`OnGround`), сменив клетку.
        for (x, z) in [(5209, 14), (5209, 12), (5208, 13), (5210, 13)] {
            ear.cmd(&format!(
                "execute if block {x} 99 {z} frosted_ice run playsound block.bell.use master @s"
            ))
            .await;
        }
        ear.pump(200).await;
        let frozen = ear.times("block.bell.use");
        r.check(
            frozen >= 2,
            &format!("холодный куб морозит воду, {how}"),
            (frozen, &ear.heard),
        );
        ear.cmd("kill @e[type=!player]").await;
        ear.cmd("fill 5206 99 11 5212 99 16 water").await;
        ear.cmd("setblock 5209 99 13 stone").await;
        ear.cmd(
            "summon sulfur_cube 5209.5 100 13.5 \
             {Size:1,NoAI:1b,OnGround:1b,equipment:{body:{id:\"minecraft:blue_ice\",count:1}}}",
        )
        .await;
        ear.pump(700).await;
    }
    ear.cmd("kill @e[type=!player]").await;
    println!("step_sounds: {}", if r.0 { "ok" } else { "FAIL" });
    std::process::exit(i32::from(!r.0));
}
