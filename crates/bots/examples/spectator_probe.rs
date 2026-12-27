//! Живая проба `spectator_action`: наблюдатель выбирает корову и получает
//! `set_camera` с её сетевым ID; в выживании пакет игнорируется.
//!
//! `spectator_probe <addr> <packets.json>`

use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

async fn drain(c: &mut Client, ms: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    loop {
        match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                eprintln!("next_event: {error}");
                break;
            }
            Err(_) => break,
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: spectator_probe <addr> <packets.json>");
        std::process::exit(2);
    }
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let id = |d, n| table.id(State::Play, d, n).unwrap();
    let chat = id(Direction::Serverbound, "chat_command");
    let action = id(Direction::Serverbound, "spectator_action");
    let add_entity = id(Direction::Clientbound, "add_entity");
    let set_camera = id(Direction::Clientbound, "set_camera");

    let mut c = Client::connect(
        &a[1],
        "Ada",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![add_entity, set_camera];
    loop {
        if let Event::Position(_) = c.next_event().await.unwrap() {
            break;
        }
    }
    drain(&mut c, 3000).await;
    let command = |text: &str| {
        let mut w = Writer::new();
        w.var_int(chat).string(text);
        w.buf
    };
    c.send_raw(&command("gamemode spectator @s")).await.unwrap();
    drain(&mut c, 300).await;
    c.send_raw(&command("tp @s 8 64 8.5 0 0")).await.unwrap();
    drain(&mut c, 700).await;
    c.captured_by.clear();
    c.send_raw(&command("summon minecraft:cow 8 64 8 {NoAI:1b}"))
        .await
        .unwrap();
    drain(&mut c, 500).await;
    let cow = c
        .captured_by
        .iter()
        .find(|(pid, _)| *pid == add_entity)
        .and_then(|(_, body)| Reader::new(body).var_int().ok());
    let Some(cow) = cow else {
        println!("SPECTATOR_PROBE cow=missing bad=1");
        std::process::exit(1);
    };
    c.captured_by.clear();
    let mut w = Writer::new();
    w.var_int(action).var_int(cow + 1);
    c.send_raw(&w.buf).await.unwrap();
    drain(&mut c, 400).await;
    let camera = c
        .captured_by
        .iter()
        .find(|(pid, _)| *pid == set_camera)
        .and_then(|(_, body)| Reader::new(body).var_int().ok());

    // В выживании тот же пакет не должен менять камеру.
    c.send_raw(&command("gamemode survival @s")).await.unwrap();
    drain(&mut c, 300).await;
    c.captured_by.clear();
    let mut w = Writer::new();
    w.var_int(action).var_int(cow + 1);
    c.send_raw(&w.buf).await.unwrap();
    drain(&mut c, 300).await;
    let survival_cameras = c
        .captured_by
        .iter()
        .filter(|(pid, _)| *pid == set_camera)
        .count();

    let ok = camera == Some(cow) && survival_cameras == 0;
    println!(
        "SPECTATOR_PROBE cow={cow} camera={camera:?} survival_cameras={survival_cameras} bad={}",
        usize::from(!ok)
    );
    if !ok {
        std::process::exit(1);
    }
}
