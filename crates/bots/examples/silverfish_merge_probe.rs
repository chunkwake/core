//! Чешуйница: `Silverfish.SilverfishMergeWithStoneGoal` — прячется в соседний
//! блок-хозяин, превращая его в заражённый вариант.
//!
//! `silverfish_merge_probe <addr> <packets.json>`
//!
//! Проверяет: `stone` → `infested_stone`; `deepslate[axis=x]` →
//! `infested_deepslate[axis=x]`; при `mobGriefing=false` слияния нет;
//! событие сущности 20 приходит раньше удаления сущности.
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use std::time::Duration;

const X: i32 = 3344;
const Z: i32 = 8;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_chat: i32,
    cb_player_chat: i32,
    cb_disguised_chat: i32,
    cb_entity_event: i32,
    cb_remove_entities: i32,
    silverfish_type: i32,
    silverfish_id: Option<i32>,
    event20: Option<usize>,
    removed: Option<usize>,
    captured_len: usize,
    chat: String,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            self.captured_len += 1;
            if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&component.to_string());
                    self.chat.push('\n');
                }
            } else if id == self.cb_player_chat || id == self.cb_disguised_chat {
                // Ванильный `/say` в 26.3 рассылает `player_chat`, а не
                // `system_chat`; маркер ищем в сыром теле.
                self.chat.push_str(&String::from_utf8_lossy(&body));
                self.chat.push('\n');
            } else if id == self.cb_entity_event {
                let mut r = Reader::new(&body);
                if let (Ok(entity), Ok(event)) = (r.i32(), r.u8())
                    && Some(entity) == self.silverfish_id
                    && event == 20
                {
                    self.event20.get_or_insert(self.captured_len);
                }
            } else if id == self.cb_remove_entities {
                let mut r = Reader::new(&body);
                if let Ok(count) = r.var_int() {
                    let mut ids = Vec::with_capacity(count as usize);
                    for _ in 0..count {
                        if let Ok(entity) = r.var_int() {
                            ids.push(entity);
                        }
                    }
                    if self.silverfish_id.is_some_and(|id| ids.contains(&id)) {
                        self.removed.get_or_insert(self.captured_len);
                    }
                }
            }
        }
    }

    fn observe(&mut self, ev: &Event) {
        if let Event::EntitySpawned {
            entity_id, kind, ..
        } = ev
            && *kind == self.silverfish_type
        {
            self.silverfish_id = Some(*entity_id);
            self.event20 = None;
            self.removed = None;
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let ev = match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(ev)) => ev,
                Ok(Err(_)) => break,
                Err(_) => break,
            };
            self.observe(&ev);
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(150).await;
    }

    async fn wait(&mut self, line: &str, marker: &str, secs: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            self.chat.clear();
            self.cmd(&format!("{line} run tellraw @s \"{marker}\""))
                .await;
            if self.chat.contains(marker) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            self.pump(200).await;
        }
    }
}

async fn pocket(p: &mut Probe, x: i32, z: i32, floor: &str) {
    p.cmd(&format!("setblock {x} 99 {z} {floor}")).await;
    p.cmd(&format!(
        "fill {} 100 {} {} 101 {} minecraft:glass",
        x - 1,
        z - 1,
        x + 1,
        z + 1
    ))
    .await;
    p.cmd(&format!("setblock {x} 100 {z} minecraft:air")).await;
    p.cmd(&format!("setblock {x} 101 {z} minecraft:air")).await;
}

