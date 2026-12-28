//! Подушка глазами клиента: бот садится, сходит шифтом, садится снова,
//! ломает её ударом под собой; всё, что прислал сервер, печатается.
//! Против ванили и нашего сервера вывод должен совпадать.
//!
//! `cushion_probe <addr> <packets.json> <имя оператора>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

/// Печатает всё, что касается подушки и места игрока, за `ms`.
async fn watch(c: &mut Client, ms: u64, what: &str, cushion_ty: i32, item_ty: i32) -> Option<i32> {
    println!("{what}");
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    let mut cushion = None;
    while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, c.next_event()).await {
        match event {
            Event::EntitySpawned {
                entity_id,
                kind,
                pos,
            } if kind == cushion_ty => {
                cushion = Some(entity_id);
                println!("  подушка {pos:?}");
            }
            Event::EntitySpawned { kind, .. } if kind == item_ty => println!("  предмет"),
            Event::EntityPassengers { passengers, .. } => {
                println!("  пассажиров {}", passengers.len());
            }
            Event::EntityRemoved(ids) => println!("  исчезло {}", ids.len()),
            Event::Position(p) => println!("  место {p:?}"),
            _ => {}
        }
    }
    cushion
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n: &str| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let registries = std::path::Path::new(&a[2]).with_file_name("registries.json");
    let reg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(registries).unwrap()).unwrap();
    let ty = |n: &str| {
        let id = &reg["minecraft:entity_type"]["entries"][n]["protocol_id"];
        id.as_i64().unwrap() as i32
    };
    let (cushion_ty, item_ty) = (ty("minecraft:cushion"), ty("minecraft:item"));
    let mut c = Client::connect(
        &a[1],
        &a[3],
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    watch(&mut c, 2000, "вход", -1, -1).await;
    let cmd = |s: &str| {
        let mut w = Writer::new();
        w.var_int(sb("chat_command")).string(s);
        w.buf
    };
    let input = |bits: u8| {
        let mut w = Writer::new();
        w.var_int(sb("player_input")).u8(bits);
        w.buf
    };
    let interact = |id: i32| {
        let mut w = Writer::new();
        w.var_int(sb("interact")).var_int(id);
        w.var_int(0).u8(0).bool(false);
        w.buf
    };
    for line in [
        "gamemode survival",
        "tp @s 4.5 -60 2.5 0 0",
        "kill @e[type=!player]",
    ] {
        c.send_raw(&cmd(line)).await.unwrap();
    }
    watch(&mut c, 1000, "подготовка", -1, -1).await;
    c.move_to([4.5, -60.0, 2.5]).await.unwrap();
    c.send_raw(&cmd("summon cushion 2.5 -60 2.5 {color:\"red\"}"))
        .await
        .unwrap();
    let cushion = watch(&mut c, 800, "призыв", cushion_ty, item_ty)
        .await
        .expect("подушка не появилась");
    c.send_raw(&interact(cushion)).await.unwrap();
    watch(&mut c, 800, "сел", cushion_ty, item_ty).await;
    c.send_raw(&input(0x20)).await.unwrap();
    watch(&mut c, 800, "шифт", cushion_ty, item_ty).await;
    c.send_raw(&input(0)).await.unwrap();
    c.send_raw(&interact(cushion)).await.unwrap();
    watch(&mut c, 800, "сел снова", cushion_ty, item_ty).await;
    c.send_raw(&cmd("tp @e[type=cushion] 3.5 -60 2.5"))
        .await
        .unwrap();
    watch(&mut c, 800, "перенос подушки", cushion_ty, item_ty).await;
    c.send_raw(&cmd("damage @e[type=cushion,limit=1] 1"))
        .await
        .unwrap();
    watch(&mut c, 800, "сломана под игроком", cushion_ty, item_ty).await;
    c.send_raw(&cmd("data get entity @s Pos")).await.unwrap();
    watch(&mut c, 500, "конец", cushion_ty, item_ty).await;
}
