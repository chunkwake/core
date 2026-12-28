//! Бот ходит по нашему серверу так же, как настоящий клиент ходил по ванильному.
//!
//! Берёт записи `crates/bots/tests/walks`: строит ту же полосу теми же
//! командами, сверяет блоки, проходит маршрут по физике клиента и проверяет, что
//! сервер ни разу не вернул бота на место, видит его там же, где он сам, и что
//! пришёл он туда же, куда пришёл клиент.
//!
//! `walk_probe <addr> <каталог данных ванили> <каталог записей> [имя…]`; бот —
//! оператор `Ada`, мир плоский (`scripts/live_probe.sh`, `OPS=Ada`).

use chunkwake_bots::body::Keys;
use chunkwake_bots::player::{Player, Rules};
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::path::Path;
use std::sync::Arc;

/// Место на сервере и у бота: `data get` пишет числа целиком.
const SAME: f64 = 1.0e-6;

struct Bot {
    player: Player,
    chat: i32,
    said: i32,
}

struct Walk {
    build: Vec<String>,
    start: String,
    legs: Vec<(u32, Keys)>,
    area: Vec<i32>,
    cells: Vec<(usize, String)>,
    /// Место и скорость клиента в начале каждого тика.
    rows: Vec<Vec<f64>>,
    boots: bool,
}

impl Walk {
    fn read(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).expect("запись");
        let mut walk = Self {
            build: Vec::new(),
            start: String::new(),
            legs: Vec::new(),
            area: Vec::new(),
            cells: Vec::new(),
            rows: Vec::new(),
            boots: false,
        };
        for line in text.lines() {
            let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
            match kind {
                "build" => walk.build.push(rest.to_owned()),
                "start" => walk.start = rest.to_owned(),
                "route" => {
                    walk.legs = rest
                        .split(';')
                        .map(|leg| {
                            let p: Vec<&str> = leg.split(' ').collect();
                            let look = |i: usize| p[i].parse().expect("угол");
                            let keys = Keys::parse(p[1], look(2), look(3));
                            (p[0].parse().expect("тики"), keys)
                        })
                        .collect();
                }
                "area" => walk.area = rest.split(' ').map(|v| v.parse().expect("угол")).collect(),
                "cell" => {
                    let (count, state) = rest.split_once(' ').expect("клетки");
                    walk.cells
                        .push((count.parse().expect("число"), state.to_owned()));
                }
                "leather_boots" => walk.boots = true,
                "at" => walk.rows.push(
                    rest.split(' ')
                        .take(6)
                        .map(|v| v.parse().expect("число"))
                        .collect(),
                ),
                _ => {}
            }
        }
        walk
    }
}

