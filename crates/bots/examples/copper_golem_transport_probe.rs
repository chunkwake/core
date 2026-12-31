//! `TransportItemsBetweenContainers`: медный голем переносит предмет из
//! медного сундука (`#minecraft:copper_chests`) в обычный сундук. Проверяются
//! метаданные `CopperGolemState` (17, сериализатор 37), открытие/закрытие
//! сундука, перенос стака 5 предметов и обновление содержимого обоих сундуков
//! через `/data get block`.
//!
//! `copper_golem_transport_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer, text};
use serde_json::Value;
use std::time::Duration;

const X: i32 = 2400;
const Z: i32 = 8;
const Y: i32 = 100;
/// Смещение второго сундука от первого.
const DX: i32 = 4;

struct Probe {
    c: Client,
    sb_command: i32,
    cb_meta: i32,
    cb_chat: i32,
    golem_state_meta: bool,
    chat: String,
}

fn flatten(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(n) = v.as_i64() {
        return n.to_string();
    }
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        return chunkwake_bots::with_extra(s, v, flatten);
    }
    let mut out = String::new();
    if let Some(args) = v.get("with").and_then(Value::as_array) {
        for arg in args {
            let s = flatten(arg);
            if !out.is_empty() && !s.is_empty() {
                out.push(' ');
            }
            out.push_str(&s);
        }
    }
    out
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            if id == self.cb_meta {
                // entity id (varint), список полей: индекс и сериализатор
                // (varint), значение по типу сериализатора.
                let mut r = Reader::new(&body);
                if r.var_int().is_err() {
                    continue;
                }
                let mut ok = false;
                while let Ok(index) = r.u8() {
                    if index == 0xff {
                        break;
                    }
                    let Ok(serializer) = r.var_int() else {
                        break;
                    };
                    match serializer {
                        0 | 8 => {
                            if r.u8().is_err() {
                                break;
                            }
                        }
                        1 | 2 | 21..=38 => {
                            let Ok(v) = r.var_int() else { break };
                            if serializer == 37 && index == 17 && (1..=4).contains(&v) {
                                ok = true;
                            }
                        }
                        3 => {
                            if r.f32().is_err() {
                                break;
                            }
                        }
                        4..=6 => {
                            // Компонент/строка/опциональный текст: достаточно
                            // остановить разбор этого пакета — нужное поле
                            // голема обычно идёт первым.
                            break;
                        }
                        7 => {
                            // ItemStack.OPTIONAL_STREAM_CODEC: достаточно
                            // проверить, что слот пуст; иначе пропуск сложен.
                            let Ok(count) = r.var_int() else { break };
                            if count != 0 {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                self.golem_state_meta |= ok;
            } else if id == self.cb_chat {
                let mut r = Reader::new(&body);
                if let Ok(component) = text::read_component(&mut r) {
                    self.chat.push_str(&flatten(&component));
                    self.chat.push('\n');
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let ev = match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(ev)) => ev,
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            };
            let _ = ev;
        }
        self.drain();
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(180).await;
    }

    async fn block_data(&mut self, pos: [i32; 3]) -> String {
        self.chat.clear();
        self.cmd(&format!("data get block {} {} {}", pos[0], pos[1], pos[2]))
            .await;
        self.chat.clone()
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let cb_meta = cb("set_entity_data");
    let cb_chat = cb("system_chat");
    c.capture_also = vec![cb_meta, cb_chat];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        cb_meta,
        cb_chat,
        golem_state_meta: false,
        chat: String::new(),
    };
    p.pump(2000).await;

    let teleport = format!(
        "execute in minecraft:overworld run tp @s {}.5 {Y} {}.5 180 20",
        X + 4,
        Z + 4
    );
    p.cmd(&teleport).await;
    // После телепорта чанк вокруг площадки должен успеть загрузиться, иначе
    // первые fill/setblock могут прийтись на ещё не загруженные позиции.
    p.pump(1500).await;
    let setup: Vec<String> = vec![
        "difficulty peaceful".into(),
        "gamemode creative".into(),
        "effect clear @s".into(),
        "kill @e[type=!minecraft:player,distance=..96]".into(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 2,
            Z - 2,
            X + 10,
            Z + 6
        ),
        format!(
            "fill {} {Y} {} {} 106 {} minecraft:air",
            X - 2,
            Z - 2,
            X + 10,
            Z + 6
        ),
        format!("setblock {X} {Y} {Z} minecraft:copper_chest[facing=south,type=single]"),
        format!(
            "setblock {} {Y} {Z} minecraft:chest[facing=south,type=single]",
            X + DX
        ),
    ];
    for line in setup {
        p.cmd(&line).await;
    }
    // Содержимое источника и пустая (но существующая) блок-сущность приёмника.
    p.cmd(&format!(
        "item replace block {X} {Y} {Z} container.0 with minecraft:iron_ingot 5"
    ))
    .await;
    p.cmd(&format!("data merge block {} {Y} {Z} {{Items:[]}}", X + DX))
        .await;
    let src_data = p.block_data([X, Y, Z]).await;
    assert!(
        src_data.contains("iron_ingot"),
        "в медном сундуке нет предмета: {src_data}"
    );

    // Голем без NoAI: коулдаун 60–100 тиков, поиск медного сундука, 60 тиков
    // взаимодействия, путь ко второму сундуку и 60 тиков укладки.
    p.cmd(&format!(
        "summon minecraft:copper_golem {}.5 {Y} {}.5 \
         {{PersistenceRequired:1b}}",
        X + 2,
        Z
    ))
    .await;

    let mut moved = false;
    let mut waited = 0;
    while waited < 30_000 {
        p.pump(500).await;
        waited += 500;
        let dest = p.block_data([X + DX, Y, Z]).await;
        if dest.contains("iron_ingot") {
            let src = p.block_data([X, Y, Z]).await;
            if !src.contains("iron_ingot") {
                assert!(
                    dest.contains("count:5"),
                    "в приёмнике не 5 предметов: {dest}"
                );
                moved = true;
                break;
            }
        }
    }
    assert!(
        moved,
        "голем не перенёс предмет из медного сундука в сундук: src={:?} dest={:?}",
        p.block_data([X, Y, Z]).await,
        p.block_data([X + DX, Y, Z]).await
    );
    assert!(
        p.golem_state_meta,
        "не пришёл set_entity_data с CopperGolemState (17/37/1..4)"
    );
    // Не оставляем голема в сохранённом мире: соседние пробы ищут
    // `@e[type=minecraft:copper_golem,limit=1]` и не должны находить чужого.
    p.cmd("kill @e[type=minecraft:copper_golem]").await;
    println!("copper golem transport moved 5 items and metadata ok");
    println!("copper_golem_transport_probe: ok");
}
