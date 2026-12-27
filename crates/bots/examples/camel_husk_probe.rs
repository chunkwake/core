//! `CamelHusk`: тип 20, `LastPoseTick` (20, VarLong), NBT-пассажиры,
//! кормление, седло, посадка, `/data merge` и удаление по тегам.
//!
//! `camel_husk_probe <addr> <packets.json>`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, inventory};
use std::{path::Path, time::Duration};
use tokio::time::{Instant, timeout_at};

const X: i32 = 3300;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    client: Client,
    table: PacketTable,
}

impl Probe {
    fn cb(&self, name: &str) -> i32 {
        self.table
            .id(State::Play, Direction::Clientbound, name)
            .unwrap()
    }

    async fn send(&mut self, name: &str, body: impl FnOnce(&mut Writer)) {
        let mut w = Writer::new();
        w.var_int(
            self.table
                .id(State::Play, Direction::Serverbound, name)
                .unwrap(),
        );
        body(&mut w);
        self.client.send_raw(&w.buf).await.unwrap();
    }

    async fn command(&mut self, line: &str) {
        self.send("chat_command", |w| {
            w.string(line);
        })
        .await;
    }

    async fn pump(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            if timeout_at(end, self.client.next_event()).await.is_err() {
                break;
            }
        }
    }

    async fn wait<T>(
        &mut self,
        label: &str,
        mut parse: impl FnMut(i32, &mut Reader<'_>) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut cursor = 0;
        while Instant::now() < deadline {
            while let Some((id, body)) = self.client.captured_by.get(cursor) {
                if let Some(value) = parse(*id, &mut Reader::new(body)) {
                    self.client.captured_by.remove(cursor);
                    return value;
                }
                cursor += 1;
            }
            timeout_at(deadline, self.client.next_event())
                .await
                .unwrap_or_else(|_| panic!("timeout waiting for {label}"))
                .unwrap();
        }
        panic!("timeout waiting for {label}");
    }

    async fn wait_add(&mut self, uuid: [u8; 16], kind: i32, label: &str) -> i32 {
        let add = self.cb("add_entity");
        self.wait(label, |id, r| {
            if id != add {
                return None;
            }
            let entity = r.var_int().ok()?;
            if r.bytes(16).ok()? != uuid || r.var_int().ok()? != kind {
                return None;
            }
            Some(entity)
        })
        .await
    }

    async fn wait_meta(
        &mut self,
        entity: i32,
        index: i32,
        kind: i32,
        matches: impl Fn(i64) -> bool,
        label: &str,
    ) {
        let meta = self.cb("set_entity_data");
        self.wait(label, |id, r| {
            if id != meta || r.var_int().ok()? != entity {
                return None;
            }
            loop {
                let key = r.u8().ok()?;
                if key == 0xff {
                    break;
                }
                let ty = r.var_int().ok()?;
                let value = match ty {
                    0 => i64::from(r.u8().ok()?),
                    1 => i64::from(r.var_int().ok()?),
                    2 => r.var_long().ok()?,
                    3 => i64::from(r.f32().ok()?.to_bits()),
                    8 => i64::from(u8::from(r.bool().ok()?)),
                    _ => return None,
                };
                if i32::from(key) == index && ty == kind {
                    return matches(value).then_some(());
                }
            }
            None
        })
        .await;
    }

    async fn wait_equipment(&mut self, entity: i32, slot: u8, item: i32, label: &str) {
        let equipment = self.cb("set_equipment");
        self.wait(label, |id, r| {
            if id != equipment || r.var_int().ok()? != entity {
                return None;
            }
            loop {
                let key = r.u8().ok()?;
                let stack = inventory::read_stack(r).ok()?;
                if key & 127 == slot && stack.is_some_and(|s| s.item == item) {
                    return Some(());
                }
                if key & 128 == 0 {
                    return None;
                }
            }
        })
        .await;
    }

    async fn wait_passengers(
        &mut self,
        vehicle: i32,
        matches: impl Fn(&[i32]) -> bool,
        label: &str,
    ) {
        let packet = self.cb("set_passengers");
        self.wait(label, |id, r| {
            if id != packet || r.var_int().ok()? != vehicle {
                return None;
            }
            let count = r.var_int().ok()?;
            let mut ids = Vec::with_capacity(count.max(0) as usize);
            for _ in 0..count.max(0) {
                ids.push(r.var_int().ok()?);
            }
            matches(&ids).then_some(())
        })
        .await;
    }

    async fn interact(&mut self, mount: i32) {
        self.send("interact", |w| {
            w.var_int(mount).var_int(0).u8(0).bool(false);
        })
        .await;
    }

    async fn hold_slot_0(&mut self) {
        self.send("set_carried_item", |w| {
            w.u16(0);
        })
        .await;
    }
}

