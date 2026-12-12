//! Golden dandelion probe: feed a baby cow twice and let the runner check the
//! `AgeLocked`/`Age` NBT between the two uses.
//!
//! `golden_dandelion_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::time::Duration;

async fn wait<T>(c: &mut Client, secs: u64, mut f: impl FnMut(&Event) -> Option<T>) -> Option<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let ev = match tokio::time::timeout_at(deadline, c.next_event()).await {
            Ok(Ok(ev)) => ev,
            Ok(Err(e)) => {
                eprintln!("event error while waiting: {e}");
                return None;
            }
            Err(_) => return None,
        };
        if let Some(v) = f(&ev) {
            return Some(v);
        }
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n: &str| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let cow_ty = reg["minecraft:entity_type"]["entries"]["minecraft:cow"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;

    let mut c = Client::connect(&a[1], "rider", ids, 777, "26.3")
        .await
        .unwrap();
    let spawn = wait(&mut c, 30, |e| match e {
        Event::Position(p) => Some(*p),
        _ => None,
    })
    .await
    .unwrap();
    let cow = wait(&mut c, 60, |e| match e {
        Event::EntitySpawned {
            entity_id,
            kind,
            pos,
        } if *kind == cow_ty
            && ((pos[0] - spawn[0]).powi(2)
                + (pos[1] - spawn[1]).powi(2)
                + (pos[2] - spawn[2]).powi(2))
            .sqrt()
                < 6.0 =>
        {
            Some(*entity_id)
        }
        _ => None,
    })
    .await
    .expect("cow not spawned near the player");

    let interact = |cow: i32| {
        let mut w = Writer::new();
        w.var_int(sb("interact"))
            .var_int(cow)
            .var_int(0)
            .u8(0)
            .bool(false);
        w.buf
    };
    c.send_raw(&interact(cow)).await.unwrap();
    println!("first use on cow {cow}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    c.send_raw(&interact(cow)).await.unwrap();
    println!("second use on cow {cow}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!("PASS");
}
