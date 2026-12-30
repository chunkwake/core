//! Компонент `minecraft:consumable` на несъедобном предмете: бумагу можно
//! «съесть» (`Item.use` смотрит на компонент, а не на вид предмета).
//!
//! `consumable_probe <addr> <packets.json>`; оператор — `boater`. Итог видно в
//! консоли: `data get entity boater Inventory` — одна бумага из двух.
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

async fn pump(c: &mut Client, ms: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(event) = tokio::time::timeout_at(deadline, c.next_event()).await {
        event.expect("соединение");
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    pump(&mut c, 3000).await;
    for line in [
        "gamemode survival",
        "clear @s",
        "item replace entity @s hotbar.0 with \
         minecraft:paper[minecraft:consumable={consume_seconds:0.5f,animation:\"none\"}] 2",
    ] {
        let mut w = Writer::new();
        w.var_int(sb("chat_command")).string(line);
        c.send_raw(&w.buf).await.unwrap();
        pump(&mut c, 300).await;
    }
    let mut w = Writer::new();
    w.var_int(sb("set_carried_item")).u16(0);
    c.send_raw(&w.buf).await.unwrap();
    let mut w = Writer::new();
    w.var_int(sb("use_item"))
        .var_int(0)
        .var_int(1)
        .f32(0.0)
        .f32(0.0);
    c.send_raw(&w.buf).await.unwrap();
    pump(&mut c, 12000).await;
    println!("consumable_probe: done");
}
