//! Команды оператора (`/plugins`, `/version`, `/mspt`, `/help`): шлёт команды
//! и печатает текст ответов из `system_chat` (строки NBT подряд), а также
//! какие из имён `CHECK` есть в дереве `commands` у этого игрока.
//!
//! `opcmd_probe <addr> <packets.json> <name> <cmd>...`; `CHECK=mspt,plugins`,
//! `DIG=x,y,z` — после команд сломать блок.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::time::Duration;

/// Печатаемые UTF-8 строки пакета: грубо, но для глаз хватает.
fn strings(body: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(body);
    text.split(|c: char| c.is_control() || c == '\u{FFFD}')
        .filter(|s| s.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

/// Читает события `ms` миллисекунд: захваченные пакеты копятся в клиенте.
async fn wait(c: &mut Client, ms: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, c.next_event()).await {
        match event {
            Event::OpenScreen { window, .. } => WINDOW.store(window, Relaxed),
            Event::Position(pos) => *POS.lock().unwrap() = pos,
            Event::EntitySpawned {
                entity_id, kind, ..
            } => {
                let name = chunkwake_bots::entity_fields::type_name(kind).unwrap_or_default();
                let name = name.trim_start_matches("minecraft:").to_owned();
                SEEN.lock().unwrap().push((name, entity_id));
            }
            Event::EntityRemoved(ids) => {
                SEEN.lock().unwrap().retain(|(_, id)| !ids.contains(id));
            }
            _ => {}
        }
    }
}

/// Сущности на виду: тип и номер, новые в конце.
static SEEN: std::sync::Mutex<Vec<(String, i32)>> = std::sync::Mutex::new(Vec::new());

/// Последняя появившаяся сущность вида `kind`; нет такой — номер, которого
/// нет ни у кого, чтобы оба сервера одинаково промолчали.
fn seen(kind: &str) -> i32 {
    let seen = SEEN.lock().unwrap();
    let found = seen.iter().rev().find(|(name, _)| name == kind);
    found.map_or(i32::MAX, |(_, id)| *id)
}

/// Открытое окно; 0 — свой инвентарь.
static WINDOW: AtomicI32 = AtomicI32::new(0);
/// Где бот стоит по мнению сервера.
static POS: std::sync::Mutex<[f64; 3]> = std::sync::Mutex::new([0.0; 3]);
/// Номер последнего действия с блоком (`block_changed_ack`).
static SEQUENCE: AtomicI32 = AtomicI32::new(0);

fn packed(x: i64, y: i64, z: i64) -> i64 {
    (x & 0x3FF_FFFF) << 38 | (z & 0x3FF_FFFF) << 12 | y & 0xFFF
}

/// Ходьба в `CMD_FILE`: `.walk x y z` — по прямой по земле, `.fall x y z` —
/// то же в воздухе с приземлением в конце. Шаг клиента — 0,2 блока за тик.
async fn walk(c: &mut Client, table: &PacketTable, line: &str) -> bool {
    let fall = line.starts_with(".fall ");
    if !fall && !line.starts_with(".walk ") {
        return false;
    }
    let to: Vec<f64> = line[6..]
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    let from = *POS.lock().unwrap();
    let step: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let far = step.iter().map(|d| d * d).sum::<f64>().sqrt();
    let n = (far / 0.2).ceil().max(1.0) as u32;
    let id = |name| table.id(State::Play, Direction::Serverbound, name).unwrap();
    for i in 1..=n {
        let part = f64::from(i) / f64::from(n);
        let mut w = Writer::new();
        w.var_int(id("move_player_pos"));
        let pos: [f64; 3] = std::array::from_fn(|a| from[a] + step[a] * part);
        pos.iter().for_each(|&v| {
            w.f64(v);
        });
        w.u8(u8::from(!fall || i == n));
        c.send_raw(&w.buf).await.unwrap();
        let mut w = Writer::new();
        w.var_int(id("client_tick_end"));
        c.send_raw(&w.buf).await.unwrap();
        *POS.lock().unwrap() = pos;
        wait(c, 50).await;
        // Сервер вернул назад: дальше идти неоткуда.
        if *POS.lock().unwrap() != pos {
            println!("  | вернули с {pos:?}");
            break;
        }
    }
    true
}

/// `.drive x y z x y z [рыскание]` — провести транспорт от точки до точки, как
/// это делает клиент водителя: шаг 0,2 блока за тик.
async fn drive(c: &mut Client, table: &PacketTable, line: &str) -> bool {
    let Some(rest) = line.strip_prefix(".drive ") else {
        return false;
    };
    let n: Vec<f64> = rest.split(' ').filter_map(|v| v.parse().ok()).collect();
    let far = (0..3)
        .map(|i| (n[i + 3] - n[i]).powi(2))
        .sum::<f64>()
        .sqrt();
    let steps = (far / 0.2).ceil().max(1.0) as u32;
    let id = |name| table.id(State::Play, Direction::Serverbound, name).unwrap();
    for i in 1..=steps {
        let part = f64::from(i) / f64::from(steps);
        let mut w = Writer::new();
        w.var_int(id("move_vehicle"));
        for a in 0..3 {
            w.f64(n[a] + (n[a + 3] - n[a]) * part);
        }
        w.f32(n.get(6).copied().unwrap_or(0.0) as f32).f32(0.0);
        w.bool(true);
        c.send_raw(&w.buf).await.unwrap();
        let mut w = Writer::new();
        w.var_int(id("client_tick_end"));
        c.send_raw(&w.buf).await.unwrap();
        wait(c, 50).await;
    }
    true
}

/// Действие рукой в `CMD_FILE`: `.use x y z [грань]` — ПКМ по блоку,
/// `.item [рыскание тангаж]` — ПКМ по воздуху, `.off` — то же левой рукой,
/// `.release` — отпустить ПКМ, `.swap` — сменить руки, `.stab` — укол копьём, `.drop 0|1` — бросить
/// один или стопку, `.dig x y z` — ударить по блоку, `.slot номер`,
/// `.chat текст`, `.sneak 0|1`, `.keys биты` — клавиши седока, `.paddle л п`,
/// `.click слот кнопка [вид]`, `.button номер` — кнопка окна, `.close`.
/// С сущностью (вид без `minecraft:`, берётся последняя): `.touch вид [шифт]`,
/// `.hit вид`, `.trade номер`.
fn action(line: &str, id: impl Fn(&str) -> i32) -> Option<Vec<u8>> {
    if let Some(text) = line.strip_prefix(".chat ") {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as i64;
        let mut w = Writer::new();
        w.var_int(id("chat")).string(text).i64(now).i64(0);
        // Без подписи; виденных сообщений нет, контрольной суммы нет.
        w.bool(false).var_int(0).u8(0).u8(0).u8(0).u8(0);
        return Some(w.buf);
    }
    // `.sign x y z сторона а|б|в|г`: строки таблички после «Готово».
    if let Some(rest) = line.strip_prefix(".sign ") {
        let mut parts = rest.splitn(5, ' ');
        let n: Vec<i64> = parts
            .by_ref()
            .take(4)
            .filter_map(|v| v.parse().ok())
            .collect();
        let &[x, y, z, side] = &n[..] else {
            return None;
        };
        let mut w = Writer::new();
        w.var_int(id("sign_update")).i64(packed(x, y, z));
        let mut lines = parts.next().unwrap_or("").split('|');
        for _ in 0..4 {
            w.string(lines.next().unwrap_or(""));
        }
        w.var_int(side as i32);
        return Some(w.buf);
    }
    if let Some(kind) = line.strip_prefix(".hit ") {
        let mut w = Writer::new();
        w.var_int(id("attack")).var_int(seen(kind));
        return Some(w.buf);
    }
    if let Some(rest) = line.strip_prefix(".touch ") {
        let (kind, sneak) = rest.split_once(' ').unwrap_or((rest, "0"));
        let mut w = Writer::new();
        // Рука правая, точка касания — ноль (`Vec3.LP_STREAM_CODEC`).
        w.var_int(id("interact")).var_int(seen(kind)).var_int(0);
        w.u8(0).bool(sneak == "1");
        return Some(w.buf);
    }
    let mut words = line.strip_prefix('.')?.split_whitespace();
    let what = words.next()?;
    let n: Vec<i64> = words.filter_map(|word| word.parse().ok()).collect();
    let window = WINDOW.load(Relaxed);
    let mut w = Writer::new();
    match (what, &n[..]) {
        ("use", &[x, y, z, ref face @ ..]) => {
            let face = face.first().map_or(1, |&f| f as i32);
            let at = |low, high| match face {
                f if f == low => 0.0,
                f if f == high => 1.0,
                _ => 0.5,
            };
            w.var_int(id("use_item_on")).var_int(0);
            w.i64(packed(x, y, z)).var_int(face);
            w.f32(at(4, 5)).f32(at(0, 1)).f32(at(2, 3));
            w.bool(false).bool(false);
            w.var_int(SEQUENCE.fetch_add(1, Relaxed) + 1);
        }
        ("item" | "off", turn) => {
            let hand = i32::from(what == "off");
            w.var_int(id("use_item")).var_int(hand);
            w.var_int(SEQUENCE.fetch_add(1, Relaxed) + 1);
            let turn = |i: usize| turn.get(i).map_or(0.0, |&v| v as f32);
            w.f32(turn(0)).f32(turn(1));
        }
        // `ServerboundPlayerActionPacket.Action`: 4 — стопка, 5 — один,
        // 6 — отпустить, 8 — сменить руки, 9 — укол копьём.
        ("release" | "swap" | "stab" | "drop", all) => {
            let action = match what {
                "release" => 6,
                "swap" => 8,
                "stab" => 9,
                _ if all == [1] => 4,
                _ => 5,
            };
            w.var_int(id("player_action")).var_int(action);
            w.i64(0).u8(0).var_int(0);
        }
        ("keys", &[bits]) => {
            w.var_int(id("player_input")).u8(bits as u8);
        }
        ("paddle", &[left, right]) => {
            w.var_int(id("paddle_boat"));
            w.bool(left == 1).bool(right == 1);
        }
        ("trade", &[offer]) => {
            w.var_int(id("select_trade")).var_int(offer as i32);
        }
        ("dig", &[x, y, z]) => {
            w.var_int(id("player_action")).var_int(0);
            w.i64(packed(x, y, z)).u8(1);
            w.var_int(SEQUENCE.fetch_add(1, Relaxed) + 1);
        }
        ("slot", &[slot]) => {
            w.var_int(id("set_carried_item")).u16(slot as u16);
        }
        ("sneak", &[on]) => {
            w.var_int(id("player_input")).u8(on as u8 * 0x20);
        }
        ("click", &[slot, button, ref mode @ ..]) => {
            w.var_int(id("container_click")).var_int(window).var_int(0);
            w.u16(slot as u16).u8(button as u8);
            w.var_int(mode.first().map_or(0, |&m| m as i32));
            // Предсказания нет: сервер сам пришлёт, что вышло.
            w.var_int(0).bool(false);
        }
        ("button", &[button]) => {
            w.var_int(id("container_button_click")).var_int(window);
            w.var_int(button as i32);
        }
        ("close", _) => {
            w.var_int(id("container_close")).var_int(window);
            WINDOW.store(0, Relaxed);
        }
        _ => return None,
    }
    Some(w.buf)
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let id = |d, n| table.id(State::Play, d, n).unwrap();
    let cmd = id(Direction::Serverbound, "chat_command");
    let chat = id(Direction::Clientbound, "system_chat");
    let tree = id(Direction::Clientbound, "commands");
    let mut c = Client::connect(
        &a[1],
        &a[3],
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also.push(chat);
    c.capture_also.push(tree);
    loop {
        if let Event::Position(pos) = c.next_event().await.unwrap() {
            *POS.lock().unwrap() = pos;
            break;
        }
    }
    let check: Vec<String> = std::env::var("CHECK")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let drain = |c: &mut Client| {
        for (pid, body) in std::mem::take(&mut c.captured_by) {
            if pid == tree {
                let names = strings(&body);
                for n in &check {
                    println!(
                        "  tree has {n}: {}",
                        names.iter().any(|s| s.ends_with(n.as_str()))
                    );
                }
            } else {
                println!("  | {}", strings(&body).join(""));
            }
        }
    };
    wait(&mut c, 1500).await;
    drain(&mut c);
    for s in &a[4..] {
        println!("> /{s}");
        let mut w = Writer::new();
        w.var_int(cmd).string(s);
        c.send_raw(&w.buf).await.unwrap();
        let gap = std::env::var("GAP_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1500);
        wait(&mut c, gap).await;
        drain(&mut c);
    }
    // `INPUTS=1`: слот 3, шифт вкл/выкл, бег вкл/выкл — события
    // `PlayerItemHeld`/`ToggleSneak`/`ToggleSprint`.
    // `CMD_FILE=<path>`: отправить строки файла как команды с паузой `GAP_MS`.
    if let Ok(path) = std::env::var("CMD_FILE")
        && let Ok(text) = std::fs::read_to_string(&path)
    {
        let gap = std::env::var("GAP_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(200);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(ms) = line.strip_prefix("wait ") {
                if let Ok(ms) = ms.trim().parse::<u64>() {
                    wait(&mut c, ms).await;
                    drain(&mut c);
                }
                continue;
            }
            // `!` — без паузы после команды: метки `vanilla_packets.py`.
            let (line, gap) = line.strip_prefix('!').map_or((line, gap), |l| (l, 0));
            println!("> /{line}");
            if walk(&mut c, &table, line).await || drive(&mut c, &table, line).await {
                continue;
            }
            let packet = action(line, |name| {
                table.id(State::Play, Direction::Serverbound, name).unwrap()
            });
            let packet = packet.unwrap_or_else(|| {
                let mut w = Writer::new();
                w.var_int(cmd).string(line);
                w.buf
            });
            // После `/tp` клиент сам говорит, что стоит на земле.
            if line.starts_with(".hit ") {
                let mut w = Writer::new();
                w.var_int(id(Direction::Serverbound, "move_player_status_only"))
                    .u8(1);
                c.send_raw(&w.buf).await.unwrap();
            }
            c.send_raw(&packet).await.unwrap();
            wait(&mut c, gap).await;
            drain(&mut c);
        }
    }
    if std::env::var("INPUTS").is_ok() {
        let held = id(Direction::Serverbound, "set_carried_item");
        let input = id(Direction::Serverbound, "player_input");
        let command = id(Direction::Serverbound, "player_command");
        println!("> inputs");
        let mut w = Writer::new();
        w.var_int(held).u16(3);
        c.send_raw(&w.buf).await.unwrap();
        for flags in [0x20u8, 0] {
            let mut w = Writer::new();
            w.var_int(input).u8(flags);
            c.send_raw(&w.buf).await.unwrap();
            wait(&mut c, 200).await;
        }
        for action in [1, 2] {
            let mut w = Writer::new();
            w.var_int(command).var_int(0).var_int(action).var_int(0);
            c.send_raw(&w.buf).await.unwrap();
            wait(&mut c, 200).await;
        }
        wait(&mut c, 1000).await;
        drain(&mut c);
    }
    // `RESPAWN=1`: «Возродиться» после смерти — `PlayerRespawnEvent`.
    if std::env::var("RESPAWN").is_ok() {
        let client_command = id(Direction::Serverbound, "client_command");
        println!("> respawn");
        let mut w = Writer::new();
        w.var_int(client_command).var_int(0);
        c.send_raw(&w.buf).await.unwrap();
        wait(&mut c, 2000).await;
        drain(&mut c);
    }
    // `SIGN=x,y,z`: поставить табличку из слота 0 на блок под `x,y,z`, ответить
    // на редактор строками и кликнуть по ней снова (редактор `INTERACT`).
    if let Some(v) = std::env::var("SIGN").ok().map(|s| {
        s.split(',')
            .map(|n| n.trim().parse::<i64>().unwrap())
            .collect::<Vec<_>>()
    }) {
        let pack = |x: i64, y: i64, z: i64| {
            ((x & 0x3FF_FFFF) << 38) | ((z & 0x3FF_FFFF) << 12) | (y & 0xFFF)
        };
        let use_on = id(Direction::Serverbound, "use_item_on");
        let update = id(Direction::Serverbound, "sign_update");
        let editor = id(Direction::Clientbound, "open_sign_editor");
        c.capture_also.push(editor);
        let click = |pos: i64, face: i32, seq: i32| {
            let mut w = Writer::new();
            w.var_int(use_on).var_int(0).i64(pos).var_int(face);
            w.f32(0.5)
                .f32(1.0)
                .f32(0.5)
                .bool(false)
                .bool(false)
                .var_int(seq);
            w.buf
        };
        let opened = |c: &mut Client| {
            let n = c.captured_by.iter().filter(|(p, _)| *p == editor).count();
            c.captured_by.retain(|(p, _)| *p != editor);
            n
        };
        println!("> place sign");
        c.send_raw(&click(pack(v[0], v[1] - 1, v[2]), 1, 1))
            .await
            .unwrap();
        wait(&mut c, 1500).await;
        println!("  editor opened: {}", opened(&mut c));
        let mut w = Writer::new();
        w.var_int(update).i64(pack(v[0], v[1], v[2]));
        for l in ["Hello", "§cfrom", "bot", ""] {
            w.string(l);
        }
        w.var_int(1);
        c.send_raw(&w.buf).await.unwrap();
        wait(&mut c, 1500).await;
        println!("> click sign");
        c.send_raw(&click(pack(v[0], v[1], v[2]), 3, 2))
            .await
            .unwrap();
        wait(&mut c, 1500).await;
        println!("  editor opened: {}", opened(&mut c));
        drain(&mut c);
    }
    // `BOOK=1`: книга с пером в слоте 0 — правка, подпись с названием, ПКМ
    // (ждём `open_book`), затем две правки подряд (кик Paper «too quickly»).
    if std::env::var("BOOK").is_ok() {
        let edit = id(Direction::Serverbound, "edit_book");
        let use_item = id(Direction::Serverbound, "use_item");
        let open = id(Direction::Clientbound, "open_book");
        c.capture_also.push(open);
        let book = |pages: &[&str], title: Option<&str>| {
            let mut w = Writer::new();
            w.var_int(edit).var_int(0).var_int(pages.len() as i32);
            for p in pages {
                w.string(p);
            }
            w.bool(title.is_some());
            if let Some(t) = title {
                w.string(t);
            }
            w.buf
        };
        println!("> edit book");
        c.send_raw(&book(&["first page", "second"], None))
            .await
            .unwrap();
        wait(&mut c, 1500).await;
        println!("> sign book");
        c.send_raw(&book(&["first page", "second"], Some("Probe Book")))
            .await
            .unwrap();
        wait(&mut c, 1500).await;
        println!("> open book");
        let mut w = Writer::new();
        w.var_int(use_item).var_int(0).var_int(3).f32(0.0).f32(0.0);
        c.send_raw(&w.buf).await.unwrap();
        wait(&mut c, 1500).await;
        let opened = c.captured_by.iter().filter(|(p, _)| *p == open).count();
        c.captured_by.retain(|(p, _)| *p != open);
        println!("  open_book: {opened}");
        drain(&mut c);
    }
    // `DIG=x,y,z`: начать ломать блок (в творческом он ломается сразу) —
    // события ломания у плагинов (`BlockBreakEvent`).
    if let Some(p) = std::env::var("DIG").ok().map(|s| {
        let v: Vec<i64> = s.split(',').map(|n| n.trim().parse().unwrap()).collect();
        ((v[0] & 0x3FF_FFFF) << 38) | ((v[2] & 0x3FF_FFFF) << 12) | (v[1] & 0xFFF)
    }) {
        let action = id(Direction::Serverbound, "player_action");
        println!("> dig");
        let mut w = Writer::new();
        w.var_int(action).var_int(0).i64(p).u8(1).var_int(1);
        c.send_raw(&w.buf).await.unwrap();
        wait(&mut c, 2000).await;
        drain(&mut c);
    }
    // `HOLD_MS=n`: остаться в игре (для A/B-замеров тика с игроком).
    if let Some(ms) = std::env::var("HOLD_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        println!("> hold {ms}");
        wait(&mut c, ms).await;
        drain(&mut c);
    }
}
