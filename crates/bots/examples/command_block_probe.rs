//! Живая проба командного блока: редактор открывается gamemaster'у
//! (`block_entity_data` по ПКМ), правка из `set_command_block` доходит до
//! блок-сущности и всех в измерении, а сигнал редстоуна выполняет команду.
//!
//! `command_block_probe <addr> <packets.json>`

use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use chunkwake_protocol::play::pack_block_pos;
use std::time::Duration;

async fn drain(c: &mut Client, ms: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(Ok(_)) = tokio::time::timeout_at(deadline, c.next_event()).await {}
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: command_block_probe <addr> <packets.json>");
        std::process::exit(2);
    }
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let id = |d, n| table.id(State::Play, d, n).unwrap();
    let chat = id(Direction::Serverbound, "chat_command");
    let use_on = id(Direction::Serverbound, "use_item_on");
    let set_cb = id(Direction::Serverbound, "set_command_block");
    let be_data = id(Direction::Clientbound, "block_entity_data");
    let sys_chat = id(Direction::Clientbound, "system_chat");

    let mut c = Client::connect(
        &a[1],
        "Ada",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![be_data, sys_chat];
    loop {
        if let Event::Position(_) = c.next_event().await.unwrap() {
            break;
        }
    }
    drain(&mut c, 1200).await;

    let command = |text: &str| {
        let mut w = Writer::new();
        w.var_int(chat).string(text);
        w.buf
    };
    let pos = [8, 64, 8];
    let packed = pack_block_pos(pos);
    c.send_raw(&command("gamemode creative @s")).await.unwrap();
    drain(&mut c, 250).await;
    c.send_raw(&command(
        "setblock 8 64 8 minecraft:command_block[facing=east,conditional=false]",
    ))
    .await
    .unwrap();
    drain(&mut c, 250).await;
    c.send_raw(&command("tp @s 8 64 9 0 0")).await.unwrap();
    drain(&mut c, 300).await;

    // ПКМ по блоку пустой рукой (up face, центр грани).
    let mut w = Writer::new();
    w.var_int(use_on)
        .var_int(0)
        .i64(packed)
        .var_int(1)
        .f32(0.5)
        .f32(1.0)
        .f32(0.5)
        .u8(0)
        .u8(0)
        .var_int(1);
    c.captured_by.clear();
    c.send_raw(&w.buf).await.unwrap();
    drain(&mut c, 400).await;
    let open_be = c.captured_by.iter().any(|(pid, body)| {
        *pid == be_data
            && body
                .windows("TrackOutput".len())
                .any(|w| w == b"TrackOutput")
    });

    // Правка редактора: импульсный режим (ordinal 2), TrackOutput=true.
    let cmd_text = "scoreboard players set A cbt 42";
    let mut w = Writer::new();
    w.var_int(set_cb)
        .i64(packed)
        .string(cmd_text)
        .var_int(2)
        .u8(1);
    c.captured_by.clear();
    c.send_raw(&w.buf).await.unwrap();
    drain(&mut c, 400).await;
    let updated_be = c.captured_by.iter().any(|(pid, body)| {
        *pid == be_data
            && body
                .windows(cmd_text.len())
                .any(|w| w == cmd_text.as_bytes())
    });
    let feedback = c.captured_by.iter().any(|(pid, body)| {
        *pid == sys_chat
            && body
                .windows("advMode.setCommand.success".len())
                .any(|w| w == b"advMode.setCommand.success")
    });

    c.send_raw(&command("scoreboard objectives add cbt dummy"))
        .await
        .unwrap();
    drain(&mut c, 250).await;
    c.send_raw(&command("setblock 7 64 8 minecraft:redstone_block"))
        .await
        .unwrap();
    drain(&mut c, 300).await;
    c.captured_by.clear();
    c.send_raw(&command(
        "execute if score A cbt matches 42 run tellraw @s \"cbt_ok\"",
    ))
    .await
    .unwrap();
    drain(&mut c, 400).await;
    let score = c.captured_by.iter().any(|(pid, body)| {
        *pid == sys_chat && body.windows(b"cbt_ok".len()).any(|w| w == b"cbt_ok")
    });
    // Живой `LastOutput` и счётчик успеха.
    c.captured_by.clear();
    c.send_raw(&command("data get block 8 64 8 SuccessCount"))
        .await
        .unwrap();
    drain(&mut c, 400).await;
    let success = c
        .captured_by
        .iter()
        .filter(|(pid, _)| *pid == sys_chat)
        .any(|(_, body)| {
            body.windows(b"SuccessCount".len())
                .any(|w| w == b"SuccessCount")
        });

    let bad = usize::from(!open_be)
        + usize::from(!updated_be)
        + usize::from(!feedback)
        + usize::from(!score)
        + usize::from(!success);
    println!(
        "COMMAND_BLOCK_PROBE open_be={open_be} updated_be={updated_be} feedback={feedback} score={score} success={success} bad={bad}"
    );
    if bad > 0 {
        std::process::exit(1);
    }
}
