//! Живая проба служебных serverbound-пакетов: `pong`, `chat_ack`,
//! `chat_session_update`, `client_tick_end`, `configuration_acknowledged`,
//! `debug_subscription_request` не рвут соединение, а `cookie_response`
//! отключает клиента с `multiplayer.disconnect.unexpected_query_response`.
//!
//! `common_packets_probe <addr> <packets.json>`

use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: common_packets_probe <addr> <packets.json>");
        std::process::exit(2);
    }
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |name| table.id(State::Play, Direction::Serverbound, name).unwrap();
    let cb = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let ping_request = sb("ping_request");
    let pong_response = cb("pong_response");
    let disconnect = cb("disconnect");

    let mut c = Client::connect(
        &a[1],
        "Ada",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![pong_response, disconnect];
    loop {
        if let Event::Position(_) = c.next_event().await.unwrap() {
            break;
        }
    }

    let packet = |build: &dyn Fn(&mut Writer)| {
        let mut w = Writer::new();
        build(&mut w);
        w.buf
    };
    let packets = [
        // pong: int id (big-endian)
        packet(&|w| {
            w.var_int(sb("pong")).i32(0x1234_5678);
        }),
        // chat_ack: varint offset
        packet(&|w| {
            w.var_int(sb("chat_ack")).var_int(0);
        }),
        // chat_session_update: тело не разбираем — сервер без валидатора ключей
        packet(&|w| {
            w.var_int(sb("chat_session_update"));
        }),
        // client_tick_end: пустой
        packet(&|w| {
            w.var_int(sb("client_tick_end"));
        }),
        // configuration_acknowledged: пустой
        packet(&|w| {
            w.var_int(sb("configuration_acknowledged"));
        }),
        // debug_subscription_request: пустой набор
        packet(&|w| {
            w.var_int(sb("debug_subscription_request")).var_int(0);
        }),
    ];
    for p in packets {
        c.send_raw(&p).await.unwrap();
    }

    // Соединение живо: ping_request → pong_response с тем же временем.
    c.captured_by.clear();
    let stamp = 0x1122_3344_5566_7788i64;
    let mut ping = Writer::new();
    ping.var_int(ping_request).i64(stamp);
    c.send_raw(&ping.buf).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
    let mut pong_ok = false;
    loop {
        if let Some((_, body)) = c.captured_by.iter().find(|(id, _)| *id == pong_response) {
            pong_ok = Reader::new(body).i64().ok() == Some(stamp);
            break;
        }
        match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                eprintln!("next_event: {error}");
                break;
            }
            Err(_) => break,
        }
    }

    // cookie_response без запроса: ваниль отключает клиента.
    c.captured_by.clear();
    let mut cookie = Writer::new();
    cookie
        .var_int(sb("cookie_response"))
        .string("minecraft:probe")
        .bool(false);
    c.send_raw(&cookie.buf).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
    let mut disconnected = false;
    loop {
        match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(_)) => {}
            Ok(Err(_)) => {
                disconnected = true;
                break;
            }
            Err(_) => break,
        }
    }
    let reason = c
        .captured_by
        .iter()
        .find(|(id, _)| *id == disconnect)
        .is_some_and(|(_, body)| {
            contains(body, b"multiplayer.disconnect.unexpected_query_response")
        });

    let bad = !pong_ok || !disconnected || !reason;
    println!(
        "COMMON_PACKETS_PROBE pong={pong_ok} disconnected={disconnected} reason={reason} bad={}",
        usize::from(bad)
    );
    if bad {
        std::process::exit(1);
    }
}
