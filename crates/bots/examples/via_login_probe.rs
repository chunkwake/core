//! Проба входа клиентом чужой версии через ViaBackwards/ViaRewind: login,
//! configuration (если есть в версии) и первые пакеты play.
//!
//! `cargo run -p chunkwake-bots --example via_login_probe -- 127.0.0.1:25565 [протокол]`
//! Без протокола — 1.21.1 (767).

use chunkwake_net::Connection;
use chunkwake_protocol::packets::{Handshake, NextState};
use chunkwake_protocol::{Reader, Writer};
use tokio::net::TcpStream;

const DEFAULT_PROTOCOL: i32 = 767;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:25565".into());
    let protocol: i32 = std::env::args()
        .nth(2)
        .map_or(DEFAULT_PROTOCOL, |p| p.parse().expect("protocol"));
    let stream = TcpStream::connect(&addr).await.unwrap();
    let port = stream.peer_addr().unwrap().port();
    let mut c = Connection::new(stream);
    c.send(
        &Handshake {
            protocol_version: protocol,
            server_address: "localhost",
            server_port: port,
            next_state: NextState::Login,
        }
        .encode(),
    )
    .await
    .unwrap();
    let mut w = Writer::new();
    w.var_int(0x00).string("OldBot");
    if protocol >= 764 {
        w.uuid(uuid::Uuid::nil());
    } else if protocol >= 761 {
        w.bool(false);
    }
    c.send(&w.buf).await.unwrap();
    loop {
        let p = c.read_packet().await.expect("login");
        let mut r = Reader::new(&p);
        match r.var_int().unwrap() {
            0x03 => {
                let t = r.var_int().unwrap();
                println!("{protocol}: login set_compression {t}");
                c.codec.threshold = (t >= 0).then_some(t as usize);
            }
            0x02 => {
                println!("{protocol}: login success");
                break;
            }
            0x00 => {
                let reason = r.string(262144).unwrap_or_default();
                panic!("{protocol}: login disconnect {reason}");
            }
            id => println!("{protocol}: login packet 0x{id:02x}"),
        }
    }
    if protocol >= 764 {
        // login_acknowledged → configuration. В 1.20.2–1.20.4 (764–765)
        // finish_configuration = 0x02, disconnect = 0x01; в 1.20.5+ (766+)
        // finish = 0x03, select_known_packs = 0x0E (ответ 0x07).
        let old_config = protocol <= 765;
        let sb_finish: u8 = if old_config { 0x02 } else { 0x03 };
        let cb_finish = i32::from(sb_finish);
        let cb_disconnect: i32 = if old_config { 0x01 } else { 0x02 };
        c.send(&[0x03]).await.unwrap();
        c.flush().await.unwrap();
        let mut registries = 0;
        for _ in 0..400 {
            let p = match c.read_packet().await {
                Ok(p) => p,
                Err(e) => panic!("{protocol}: configuration: {e:?}"),
            };
            let mut r = Reader::new(&p);
            let id = r.var_int().unwrap();
            match id {
                0x07 => registries += 1,
                0x0E if !old_config => {
                    println!("{protocol}: configuration select_known_packs");
                    // Клиент без общих паков: сервер шлёт реестры целиком.
                    let mut w = Writer::new();
                    w.var_int(0x07).var_int(0);
                    c.send(&w.buf).await.unwrap();
                    c.flush().await.unwrap();
                }
                id if id == cb_finish => {
                    println!("{protocol}: configuration finish after {registries} registries");
                    c.send(&[sb_finish]).await.unwrap();
                    c.flush().await.unwrap();
                    break;
                }
                id if id == cb_disconnect => {
                    let reason = r.string(262144).unwrap_or_default();
                    panic!("{protocol}: configuration disconnect {reason}");
                }
                _ => {}
            }
        }
    }
    if protocol == DEFAULT_PROTOCOL {
        play_1211(&mut c).await;
    } else {
        play_other(&mut c, protocol).await;
    }
}

/// Play в формате 1.21.1: несколько секунд пакетов мира, ответы на
/// keep_alive и chunk_batch_finished; отключение — провал.
async fn play_1211(c: &mut Connection) {
    use std::collections::BTreeMap;
    let mut seen: BTreeMap<i32, usize> = BTreeMap::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    while let Ok(packet) = tokio::time::timeout_at(deadline, c.read_packet()).await {
        let p = packet.expect("play");
        let mut r = Reader::new(&p);
        let id = r.var_int().unwrap();
        *seen.entry(id).or_default() += 1;
        match id {
            // disconnect
            0x1D => panic!("play: disconnect {:?}", &p[1..p.len().min(200)]),
            // keep_alive → serverbound keep_alive
            0x26 => {
                let mut w = Writer::new();
                w.var_int(0x18).i64(r.i64().unwrap());
                c.send(&w.buf).await.unwrap();
                c.flush().await.unwrap();
            }
            // chunk_batch_finished → chunk_batch_received
            0x0C => {
                let mut w = Writer::new();
                w.var_int(0x08);
                w.buf.extend_from_slice(&25.0f32.to_be_bytes());
                c.send(&w.buf).await.unwrap();
                c.flush().await.unwrap();
            }
            _ => {}
        }
    }
    let login = seen.get(&0x2B).copied().unwrap_or(0);
    let chunks = seen.get(&0x27).copied().unwrap_or(0);
    println!("play: login {login}, chunks {chunks}, packets {seen:x?}");
    assert_eq!(login, 1, "play login");
    assert!(chunks > 0, "chunks");
}

/// Play старой версии: копим пакеты до таймаута и проверяем, что мир
/// пришёл (много пакетов и крупные чанки), id пакетов не выходят за байт
/// (признак сбоя фрейминга/сжатия) и соединение не оборвано.
async fn play_other(c: &mut Connection, protocol: i32) {
    use std::collections::BTreeMap;
    let mut seen: BTreeMap<i32, usize> = BTreeMap::new();
    let mut total = 0usize;
    let mut max_len = 0usize;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        match tokio::time::timeout_at(deadline, c.read_packet()).await {
            Err(_) => break,
            Ok(Err(e)) => panic!("{protocol}: play connection error {e:?}"),
            Ok(Ok(p)) => {
                let mut r = Reader::new(&p);
                let id = r.var_int().unwrap_or(-1);
                assert!(
                    (0..=0xff).contains(&id),
                    "{protocol}: bad play packet id {id} ({} bytes)",
                    p.len()
                );
                *seen.entry(id).or_default() += 1;
                total += 1;
                max_len = max_len.max(p.len());
            }
        }
    }
    println!(
        "{protocol}: play packets {total}, max_len {max_len}, ids {:x?}",
        seen.keys()
    );
    assert!(
        total > 100,
        "{protocol}: слишком мало пакетов play: {total}"
    );
}
