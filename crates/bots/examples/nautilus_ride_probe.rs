//! `nautilus_ride_probe <addr> <packets.json>` — приручение, езда и метки 26.3.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, inventory};
use std::{path::Path, time::Duration};
use tokio::time::{Instant, timeout_at};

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

    async fn interact(&mut self, mount: i32) {
        self.send("interact", |w| {
            w.var_int(mount).var_int(0).u8(0).bool(false);
        })
        .await;
    }

    // Извлекаем только совпавший пакет. Метаданные могут прийти до события,
    // а эффект дыхания — до списка пассажиров.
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

    async fn hand(&mut self, item: Option<(&str, i32)>) {
        let set = self.cb("container_set_slot");
        let full = self.cb("container_set_content");
        self.client.captured_by.clear();
        self.command("clear @s").await;
        if let Some((name, _)) = item {
            let count = if name == "pufferfish" { 64 } else { 1 };
            self.command(&format!("give @s minecraft:{name} {count}"))
                .await;
        }
        // Входной снимок инвентаря может содержать предмет из прошлой сессии.
        // Выдачу подтверждает именно изменение слота, очистку — полный снимок.
        let expected = if item.is_some() { set } else { full };
        self.wait("hotbar slot 0", |id, r| {
            if id != expected || r.var_int().ok()? != inventory::PLAYER_WINDOW {
                return None;
            }
            r.var_int().ok()?;
            if id == full {
                if r.var_int().ok()? <= 36 {
                    return None;
                }
                for _ in 0..36 {
                    inventory::read_stack(r).ok()?;
                }
            } else if r.u16().ok()? != 36 {
                return None;
            }
            (inventory::read_stack(r).ok()?.map(|s| s.item) == item.map(|(_, id)| id)).then_some(())
        })
        .await;
        self.send("set_carried_item", |w| {
            w.u16(0);
        })
        .await;
    }

    async fn metadata(&mut self, mount: i32, index: i32, ty: i32, matches: impl Fn(u8) -> bool) {
        let meta = self.cb("set_entity_data");
        self.wait(&format!("metadata {index}"), |id, r| {
            if id != meta || r.var_int().ok()? != mount {
                return None;
            }
            loop {
                let key = r.u8().ok()?;
                if key == 0xff {
                    break;
                }
                let kind = r.var_int().ok()?;
                match kind {
                    0 | 8 => {
                        let value = r.u8().ok()?;
                        if i32::from(key) == index && kind == ty && matches(value) {
                            return Some(());
                        }
                    }
                    1 | 20 | 32 => {
                        r.var_int().ok()?;
                    }
                    3 => {
                        r.f32().ok()?;
                    }
                    _ => return None,
                }
            }
            None
        })
        .await;
    }

    async fn passengers(&mut self, mount: i32, riding: bool) {
        let packet = self.cb("set_passengers");
        let player = self.client.entity_id;
        self.wait("passengers", |id, r| {
            (id == packet
                && r.var_int().ok()? == mount
                && r.var_int().ok()? == i32::from(riding)
                && (!riding || r.var_int().ok()? == player))
                .then_some(())
        })
        .await;
    }

    async fn remove(&mut self, mount: i32, tag: &str) {
        let packet = self.cb("remove_entities");
        self.client.captured_by.clear();
        self.command(&format!(
            "kill @e[type=minecraft:zombie_nautilus,tag={tag}]"
        ))
        .await;
        self.wait("remove_entities", |id, r| {
            (id == packet && (0..r.var_int().ok()?).any(|_| r.var_int().ok() == Some(mount)))
                .then_some(())
        })
        .await;
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<_> = std::env::args().collect();
    let path = Path::new(&args[2]);
    let table = PacketTable::load(path).unwrap();
    let registry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.with_file_name("registries.json")).unwrap())
            .unwrap();
    let pid = |kind: &str, name: &str| {
        registry[format!("minecraft:{kind}")]["entries"][format!("minecraft:{name}")]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let client = Client::connect(
        &args[1],
        "rider",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe { client, table };
    p.client.capture_also = [
        "add_entity",
        "set_entity_data",
        "set_equipment",
        "set_passengers",
        "entity_event",
        "update_mob_effect",
        "container_set_slot",
        "container_set_content",
        "remove_entities",
    ]
    .map(|name| p.cb(name))
    .to_vec();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !matches!(
        timeout_at(deadline, p.client.next_event())
            .await
            .unwrap()
            .unwrap(),
        Event::Position(_)
    ) {}
    let player = p.client.entity_id;
    for line in [
        "gamemode creative",
        "difficulty normal",
        "time set midnight",
    ] {
        p.command(line).await;
    }
    p.hand(Some(("pufferfish", pid("item", "pufferfish"))))
        .await;
    let add = p.cb("add_entity");
    let event = p.cb("entity_event");
    let mut attempts = 0;
    let (mount, tag) = 'summon: loop {
        assert!(attempts < 64, "did not see both taming events");
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            ^ (u128::from(std::process::id()) << 64);
        let tag = format!("nautilus_ride_{nonce:x}");
        let uuid = nonce.to_be_bytes();
        let words = uuid
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| i32::from_be_bytes(*word).to_string())
            .collect::<Vec<_>>()
            .join(",");
        p.command(&format!("summon minecraft:zombie_nautilus ~2 ~ ~ {{UUID:[I;{words}],NoAI:1b,NoGravity:1b,Tags:[\"{tag}\"]}}")).await;
        let target = p
            .wait("summon", |id, r| {
                if id != add {
                    return None;
                }
                let entity = r.var_int().ok()?;
                (r.bytes(16).ok()? == uuid
                    && r.var_int().ok()? == pid("entity_type", "zombie_nautilus"))
                .then_some(entity)
            })
            .await;
        let mut failed = false;
        loop {
            if attempts == 64 {
                p.remove(target, &tag).await;
                panic!("did not see both taming events");
            }
            attempts += 1;
            p.client.captured_by.clear();
            p.interact(target).await;
            let result = p
                .wait("tame", |id, r| {
                    if id != event || r.i32().ok()? != target {
                        return None;
                    }
                    let code = r.u8().ok()?;
                    matches!(code, 6 | 7).then_some(code)
                })
                .await;
            if result == 6 {
                failed = true;
                continue;
            }
            p.metadata(target, 18, 0, |flags| flags & 0x04 != 0).await;
            if failed {
                break 'summon (target, tag);
            }
            p.remove(target, &tag).await;
            continue 'summon;
        }
    };
    for (name, slot) in [("saddle", 7), ("diamond_nautilus_armor", 6)] {
        let item = pid("item", name);
        p.hand(Some((name, item))).await;
        p.client.captured_by.clear();
        p.interact(mount).await;
        let gear = p.cb("set_equipment");
        p.wait(name, |id, r| {
            if id != gear || r.var_int().ok()? != mount {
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
    p.hand(None).await;
    p.client.captured_by.clear();
    p.interact(mount).await;
    p.passengers(mount, true).await;
    let effect = p.cb("update_mob_effect");
    p.wait("breath", |id, r| {
        (id == effect
            && r.var_int().ok()? == player
            && r.var_int().ok()? == pid("mob_effect", "breath_of_the_nautilus"))
        .then_some(())
    })
    .await;
    p.client.captured_by.clear();
    p.send("player_command", |w| {
        w.var_int(player).var_int(3).var_int(90);
    })
    .await;
    p.metadata(mount, 20, 8, |v| v == 1).await;
    // В буфере могли остаться false, полученные до начала рывка.
    p.client.captured_by.clear();
    p.metadata(mount, 20, 8, |v| v == 0).await;
    p.client.captured_by.clear();
    p.send("player_input", |w| {
        w.u8(0x20);
    })
    .await;
    p.passengers(mount, false).await;
    p.command(&format!("tag @e[tag={tag}] add {tag}_tamed"))
        .await;
    p.command(&format!(
        "data modify entity @e[tag={tag}_tamed,limit=1] Tags append value \"{tag}_done\""
    ))
    .await;
    p.remove(mount, &format!("{tag}_done")).await;
    println!(
        "zombie_nautilus={mount} attempts={attempts} tame=6,7 saddle armor passengers breath dash=on,off dismount tag data removed"
    );
}