async fn summon(p: &mut Probe, x: i32, z: i32) {
    p.silverfish_id = None;
    p.event20 = None;
    p.removed = None;
    p.cmd(&format!(
        "summon minecraft:silverfish {}.5 100 {}.5 {{PersistenceRequired:1b}}",
        x, z
    ))
    .await;
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(std::path::Path::new(&a[2])).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let silverfish_type =
        reg["minecraft:entity_type"]["entries"]["minecraft:silverfish"]["protocol_id"]
            .as_i64()
            .unwrap() as i32;
    let c = Client::connect(
        &a[1],
        "silverfish",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_chat: cb("system_chat"),
        cb_player_chat: cb("player_chat"),
        cb_disguised_chat: cb("disguised_chat"),
        cb_entity_event: cb("entity_event"),
        cb_remove_entities: cb("remove_entities"),
        silverfish_type,
        silverfish_id: None,
        event20: None,
        removed: None,
        captured_len: 0,
        chat: String::new(),
    };
    p.c.capture_also = vec![
        p.cb_chat,
        p.cb_player_chat,
        p.cb_disguised_chat,
        p.cb_entity_event,
        p.cb_remove_entities,
    ];
    p.pump(2000).await;

    let bx = X - 8;
    let cx = X + 8;
    for line in [
        "difficulty normal".to_string(),
        "gamemode survival".to_string(),
        "effect give @s minecraft:resistance 999 4 true".to_string(),
        "time set noon".to_string(),
        "gamerule doMobSpawning false".to_string(),
        "gamerule spawn_monsters false".to_string(),
        "gamerule spawn_mobs false".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 16,
            Z - 16,
            X + 20,
            Z + 16
        ),
        format!(
            "fill {} 100 {} {} 105 {} minecraft:air",
            X - 16,
            Z - 16,
            X + 20,
            Z + 16
        ),
        format!("tp @s {}.5 100 {}.5 90 0", X + 16, Z),
        "kill @e[type=!minecraft:player,distance=..96]".to_string(),
    ] {
        p.cmd(&line).await;
    }

    // 1. Камень: единственный блок-хозяин — пол из камня.
    pocket(&mut p, X, Z, "minecraft:stone").await;
    summon(&mut p, X, Z).await;
    assert!(
        p.wait(
            &format!("execute if block {X} 99 {Z} minecraft:infested_stone"),
            "stone_merged",
            30
        )
        .await,
        "чешуйница не спряталась в камень"
    );
    assert!(
        p.wait(
            "execute unless entity @e[type=minecraft:silverfish,distance=..48]",
            "stone_gone",
            5
        )
        .await,
        "чешуйница осталась после слияния"
    );
    let id = p.silverfish_id.expect("спавн чешуйницы не замечен");
    assert!(
        p.event20.is_some() && p.removed.is_some(),
        "нет события 20 или удаления сущности {id}"
    );
    assert!(
        p.event20 < p.removed,
        "событие 20 пришло после remove_entities"
    );
    println!("silverfish merged into stone, event20 before remove: ok");

    // 2. Глубинный сланец: сохраняется `axis`.
    pocket(&mut p, bx, Z, "minecraft:deepslate[axis=x]").await;
    summon(&mut p, bx, Z).await;
    assert!(
        p.wait(
            &format!("execute if block {bx} 99 {Z} minecraft:infested_deepslate[axis=x]"),
            "deepslate_merged",
            60
        )
        .await,
        "чешуйница не спряталась в deepslate[axis=x]"
    );
    assert!(
        p.wait(
            "execute unless entity @e[type=minecraft:silverfish,distance=..48]",
            "deepslate_gone",
            5
        )
        .await,
        "чешуйница осталась после слияния в deepslate"
    );
    println!("silverfish kept deepslate axis: ok");

    // 3. `mobGriefing=false`: слияния нет, пока правило выключено.
    p.cmd("gamerule mob_griefing false").await;
    pocket(&mut p, cx, Z, "minecraft:stone").await;
    summon(&mut p, cx, Z).await;
    p.pump(4000).await;
    assert!(
        p.wait(
            &format!("execute if block {cx} 99 {Z} minecraft:stone"),
            "griefing_kept_stone",
            2
        )
        .await,
        "блок изменился при mobGriefing=false"
    );
    assert!(
        p.wait(
            "execute if entity @e[type=minecraft:silverfish,distance=..48]",
            "griefing_kept_mob",
            2
        )
        .await,
        "чешуйница исчезла при mobGriefing=false"
    );
    p.cmd("gamerule mob_griefing true").await;
    assert!(
        p.wait(
            &format!("execute if block {cx} 99 {Z} minecraft:infested_stone"),
            "griefing_merged",
            30
        )
        .await,
        "чешуйница не спряталась после включения mobGriefing"
    );
    println!("mobGriefing respected: ok");

    println!("silverfish_merge_probe: ok");
    p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
}
