//! Установка подушки предметом: один сценарий на нашем сервере и на
//! `server.jar`, вывод должен совпадать построчно.
//!
//! Клики по разным блокам и граням, отказы, цвет и имя из предмета,
//! приключение, творческий, огонь, раздатчик и защита спавна.
//! Нужны `spawn-protection=16` и второй оператор в `ops.json`: без
//! операторов ваниль спавн не защищает, а бот в конце снимает свои права.
//!
//! `cushion_place_probe <addr> <packets.json> <имя оператора>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::HashMap;
use std::time::Duration;

/// Блок, по которому кликают; бот стоит в двух блоках к югу.
const AT: [i32; 3] = [4, 100, 4];
const UP: i32 = 1;
const WATCHED: [&str; 6] = [
    "add_entity",
    "set_entity_data",
    "sound",
    "system_chat",
    "container_set_slot",
    "set_player_inventory",
];

struct Probe {
    c: Client,
    table: PacketTable,
    cushion: i32,
    item: i32,
    sounds: HashMap<i32, String>,
    seen: Vec<i32>,
    seq: i32,
    /// Сколько предметов в руке по словам сервера.
    held: i32,
}

impl Probe {
    fn sb(&self, name: &str) -> i32 {
        let id = self.table.id(State::Play, Direction::Serverbound, name);
        id.unwrap()
    }

    fn cb(&self, name: &str) -> i32 {
        let id = self.table.id(State::Play, Direction::Clientbound, name);
        id.unwrap()
    }