fn nbt_uuid(uuid: [u8; 16]) -> String {
    uuid.as_chunks::<4>()
        .0
        .iter()
        .map(|word| i32::from_be_bytes(*word).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

#[tokio::main]
async fn main() {
    let args: Vec<_> = std::env::args().collect();
    let path = Path::new(&args[2]);
    let table = PacketTable::load(path).unwrap();
    let registry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.with_file_name("registries.json")).unwrap())
            .unwrap();
    let id_of = |kind: &str, name: &str| {
        registry[format!("minecraft:{kind}")]["entries"][format!("minecraft:{name}")]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let ty = |name: &str| id_of("entity_type", name);
    let item = |name: &str| id_of("item", name);
    let mut p = Probe {
        client: Client::connect(
            &args[1],
            "rider",
            Ids::load(&table).unwrap(),
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap(),
        table,
    };
    p.client.capture_also = [
        "add_entity",
        "set_entity_data",
        "set_equipment",
        "set_passengers",
        "remove_entities",
    ]
    .map(|name| p.cb(name))
    .to_vec();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !matches!(
        timeout_at(deadline, p.client.next_event())
            .await
            .unwrap()
            .unwrap(),
        Event::Position(_)
    ) {}
    for line in [
        "difficulty peaceful".to_owned(),
        "gamemode survival".to_owned(),
        "difficulty normal".to_owned(),
        "gamerule doMobSpawning false".to_owned(),
        "time set noon".to_owned(),
        "effect give @s minecraft:resistance 999 4 true".to_owned(),
        "effect give @s minecraft:regeneration 999 2 true".to_owned(),
        "clear @s".to_owned(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 12,
            Z - 12,
            X + 12,
            Z + 12
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 12,
            Z - 12,
            X + 12,
            Y + 6,
            Z + 12
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 90 0"),
    ] {
        p.command(&line).await;
        p.pump(120).await;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        ^ (u128::from(std::process::id()) << 64);
    let base = format!("chprobe{nonce:x}");
    let uuid = |seq: u128| (nonce.wrapping_add(seq) ^ 0x9e37_79b9_7f4a_7c15).to_be_bytes();
    let (uuid1, uuid2, uuid3, uuid_husk, uuid_parched) =
        (uuid(1), uuid(2), uuid(3), uuid(4), uuid(5));
    p.client.captured_by.clear();
    for (at_x, uuid, pose, extra) in [
        (
            X + 2,
            uuid1,
            12345,
            format!("Health:10.0f,Tags:[\"{base}\",\"{base}_main\"]"),
        ),
        (
            X + 4,
            uuid2,
            -54321,
            format!("NoAI:1b,Tags:[\"{base}\",\"{base}_pose\"]"),
        ),
    ] {
        p.command(&format!(
            "summon minecraft:camel_husk {at_x}.5 {Y} {Z}.5 {{UUID:[I;{}],NoAI:1b,PersistenceRequired:1b,LastPoseTick:{pose}L,{extra}}}",
            nbt_uuid(uuid)
        ))
        .await;
    }
    let mount1 = p
        .wait_add(uuid1, ty("camel_husk"), "add camel_husk 1")
        .await;
    let mount2 = p
        .wait_add(uuid2, ty("camel_husk"), "add camel_husk 2")
        .await;
    assert_eq!(ty("camel_husk"), 20);
    p.wait_meta(mount1, 20, 2, |v| v == 12345, "LastPoseTick 12345")
        .await;
    p.wait_meta(mount2, 20, 2, |v| v == -54321, "LastPoseTick -54321")
        .await;
    p.wait_meta(
        mount1,
        9,
        3,
        |v| f32::from_bits(v as u32) == 10.0,
        "health 10",
    )
    .await;

    p.client.captured_by.clear();
    p.command(&format!(
        "summon minecraft:camel_husk {}.5 {Y} {Z}.5 {{UUID:[I;{}],NoAI:1b,PersistenceRequired:1b,Tags:[\"{base}\",\"{base}_pass\"],Passengers:[{{id:\"minecraft:husk\",UUID:[I;{}],NoAI:1b,Tags:[\"{base}\"]}},{{id:\"minecraft:parched\",UUID:[I;{}],NoAI:1b,Tags:[\"{base}\"]}}]}}",
        X + 6,
        nbt_uuid(uuid3),
        nbt_uuid(uuid_husk),
        nbt_uuid(uuid_parched)
    ))
    .await;
    let mount3 = p
        .wait_add(uuid3, ty("camel_husk"), "add passenger mount")
        .await;
    let husk = p
        .wait_add(uuid_husk, ty("husk"), "add husk passenger")
        .await;
    let parched = p
        .wait_add(uuid_parched, ty("parched"), "add parched passenger")
        .await;
    p.wait_passengers(
        mount3,
        |ids| ids == [husk, parched],
        "passengers [husk, parched]",
    )
    .await;

    p.client.captured_by.clear();
    p.command("give @s minecraft:rabbit_foot 1").await;
    p.hold_slot_0().await;
    p.interact(mount1).await;
    p.wait_meta(
        mount1,
        9,
        3,
        |v| f32::from_bits(v as u32) == 12.0,
        "fed health 12",
    )
    .await;
    p.command("clear @s").await;
    p.command("give @s minecraft:saddle 1").await;
    p.hold_slot_0().await;
    p.client.captured_by.clear();
    p.interact(mount1).await;
    p.wait_equipment(mount1, 7, item("saddle"), "saddle equipment")
        .await;
    p.command("clear @s").await;
    p.hold_slot_0().await;
    p.client.captured_by.clear();
    p.interact(mount1).await;
    let player = p.client.entity_id;
    p.wait_passengers(mount1, |ids| ids == [player], "player mounted camel_husk")
        .await;
    p.client.captured_by.clear();
    p.send("player_input", |w| {
        w.u8(0x20);
    })
    .await;
    p.wait_passengers(mount1, |ids| ids.is_empty(), "player dismounted")
        .await;

    p.client.captured_by.clear();
    p.command(&format!(
        "data merge entity @e[tag={base}_pose,limit=1] {{LastPoseTick:0L}}"
    ))
    .await;
    p.wait_meta(mount2, 20, 2, |v| v == 0, "LastPoseTick 0 via data")
        .await;

    p.client.captured_by.clear();
    p.command(&format!("kill @e[tag={base}]")).await;
    let expected = [mount1, mount2, mount3, husk, parched];
    let remove = p.cb("remove_entities");
    let mut removed = std::collections::HashSet::new();
    p.wait("remove all tagged camel_husk entities", |id, r| {
        if id != remove {
            return None;
        }
        let count = r.var_int().ok()?;
        for _ in 0..count.max(0) {
            if let Ok(entity) = r.var_int() {
                removed.insert(entity);
            }
        }
        expected.iter().all(|id| removed.contains(id)).then_some(())
    })
    .await;
    println!(
        "camel_husk_probe: ok mounts={mount1},{mount2},{mount3} passengers=[{husk},{parched}] feed=12 saddle mount dismount pose=0 removed=5"
    );
}
