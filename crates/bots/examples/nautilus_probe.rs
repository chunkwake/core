//! `nautilus_probe <addr> <packets.json>`: оба вида, вариант, метаданные и
//! настоящая экипировка `Drowned.finalizeSpawn` в пакетах клиента 26.3.
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, inventory};
use std::{collections::HashSet, time::Duration};
use tokio::time::{Instant, timeout_at};

async fn command(c: &mut Client, id: i32, command: &str) {
    let mut w = Writer::new();
    w.var_int(id).string(command);
    c.send_raw(&w.buf).await.unwrap();
}

async fn pump(c: &mut Client, ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while let Ok(event) = timeout_at(end, c.next_event()).await {
        event.unwrap();
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<_> = std::env::args().collect();
    let path = std::path::Path::new(&args[2]);
    let table = PacketTable::load(path).unwrap();
    let reg: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.with_file_name("registries.json")).unwrap())
            .unwrap();
    let ty = |name: &str| {
        reg["minecraft:entity_type"]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let shell = reg["minecraft:item"]["entries"]["minecraft:nautilus_shell"]["protocol_id"]
        .as_i64()
        .unwrap() as i32;
    let sb = table
        .id(State::Play, Direction::Serverbound, "chat_command")
        .unwrap();
    let cb = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let (add, meta, gear, ride) = (
        cb("add_entity"),
        cb("set_entity_data"),
        cb("set_equipment"),
        cb("set_passengers"),
    );
    let mut c = Client::connect(
        &args[1],
        "rider",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![add, meta, gear, ride];
    // Команды до готовности клиента сервер может обработать позже, чем мы
    // начнём следующую серию: ждём вход в игру и сброс позиции.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !matches!(
        timeout_at(deadline, c.next_event()).await.unwrap().unwrap(),
        chunkwake_bots::Event::Position(_)
    ) {}
    for cmd in [
        "gamemode creative",
        "difficulty peaceful",
        "difficulty normal",
        "gamerule doMobSpawning false",
        "time set midnight",
    ] {
        command(&mut c, sb, cmd).await;
        pump(&mut c, 300).await;
    }
    // Учитываем отложенную загрузку сохранённых мобов: граница новой серии —
    // полученные метаданные обоих призванных наутилусов, а не время отправки.
    c.captured_by.clear();
    let tag = format!("nautilus_spawn_{}", std::process::id());
    command(
        &mut c,
        sb,
        &format!("summon minecraft:nautilus ~1 ~ ~ {{Age:-1200,NoAI:1b,Tags:[\"{tag}\"]}}"),
    )
    .await;
    command(
        &mut c,
        sb,
        &format!("summon minecraft:zombie_nautilus ~2 ~ ~ {{variant:\"minecraft:warm\",NoAI:1b,Tags:[\"{tag}\"]}}"),
    )
    .await;
    let mut baby = None;
    let mut mount = None;
    let mut baby_flag = false;
    let mut warm = false;
    let mut drowned = HashSet::new();
    let mut shells = HashSet::new();
    let mut unexpected = false;
    let mut ready_at = None;
    let mut batches = 0;
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        // Первая загрузка мира может задержать add_entity на несколько секунд.
        // Не ставим новую пачку в очередь, пока не увидели предыдущую.
        if ready_at.is_some_and(|t| Instant::now() >= t)
            && batches < 16
            && drowned.len() >= batches * 32
        {
            batches += 1;
            for _ in 0..32 {
                command(
                    &mut c,
                    sb,
                    &format!("execute summon minecraft:drowned run tag @s add {tag}"),
                )
                .await;
            }
        }
        pump(&mut c, 500).await;
        for (id, body) in std::mem::take(&mut c.captured_by) {
            let mut r = Reader::new(&body);
            let entity = r.var_int().unwrap();
            if id == add {
                r.bytes(16).unwrap();
                let kind = r.var_int().unwrap();
                if kind == ty("minecraft:nautilus") {
                    baby = Some(entity);
                }
                if kind == ty("minecraft:zombie_nautilus") {
                    unexpected |= batches > 0 && mount.is_some_and(|id| id != entity);
                    mount = Some(entity);
                }
                if batches > 0 && kind == ty("minecraft:drowned") {
                    drowned.insert(entity);
                }
            } else if id == meta && (Some(entity) == baby || Some(entity) == mount) {
                loop {
                    let idx = r.u8().unwrap();
                    if idx == 0xff {
                        break;
                    }
                    match r.var_int().unwrap() {
                        0 => {
                            r.u8().unwrap();
                        }
                        1 => {
                            r.var_int().unwrap();
                        }
                        3 => {
                            r.f32().unwrap();
                        }
                        8 => {
                            let value = r.bool().unwrap();
                            baby_flag |= Some(entity) == baby && idx == 16 && value;
                        }
                        32 => {
                            let value = r.var_int().unwrap();
                            warm |= Some(entity) == mount && idx == 21 && value == 1;
                        }
                        _ => break,
                    }
                }
            } else if id == gear && drowned.contains(&entity) {
                while let Ok(slot) = r.u8() {
                    let Ok(stack) = inventory::read_stack(&mut r) else {
                        break;
                    };
                    // OFFHAND: индекс 1 внутри Mob, сетевой ID 5 в 26.3.
                    if slot & 127 == 5 && stack.is_some_and(|s| s.item == shell && s.count == 1) {
                        shells.insert(entity);
                    }
                    if slot & 128 == 0 {
                        break;
                    }
                }
            } else if batches > 0 && id == ride && Some(entity) == mount && r.var_int().unwrap() > 0
            {
                unexpected = true;
            }
        }
        if baby_flag && warm && ready_at.is_none() {
            ready_at = Some(Instant::now() + Duration::from_secs(2));
        }
        if !shells.is_empty() && warm && baby_flag && drowned.len() >= batches * 32 {
            break;
        }
    }
    command(&mut c, sb, &format!("kill @e[tag={tag}]")).await;
    pump(&mut c, 3000).await;
    println!(
        "nautilus={baby:?} baby={baby_flag}, zombie_nautilus={mount:?} warm={warm}, drowned={} shells={} unexpected_jockey={unexpected}",
        drowned.len(),
        shells.len()
    );
    assert!(baby_flag && warm && !unexpected && !shells.is_empty());
}