    /// Ждёт и возвращает строки о подушках, предметах, звуках и чате.
    async fn pump(&mut self, ms: u64) -> Vec<String> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, self.c.next_event()).await {}
        let [add, data, sound, chat, slot, inventory] = WATCHED.map(|n| self.cb(n));
        let mut out = Vec::new();
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == add {
                let entity = r.var_int().unwrap();
                r.bytes(16).unwrap();
                let kind = r.var_int().unwrap();
                let pos = [r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()];
                chunkwake_protocol::play::read_lp_vec3(&mut r).unwrap();
                let (pitch, yaw) = (r.u8().unwrap(), r.u8().unwrap());
                if kind == self.cushion {
                    self.seen.push(entity);
                    out.push(format!("подушка {pos:?} поворот {yaw} {pitch}"));
                } else if kind == self.item {
                    out.push("предмет".into());
                }
            } else if id == data {
                let entity = r.var_int().unwrap();
                // Поле 8, сериализатор `DyeColor`; прочие поля серверы шлют
                // разными порциями, их проверяют команды ниже.
                let body = r.remaining();
                let color = body.windows(3).find(|w| w[..2] == [8, 0x2b]);
                if let Some(color) = color.filter(|_| self.seen.contains(&entity)) {
                    out.push(format!("цвет {}", color[2]));
                }
            } else if id == sound {
                let holder = r.var_int().unwrap();
                if let Some(name) = self.sounds.get(&(holder - 1)) {
                    let rest = r.remaining();
                    let hex = rest[..rest.len() - 8].iter().map(|b| format!("{b:02x}"));
                    out.push(format!("звук {name} {}", hex.collect::<String>()));
                }
            } else if id == chat {
                let text = String::from_utf8_lossy(&body);
                let keys = ["commands.", "arguments."].map(|k| text.find(k));
                if let Some(at) = keys.into_iter().flatten().min() {
                    let key = text[at..].split(|c: char| !c.is_ascii_graphic()).next();
                    // С числом или без — различие самой команды, не подушки.
                    out.push(format!("ответ {}", key.unwrap().trim_end_matches("_count")));
                }
            } else if id == slot {
                // Окно, номер состояния, слот; 36 — первый слот панели.
                let window = r.var_int().unwrap();
                r.var_int().unwrap();
                if window == 0 && r.u16().unwrap() == 36 {
                    self.held = r.var_int().unwrap();
                }
            } else if id == inventory && r.var_int().unwrap() == 0 {
                self.held = r.var_int().unwrap();
            }
        }
        out.sort();
        out.dedup();
        out
    }

    async fn show(&mut self, ms: u64) {
        for line in self.pump(ms).await {
            println!("  {line}");
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.sb("chat_command")).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn sneak(&mut self, on: bool) {
        let mut w = Writer::new();
        w.var_int(self.sb("player_input"))
            .u8(if on { 0x20 } else { 0 });
        self.c.send_raw(&w.buf).await.unwrap();
    }

    /// Чистая площадка, блок и предмет в руке.
    async fn setup(&mut self, title: &str, block: &str, item: &str, yaw: i32) {
        println!("== {title}");
        let [x, y, z] = AT;
        for line in [
            "kill @e[type=cushion]".to_owned(),
            "kill @e[type=item]".to_owned(),
            format!("fill 2 {y} 2 6 {} 6 air", y + 3),
            format!("setblock {x} {} {z} netherrack", y - 1),
            format!("setblock {x} {y} {z} {block}"),
            format!("tp @s 4.5 {y} 6.5 {yaw} 40"),
            format!("item replace entity @s weapon.mainhand with {item}"),
        ] {
            self.cmd(&line).await;
        }
        self.pump(300).await;
        self.c.move_to([4.5, f64::from(y), 6.5]).await.unwrap();
        self.pump(100).await;
    }

    async fn click(&mut self, face: i32, cursor: [f32; 3]) {
        self.seq += 1;
        let [x, y, z] = AT.map(i64::from);
        let mut w = Writer::new();
        w.var_int(self.sb("use_item_on"))
            .var_int(0)
            .i64((x & 0x3FF_FFFF) << 38 | (z & 0x3FF_FFFF) << 12 | y & 0xFFF)
            .var_int(face)
            .f32(cursor[0])
            .f32(cursor[1])
            .f32(cursor[2])
            .u8(0)
            .u8(0)
            .var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.show(350).await;
    }

    async fn ask(&mut self, line: &str) {
        self.pump(50).await;
        self.cmd(line).await;
        self.show(150).await;
    }

    async fn count(&mut self) {
        self.pump(100).await;
        println!("в руке {}", self.held);
    }

    async fn has(&mut self, kind: &str, nbt: &str) {
        println!("{kind} {nbt}?");
        self.ask(&format!("execute if entity @e[type={kind},nbt={nbt}]"))
            .await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let registries = std::path::Path::new(&a[2]).with_file_name("registries.json");
    let text = std::fs::read_to_string(registries).unwrap();
    let reg: serde_json::Value = serde_json::from_str(&text).unwrap();
    let id = |v: &serde_json::Value| v["protocol_id"].as_i64().unwrap() as i32;
    let ty = |n: &str| id(&reg["minecraft:entity_type"]["entries"][n]);
    let sounds = reg["minecraft:sound_event"]["entries"].as_object().unwrap();
    let sounds = sounds.iter().filter(|(k, _)| k.contains("cushion"));
    let mut c = Client::connect(
        &a[1],
        &a[3],
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    for n in WATCHED {
        let id = table.id(State::Play, Direction::Clientbound, n).unwrap();
        c.capture_also.push(id);
    }
    while !matches!(c.next_event().await.unwrap(), Event::Position(_)) {}
    let mut p = Probe {
        c,
        cushion: ty("minecraft:cushion"),
        item: ty("minecraft:item"),
        sounds: sounds.map(|(k, v)| (id(v), k.clone())).collect(),
        table,
        seen: Vec::new(),
        seq: 0,
        held: 0,
    };
    for line in [
        "setworldspawn 4 100 4",
        "forceload add 0 0",
        "gamemode survival",
        "effect give @s resistance infinite 4 true",
        "fill 0 99 0 8 99 8 stone",
    ] {
        p.cmd(line).await;
        p.pump(200).await;
    }
    let red = "red_cushion 5";
    let center = |y: f32| [0.5, y, 0.5];

    p.setup("камень", "stone", red, 100).await;
    p.click(UP, [0.2, 1.0, 0.9]).await;
    p.count().await;
    p.has("cushion", "{block_pos:[I;4,101,4]}").await;
    p.has("cushion", "{Rotation:[90f,0f]}").await;
    println!("место занято");
    p.click(UP, center(1.0)).await;
    p.count().await;
    println!("бок");
    p.cmd("kill @e[type=cushion]").await;
    p.pump(150).await;
    p.click(3, [0.5, 0.5, 1.0]).await;
    println!("внутри блока");
    p.click(UP, center(0.5)).await;
    p.count().await;

    // Верх контура, а не столкновений.
    for (block, top) in [
        ("stone_slab", 0.5),
        ("soul_sand", 1.0),
        ("mud", 1.0),
        ("poppy", 0.625),
        ("rail", 0.125),
        ("snow[layers=1]", 0.125),
        ("snow[layers=3]", 0.375),
        ("oak_fence", 1.0),
        ("white_carpet", 0.0625),
        ("cactus", 1.0),
        ("lantern", 0.5625),
        ("tripwire", 0.15625),
    ] {
        p.setup(block, block, red, 0).await;
        p.click(UP, center(top)).await;
    }

    // Клик по контуру, а место ищется лучом по столкновениям.
    p.sneak(true).await;
    for (block, cursors) in [
        ("hopper", [center(1.0), center(0.6875), [0.5, 1.0, 0.05]]),
        ("cauldron", [center(1.0), center(0.25), [0.5, 0.25, 0.2]]),
        ("composter", [center(1.0), center(0.125), [0.5, 0.6, 0.125]]),
        (
            "water_cauldron[level=3]",
            [center(0.9375), center(0.25), [0.9, 1.0, 0.95]],
        ),
    ] {
        for cursor in cursors {
            p.setup(&format!("{block} {cursor:?}"), block, red, 180)
                .await;
            p.click(UP, cursor).await;
        }
    }
    // Сверху луч проходит мимо стенок на дно.
    for (block, bottom) in [
        ("cauldron", 0.25),
        ("hopper", 0.6875),
        ("composter", 0.125),
        ("composter[level=5]", 0.6875),
        ("lava_cauldron", 0.9375),
    ] {
        p.setup(&format!("{block} сверху"), block, red, 180).await;
        p.cmd("tp @s 4.5 102 4.7 180 90").await;
        p.pump(150).await;
        p.click(UP, center(bottom)).await;
    }
    p.setup("котёл, клик в бок", "cauldron", red, 180).await;
    p.click(3, [0.5, 0.95, 1.0]).await;
    p.sneak(false).await;
    p.setup("компостер стоя", "composter", red, 180).await;
    p.click(UP, center(0.125)).await;
    p.setup("воронка стоя", "hopper", red, 180).await;
    p.click(UP, center(1.0)).await;

    p.setup("огонь", "fire", red, 0).await;
    p.click(UP, center(0.0625)).await;
    p.count().await;

    for (item, nbt, dropped) in [
        (
            "blue_cushion[custom_name=\"P\"]",
            "{color:\"blue\",CustomName:\"P\"}",
            "{Item:{id:\"minecraft:blue_cushion\",components:{\"minecraft:custom_name\":\"P\"}}}",
        ),
        (
            "red_cushion[cushion/color=\"lime\"]",
            "{color:\"lime\"}",
            "{Item:{id:\"minecraft:lime_cushion\"}}",
        ),
        (
            "red_cushion[!cushion/color]",
            "{color:\"white\"}",
            "{Item:{id:\"minecraft:white_cushion\"}}",
        ),
        (
            "red_cushion[entity_data={id:\"minecraft:cushion\",Silent:1b,color:\"cyan\",Pos:[1d,2d,3d],Rotation:[45f,0f]}]",
            "{color:\"cyan\",Silent:1b,Rotation:[0f,0f]}",
            "{Item:{id:\"minecraft:cyan_cushion\"}}",
        ),
        (
            "red_cushion[entity_data={id:\"minecraft:marker\",Silent:1b}]",
            "{Silent:1b}",
            "{Item:{id:\"minecraft:red_cushion\"}}",
        ),
        (
            "red_cushion[custom_data={a:1}]",
            "{data:{a:1}}",
            "{Item:{components:{\"minecraft:custom_data\":{a:1}}}}",
        ),
    ] {
        p.setup(item, "stone", item, 0).await;
        p.click(UP, center(1.0)).await;
        p.has("cushion", nbt).await;
        p.cmd("damage @e[type=cushion,limit=1] 1").await;
        p.show(300).await;
        p.has("item", dropped).await;
    }

    p.cmd("gamemode creative").await;
    p.setup("творческий", "stone", red, 0).await;
    p.click(UP, center(1.0)).await;
    p.count().await;
    p.cmd("gamemode adventure").await;
    p.setup("приключение", "stone", red, 0).await;
    p.click(UP, center(1.0)).await;
    p.count().await;
    let allowed = "red_cushion[can_place_on={blocks:\"stone\"}] 5";
    p.setup("приключение, can_place_on", "stone", allowed, 0)
        .await;
    p.click(UP, center(1.0)).await;
    p.count().await;
    p.cmd("gamemode survival").await;

    let full = "dispenser[facing=up]{Items:[{Slot:0b,id:\"minecraft:red_cushion\",count:1}]}";
    p.setup("раздатчик", full, red, 0).await;
    p.cmd("setblock 5 100 4 redstone_block").await;
    p.show(600).await;

    p.setup("чужой спавн", "stone", red, 0).await;
    p.cmd(&format!("deop {}", a[3])).await;
    p.pump(300).await;
    p.click(UP, center(1.0)).await;
}
