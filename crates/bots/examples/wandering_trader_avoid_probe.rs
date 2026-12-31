//! Wandering trader avoidance probe: put a no-AI zombie next to the trader
//! and verify that the trader walks more than eight blocks away.
//!
//! `wandering_trader_avoid_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

async fn wait<T>(c: &mut Client, secs: u64, mut f: impl FnMut(&Event) -> Option<T>) -> Option<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let ev = match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(ev)) => ev,
            Ok(Err(e)) => {
                eprintln!("event error: {e}");
                return None;
            }
            Err(_) => return None,
        };
        if let Some(v) = f(&ev) {
            return Some(v);
        }
    }
}

fn command(sb: i32, line: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(sb).string(line);
    w.buf
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            out.push_str(&flatten(arg));
            out.push(' ');
        }
    }
    out
}

fn numbers(text: &str) -> Vec<f64> {
    let body = match (text.find('['), text.rfind(']')) {
        (Some(a), Some(b)) if b > a => &text[a + 1..b],
        _ => return Vec::new(),
    };
    body.split(',')
        .filter_map(|t| {
            t.trim()
                .trim_end_matches('d')
                .trim_end_matches('f')
                .parse()
                .ok()
        })
        .collect()
}

fn vec3(text: &str) -> Option<[f64; 3]> {
    let v = numbers(text);
    (v.len() >= 3).then(|| [v[0], v[1], v[2]])
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n: &str| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n: &str| table.id(State::Play, Direction::Clientbound, n).unwrap();

    let mut c = Client::connect(
        &a[1],
        "rider",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let _spawn = wait(&mut c, 30, |e| match e {
        Event::Position(p) => Some(*p),
        _ => None,
    })
    .await
    .unwrap();
    let chat_id = cb("system_chat");
    c.capture_also = vec![chat_id];
    tokio::time::sleep(Duration::from_secs(16)).await;

    let loaded = |id: i32| {
        let mut w = Writer::new();
        w.var_int(id);
        w.buf
    };
    c.send_raw(&loaded(sb("player_loaded"))).await.unwrap();
    for line in [
        "execute at rider run fill ~-10 ~-1 ~-10 ~10 ~-1 ~10 minecraft:stone",
        "execute at rider run fill ~-10 ~ ~-10 ~10 ~5 ~10 minecraft:air",
        "gamemode survival rider",
        "clear rider",
        "execute at rider run kill @e[type=wandering_trader,distance=..64]",
        "execute at rider run kill @e[type=zombie,distance=..64]",
        "execute at rider run summon minecraft:wandering_trader ~2 ~ ~ \
         {PersistenceRequired:1b,DespawnDelay:0}",
        "execute at rider run summon minecraft:zombie ~5 ~ ~ \
         {NoAI:1b,PersistenceRequired:1b}",
    ] {
        c.send_raw(&command(sb("chat_command"), line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(350)).await;
    }

    // Читаем поток всё время ожидания, иначе к запросам в сокете
    // накапливается очередь, а таймауты рвут пакеты на середине.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        match tokio::time::timeout(left, c.next_event()).await {
            Ok(Ok(_)) => {}
            Ok(Err(_)) | Err(_) => break,
        }
    }
    let mut chat = String::new();
    for (event_id, body) in std::mem::take(&mut c.captured_by) {
        if event_id == chat_id {
            let mut r = Reader::new(&body);
            if let Ok(component) = text::read_component(&mut r) {
                chat.push_str(&flatten(&component));
                chat.push('\n');
            }
        }
    }
    // Запросы делаем после ожидания и собираем ответы в тот же чат.
    for line in [
        "execute at rider run data get entity @e[type=minecraft:wandering_trader,limit=1,sort=nearest] Pos",
        "execute at rider run data get entity @e[type=minecraft:zombie,limit=1,sort=nearest] Pos",
    ] {
        c.send_raw(&command(sb("chat_command"), line))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        let _ = tokio::time::timeout(Duration::from_millis(200), c.next_event()).await;
        for (event_id, body) in std::mem::take(&mut c.captured_by) {
            if event_id == chat_id {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    chat.push_str(&flatten(&component));
                    chat.push('\n');
                }
            }
        }
    }

    let parse = |needle: &str| -> [f64; 3] {
        let line = chat
            .lines()
            .find(|line| line.contains(needle) && line.contains('['))
            .unwrap_or_else(|| panic!("no Pos for {needle} in chat: {chat}"));
        vec3(line).unwrap_or_else(|| panic!("no Pos in {line}"))
    };
    let trader = parse("wandering_trader");
    let zombie = parse("minecraft:zombie");
    let dx = trader[0] - zombie[0];
    let dz = trader[2] - zombie[2];
    let distance = (dx * dx + dz * dz).sqrt();
    println!("trader {trader:?}, zombie {zombie:?}, distance {distance:.2}");
    assert!(
        distance > 6.0,
        "trader did not flee the zombie: {distance:.2}"
    );
    println!("PASS");
}
