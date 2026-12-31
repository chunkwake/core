//! Установка и клики по блокам глазами клиента: замена травы, поиск стены,
//! свечи стопкой, опоры, ягоды, компостер, горшок, торт, свечи, тыква.
//!
//! `block_use_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

struct Probe {
    c: Client,
    table: PacketTable,
    cb_chat: i32,
    chat: String,
    seq: i32,
    bad: u32,
    total: u32,
}

const UP: i32 = 1;
const NORTH: i32 = 2;

impl Probe {
    fn packet(&self, name: &str) -> Writer {
        let id = self
            .table
            .id(State::Play, Direction::Serverbound, name)
            .unwrap();
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    async fn pump(&mut self, ms: u64) {
        let end = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(end, self.c.next_event()).await {}
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_chat
                && let Ok(v) = text::read_component(&mut Reader::new(&body))
            {
                self.chat.push_str(&v.to_string());
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet("chat_command");
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(60).await;
    }

    async fn hold(&mut self, item: &str) {
        self.cmd(&format!(
            "item replace entity @s weapon.mainhand with minecraft:{item}"
        ))
        .await;
    }

    async fn click(&mut self, pos: [i32; 3], face: i32, cursor: [f32; 3]) {
        self.seq += 1;
        let seq = self.seq;
        let mut w = self.packet("use_item_on");
        w.var_int(0)
            .i64(chunkwake_protocol::play::pack_block_pos(pos))
            .var_int(face);
        for v in cursor {
            w.f32(v);
        }
        w.bool(false).bool(false).var_int(seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(120).await;
    }

    async fn is(&mut self, pos: [i32; 3], block: &str) -> bool {
        let word = format!("yes{}", self.total);
        self.chat.clear();
        self.cmd(&format!(
            "execute if block {} {} {} minecraft:{block} run tellraw @s \"{word}\"",
            pos[0], pos[1], pos[2]
        ))
        .await;
        for _ in 0..4 {
            if self.chat.contains(&word) {
                return true;
            }
            self.pump(60).await;
        }
        false
    }

    async fn expect(&mut self, what: &str, pos: [i32; 3], block: &str) {
        self.total += 1;
        let ok = self.is(pos, block).await;
        self.bad += u32::from(!ok);
        println!("{} {what}", if ok { "ok" } else { "BAD" });
        if !ok {
            for seen in [
                "air",
                "stone",
                "sand",
                "water",
                "torch",
                "ladder",
                "oak_slab",
                "candle[lit=true]",
                "candle[lit=false]",
                "dirt",
            ] {
                if self.is(pos, seen).await {
                    println!("   там {seen}");
                }
            }
        }
    }

    async fn use_item(&mut self, yaw: f32, pitch: f32) {
        self.seq += 1;
        let seq = self.seq;
        let mut w = self.packet("use_item");
        w.var_int(0).var_int(seq).f32(yaw).f32(pitch);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }

    /// Сколько сущностей вида рядом: 1 — хотя бы одна, 0 — ни одной.
    async fn entity(&mut self, what: &str, kind: &str, want: usize) {
        self.total += 1;
        let word = format!("ent{}", self.total);
        self.chat.clear();
        self.cmd(&format!(
            "execute if entity @e[type=minecraft:{kind},distance=..40] run tellraw @s \"{word}\""
        ))
        .await;
        self.pump(150).await;
        let ok = self.chat.contains(&word) == (want > 0);
        self.bad += u32::from(!ok);
        println!("{} {what}", if ok { "ok" } else { "BAD" });
    }

    async fn set(&mut self, pos: [i32; 3], block: &str) {
        self.cmd(&format!(
            "setblock {} {} {} minecraft:{block}",
            pos[0], pos[1], pos[2]
        ))
        .await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let cb_chat = table
        .id(State::Play, Direction::Clientbound, "system_chat")
        .unwrap();
    let mut c = Client::connect(
        &a[1],
        "probe",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let spawn = loop {
        if let Event::Position(at) = c.next_event().await.unwrap() {
            break at;
        }
    };
    c.capture_also = vec![cb_chat];
    let mut p = Probe {
        c,
        table,
        cb_chat,
        chat: String::new(),
        seq: 0,
        bad: 0,
        total: 0,
    };
    p.pump(1200).await;
    let (x, z) = (spawn[0].floor() as i32, spawn[2].floor() as i32);
    let y = 80;
    p.cmd("gamemode survival").await;
    for line in [
        format!(
            "fill {} {y} {} {} {y} {} minecraft:stone",
            x - 4,
            z - 4,
            x + 4,
            z + 4
        ),
        format!("tp @s {}.5 {} {}.5 180 30", x, y + 1, z),
    ] {
        p.cmd(&line).await;
    }
    p.pump(500).await;
    let top = [0.5, 1.0, 0.5];
    let mid = [0.5, 0.5, 0.5];
    // Игрок смотрит на север и вниз: клетки перед ним.
    let q = |dx: i32, dy: i32, dz: i32| [x + dx, y + dy, z + dz];

    p.set(q(0, 0, -2), "grass_block").await;
    p.set(q(0, 1, -2), "short_grass").await;
    p.hold("dirt").await;
    p.click(q(0, 1, -2), UP, mid).await;
    p.expect("блок вместо травы", q(0, 1, -2), "dirt").await;

    p.hold("torch 5").await;
    p.click(q(0, 1, -2), 3, mid).await;
    p.expect("факел на стене", q(0, 1, -1), "wall_torch[facing=south]")
        .await;
    p.set(q(0, 1, -2), "air").await;
    p.expect("факел без стены упал", q(0, 1, -1), "air").await;

    p.click(q(2, 0, -2), UP, top).await;
    p.expect("факел на полу", q(2, 1, -2), "torch").await;
    p.hold("poppy 5").await;
    p.click(q(3, 0, -2), UP, top).await;
    p.expect("цветок не встаёт на камень", q(3, 1, -2), "air")
        .await;

    p.hold("candle 4").await;
    p.click(q(-2, 0, -2), UP, top).await;
    p.click(q(-2, 1, -2), UP, mid).await;
    p.click(q(-2, 1, -2), UP, mid).await;
    p.expect("три свечи", q(-2, 1, -2), "candle[candles=3,lit=false]")
        .await;
    p.hold("flint_and_steel").await;
    p.click(q(-2, 1, -2), UP, mid).await;
    p.expect("свечи горят", q(-2, 1, -2), "candle[candles=3,lit=true]")
        .await;
    p.hold("air").await;
    p.click(q(-2, 1, -2), UP, mid).await;
    p.expect(
        "свечи погашены",
        q(-2, 1, -2),
        "candle[candles=3,lit=false]",
    )
    .await;

    p.set(q(-1, 1, -2), "cake").await;
    p.cmd("effect give @s minecraft:hunger 3 120").await;
    p.pump(3200).await;
    p.click(q(-1, 1, -2), UP, mid).await;
    p.expect("кусок торта", q(-1, 1, -2), "cake[bites=1]").await;
    p.set(q(-1, 1, -2), "cake").await;
    p.hold("red_candle").await;
    p.click(q(-1, 1, -2), UP, mid).await;
    p.expect("торт со свечой", q(-1, 1, -2), "red_candle_cake")
        .await;

    p.set(q(1, 1, -2), "flower_pot").await;
    p.hold("poppy").await;
    p.click(q(1, 1, -2), UP, mid).await;
    p.expect("мак в горшке", q(1, 1, -2), "potted_poppy").await;
    p.hold("air").await;
    p.click(q(1, 1, -2), UP, mid).await;
    p.expect("горшок пуст", q(1, 1, -2), "flower_pot").await;

    p.set(q(2, 1, -1), "composter").await;
    p.hold("cake 10").await;
    for _ in 0..7 {
        p.click(q(2, 1, -1), UP, top).await;
        p.hold("cake 10").await;
    }
    p.pump(1300).await;
    p.expect("компост готов", q(2, 1, -1), "composter[level=8]")
        .await;
    p.hold("air").await;
    p.click(q(2, 1, -1), UP, top).await;
    p.expect("компостер пуст", q(2, 1, -1), "composter[level=0]")
        .await;

    p.set(q(-2, 0, -1), "grass_block").await;
    p.set(q(-2, 1, -1), "sweet_berry_bush[age=3]").await;
    p.click(q(-2, 1, -1), UP, mid).await;
    p.expect("ягоды собраны", q(-2, 1, -1), "sweet_berry_bush[age=1]")
        .await;

    p.set(q(0, 1, -2), "pumpkin").await;
    p.hold("shears").await;
    p.click(q(0, 1, -2), 3, mid).await;
    p.expect(
        "тыква вырезана",
        q(0, 1, -2),
        "carved_pumpkin[facing=south]",
    )
    .await;

    p.set(q(0, 1, -2), "air").await;
    p.hold("oak_door").await;
    p.click(q(0, 0, -2), UP, top).await;
    p.expect("дверь стоит", q(0, 2, -2), "oak_door[half=upper]")
        .await;
    p.set(q(0, 0, -2), "air").await;
    p.expect("дверь без пола", q(0, 2, -2), "air").await;
    p.set(q(0, 0, -2), "stone").await;

    // Песок с руки падает, лестница находит стену сама.
    p.hold("sand").await;
    p.set(q(0, 4, -2), "stone").await;
    p.click(q(0, 4, -2), 0, [0.5, 0.0, 0.5]).await;
    p.pump(1500).await;
    p.expect("песок упал", q(0, 1, -2), "sand").await;
    p.hold("ladder").await;
    p.click(q(0, 1, -2), NORTH, mid).await;
    p.expect("лестница на песке", q(0, 1, -3), "ladder[facing=north]")
        .await;

    p.set(q(1, 1, -1), "water").await;
    p.hold("oak_slab").await;
    p.click(q(1, 0, -1), UP, top).await;
    p.expect("плита заводнена", q(1, 1, -1), "oak_slab[waterlogged=true]")
        .await;

    // Рыбалка: заброс в воду, поплавок держится, повторный клик его убирает.
    p.cmd(&format!(
        "fill {} {} {} {} {} {} minecraft:stone",
        x - 3,
        y - 4,
        z - 13,
        x + 3,
        y,
        z - 5
    ))
    .await;
    p.cmd(&format!(
        "fill {} {} {} {} {} {} minecraft:water",
        x - 2,
        y - 3,
        z - 12,
        x + 2,
        y,
        z - 6
    ))
    .await;
    p.cmd(&format!("tp @s {x}.5 {} {}.5 180 10", y + 1, z - 3))
        .await;
    p.hold("fishing_rod").await;
    p.pump(200).await;
    p.use_item(180.0, 10.0).await;
    p.pump(2500).await;
    p.entity("поплавок в воде", "fishing_bobber", 1).await;
    p.use_item(180.0, 10.0).await;
    p.entity("поплавок снят", "fishing_bobber", 0).await;
    p.use_item(180.0, 10.0).await;
    p.pump(300).await;
    p.hold("stick").await;
    p.pump(200).await;
    p.entity("убрал удочку — поплавок пропал", "fishing_bobber", 0)
        .await;

    println!("done {} bad {}", p.total, p.bad);
    std::process::exit(i32::from(p.bad > 0));
}