impl Bot {
    async fn command(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.chat).string(line);
        self.player.client.send_raw(&w.buf).await.expect("команда");
    }

    async fn wait(&mut self, ticks: u32) {
        let keys = Keys {
            yaw: self.player.body.yaw,
            pitch: self.player.body.pitch,
            ..Keys::default()
        };
        self.player.hold(keys, ticks, |_| {}).await.expect("связь");
    }

    /// Где бот по мнению сервера и где он сам был, пока ждал ответа.
    async fn server_pos(&mut self) -> (Option<[f64; 3]>, Vec<[f64; 3]>) {
        self.player.client.captured.clear();
        let mut own = vec![self.player.body.pos];
        self.command("data get entity Ada Pos").await;
        for _ in 0..6 {
            self.wait(1).await;
            own.push(self.player.body.pos);
        }
        let said = std::mem::take(&mut self.player.client.captured);
        let seen = said.iter().rev().find_map(|packet| {
            let text = chunkwake_protocol::text::read_component(&mut Reader::new(packet)).ok()?;
            let text = text.to_string();
            let numbers: Vec<f64> = text
                .split(|c: char| !(c.is_ascii_digit() || ".-Ee".contains(c)))
                .filter(|word| word.contains('.'))
                .filter_map(|word| word.parse().ok())
                .collect();
            // Перед местом в ответе стоит множитель.
            numbers.last_chunk().copied()
        });
        (seen, own)
    }

    /// Чем построенное отличается от записи.
    fn differences(&self, walk: &Walk) -> Vec<String> {
        let book = &self.player.terrain.book;
        let mut want = walk.cells.iter().flat_map(|(count, state)| {
            std::iter::repeat_n(book.find(state).expect("состояние"), *count)
        });
        let a = &walk.area;
        let mut out = Vec::new();
        for y in a[1]..=a[4] {
            for z in a[2]..=a[5] {
                for x in a[0]..=a[3] {
                    let want = want.next().expect("клетка");
                    let state = self.player.terrain.block([x, y, z]);
                    if state != want {
                        let (want, have) = (book.text(want), book.text(state));
                        out.push(format!("{x} {y} {z}: ваниль {want}, у нас {have}"));
                    }
                }
            }
        }
        out
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (addr, root, dir) = (&args[1], Path::new(&args[2]), Path::new(&args[3]));
    let table = PacketTable::load(&root.join("reports/packets.json")).expect("packets.json");
    let ids = Ids::load(&table).expect("номера пакетов");
    let rules = Rules::load(root).expect("данные ванили");
    let client = Client::connect(
        addr,
        "Ada",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .expect("вход");
    let id = |way, name| table.id(State::Play, way, name).expect("пакет");
    let mut bot = Bot {
        player: Player::new(client, Arc::clone(&rules)),
        chat: id(Direction::Serverbound, "chat_command"),
        said: id(Direction::Clientbound, "system_chat"),
    };
    bot.player.client.capture = Some(bot.said);
    bot.wait(40).await;
    for rule in [
        "spawn_mobs false",
        "advance_time false",
        "advance_weather false",
        "fall_damage false",
        "fire_damage false",
        "random_tick_speed 0",
        "block_drops false",
    ] {
        bot.command(&format!("gamerule {rule}")).await;
    }
    bot.command("time set noon").await;
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("записи")
        .map(|f| f.expect("запись").path())
        .collect();
    files.sort();
    let mut bad = 0;
    for file in files {
        let name = file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if args.len() > 4 && !args[4..].contains(&name) {
            continue;
        }
        let walk = Walk::read(&file);
        let a = &walk.area;
        for line in [
            "gamemode survival Ada".to_owned(),
            "effect clear Ada".into(),
            "clear Ada".into(),
            "tp Ada 12.5 -40 60.5 0 0".into(),
            format!("fill {} -60 {} {} {} {} air", a[0], a[2], a[3], a[4], a[5]),
            format!("fill {} -63 {} {} -61 {} stone", a[0], a[2], a[3], a[5]),
            "kill @e[type=item]".into(),
            "effect give Ada saturation 1 5 true".into(),
        ] {
            bot.command(&line).await;
        }
        for line in &walk.build {
            bot.command(line).await;
        }
        bot.wait(45).await;
        let wrong = bot.differences(&walk);
        bot.player.body.leather_boots = walk.boots;
        bot.command(&format!("tp Ada {} 0 0", walk.start)).await;
        bot.wait(20).await;
        let before = bot.player.teleports;
        // Кто начал с места, должен прийти ровно туда же.
        let same_start = (0..3).all(|i| (bot.player.body.pos[i] - walk.rows[0][i]).abs() < SAME);
        let mut returned = Vec::new();
        for (leg, &(ticks, keys)) in walk.legs.iter().enumerate() {
            let see = |event: &Event| {
                if let Event::Position(at) = event {
                    returned.push(format!("отрезок {leg}: сервер вернул на {at:?}"));
                }
            };
            bot.player.hold(keys, ticks, see).await.expect("связь");
        }
        let end = bot.player.body.pos;
        let last = walk.rows.last().expect("тики");
        let mut notes = Vec::new();
        if !wrong.is_empty() {
            notes.push(format!(
                "блоков не как в ванили {}: {}",
                wrong.len(),
                wrong[..wrong.len().min(4)].join("; ")
            ));
        }
        if bot.player.teleports != before {
            notes.push(format!(
                "возвратов {}: {}",
                bot.player.teleports - before,
                returned.join("; ")
            ));
        }
        if same_start && (0..3).any(|i| (end[i] - last[i]).abs() > SAME) {
            notes.push(format!("пришёл на {end:?}, клиент на {:?}", &last[..3]));
        }
        let (seen, own) = bot.server_pos().await;
        let agree = |at: [f64; 3]| {
            own.iter()
                .any(|p| (0..3).all(|i| (at[i] - p[i]).abs() < SAME))
        };
        if !seen.is_some_and(agree) {
            notes.push(format!("сервер видит на {seen:?}, бот был на {own:?}"));
        }
        let start = if same_start {
            ""
        } else {
            " (начал не там, где клиент)"
        };
        if notes.is_empty() {
            println!("ok   {name}{start}");
        } else {
            bad += 1;
            println!("FAIL {name}{start}: {}", notes.join(" | "));
        }
    }
    println!("walk_probe: расхождений {bad}");
    std::process::exit(i32::from(bad > 0));
}
