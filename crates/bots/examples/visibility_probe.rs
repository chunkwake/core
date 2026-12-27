//! `hidePlayer`, `hideEntity`, `setVisibleByDefault` глазами клиента: скрытое
//! не возвращается, когда игрок отошёл и вернулся, показанное приходит снова.
//! Плагинная половина — `SeeCheck` в `java/event-probe`.
//!
//! `visibility_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::collections::HashSet;
use std::time::Duration;

struct Probe {
    c: Client,
    cmd_id: i32,
    /// `system_chat`, `add_entity`, `remove_entities`, `player_info_remove`, `player_info_update`.
    ids: [i32; 5],
    chat: String,
    /// Сущности, которые видит клиент.
    seen: HashSet<i32>,
    /// Пакеты таб-листа по порядку: `-` удаление, `+` добавление, `e` спавн.
    order: String,
    bad: u32,
    total: u32,
}

impl Probe {
    async fn pump(&mut self, ms: u64) {
        let end = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(_)) = tokio::time::timeout_at(end, self.c.next_event()).await {}
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.ids[0] {
                if let Ok(v) = text::read_component(&mut r) {
                    self.chat.push_str(&v.to_string());
                }
            } else if id == self.ids[1] {
                self.seen.insert(r.var_int().unwrap());
                self.order.push('e');
            } else if id == self.ids[2] {
                for _ in 0..r.var_int().unwrap() {
                    self.seen.remove(&r.var_int().unwrap());
                }
            } else if id == self.ids[3] {
                self.order.push('-');
            } else if id == self.ids[4] && body.first().is_some_and(|a| a & 1 == 1) {
                self.order.push('+');
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.cmd_id).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(400).await;
    }

    async fn see(&mut self, step: &str) {
        self.chat.clear();
        self.order.clear();
        self.cmd(&format!("eventprobe see {step}")).await;
    }

    fn check(&mut self, what: &str, ok: bool) {
        self.total += 1;
        self.bad += u32::from(!ok);
        println!("{} {what}", if ok { "ok" } else { "BAD" });
        if !ok {
            println!("   таб {:?}, чат {}", self.order, self.chat);
        }
    }

    /// Уйти из дальности и вернуться.
    async fn walk(&mut self) {
        self.cmd("tp probe 2000 100 2000").await;
        self.pump(600).await;
        self.cmd("tp probe 0 100 0").await;
        self.pump(1000).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let id = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let ids = [
        id("system_chat"),
        id("add_entity"),
        id("remove_entities"),
        id("player_info_remove"),
        id("player_info_update"),
    ];
    let cmd_id = table
        .id(State::Play, Direction::Serverbound, "chat_command")
        .unwrap();
    let mut other = Client::connect(
        &a[1],
        "probe2",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    while !matches!(other.next_event().await.unwrap(), Event::Position(_)) {}
    tokio::spawn(async move { while other.next_event().await.is_ok() {} });
    let mut c = Client::connect(
        &a[1],
        "probe",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = ids.to_vec();
    let mut p = Probe {
        c,
        cmd_id,
        ids,
        chat: String::new(),
        seen: HashSet::new(),
        order: String::new(),
        bad: 0,
        total: 0,
    };
    p.pump(1500).await;
    p.cmd("gamemode creative @a").await;
    p.cmd("fill -4 99 -4 4 99 4 stone").await;
    p.cmd("tp @a 0 100 0").await;
    p.see("ids").await;
    let n: Vec<i32> = p
        .chat
        .split("ids ")
        .nth(1)
        .unwrap()
        .split(' ')
        .filter_map(|v| v.parse().ok())
        .collect();
    let (other, label) = (n[0], n[1]);
    p.pump(400).await;
    let ok = p.seen.contains(&other);
    p.check("сосед виден", ok);
    let ok = !p.seen.contains(&label);
    p.check("надпись скрыта с рождения", ok);

    p.see("hide").await;
    let ok =
        !p.seen.contains(&other) && p.order.starts_with('-') && p.chat.contains("see false true");
    p.check("hidePlayer убрал соседа и его строку", ok);
    p.walk().await;
    let ok = !p.seen.contains(&other);
    p.check("скрытый не вернулся после отлучки", ok);
    p.see("show").await;
    let ok = p.seen.contains(&other) && p.order.starts_with("+e") && p.chat.contains("see true");
    p.check("showPlayer: сначала строка, потом игрок", ok);

    p.see("label").await;
    let ok = p.seen.contains(&label) && p.chat.contains("see false true false");
    p.check("showEntity показал личную надпись", ok);
    p.walk().await;
    let ok = p.seen.contains(&label);
    p.check("личная надпись видна после отлучки", ok);
    p.see("unlabel").await;
    let ok = !p.seen.contains(&label);
    p.check("hideEntity спрятал её снова", ok);
    p.see("all").await;
    let ok = p.seen.contains(&label);
    p.check("setVisibleByDefault(true)", ok);
    p.see("end").await;
    println!("visibility done {} bad {}", p.total, p.bad);
}
