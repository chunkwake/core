//! Табло глазами клиента: основное при входе и своё из `Player.setScoreboard`.
//!
//! Клиент роняет соединение, если создать уже известную цель, и не знает целей,
//! которых нет ни в одном слоте; бот ведёт тот же учёт и сверяет, что приходит.
//! Нужен плагин event-probe, боты `probe` и `probe2` — операторы.
//! Запуск: `scoreboard_probe <addr> <packets.json>`.

use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const NAMES: [&str; 5] = [
    "set_objective",
    "set_score",
    "reset_score",
    "set_display_objective",
    "set_player_team",
];

struct Viewer {
    c: Client,
    chat_command: i32,
    by_id: BTreeMap<i32, &'static str>,
    objectives: BTreeSet<String>,
    teams: BTreeSet<String>,
}

impl Viewer {
    async fn connect(addr: &str, name: &str, table: &PacketTable) -> Self {
        let mut c = Client::connect(
            addr,
            name,
            Ids::load(table).unwrap(),
            chunkwake_protocol::PROTOCOL_VERSION,
            chunkwake_protocol::MC_VERSION,
        )
        .await
        .unwrap();
        let by_id: BTreeMap<i32, &str> = NAMES
            .into_iter()
            .map(|n| (table.id(State::Play, Direction::Clientbound, n).unwrap(), n))
            .collect();
        c.capture_also = by_id.keys().copied().collect();
        while !matches!(c.next_event().await.unwrap(), Event::Position(_)) {}
        Self {
            c,
            chat_command: table
                .id(State::Play, Direction::Serverbound, "chat_command")
                .unwrap(),
            by_id,
            objectives: BTreeSet::new(),
            teams: BTreeSet::new(),
        }
    }

    async fn cmd(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.chat_command).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    /// Что пришло за `ms`: «вид», а для цели и команды — «вид:режим».
    async fn take(&mut self, ms: u64) -> Vec<String> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(ev) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            ev.unwrap();
        }
        let mut out = Vec::new();
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let Some(&kind) = self.by_id.get(&id) else {
                continue;
            };
            let mut r = Reader::new(&body);
            match kind {
                "set_objective" | "set_player_team" => {
                    let name = r.string(64).unwrap().to_owned();
                    let mode = r.u8().unwrap();
                    let known = if kind == "set_objective" {
                        &mut self.objectives
                    } else {
                        &mut self.teams
                    };
                    let fine = match mode {
                        0 => known.insert(name.clone()),
                        1 => known.remove(&name),
                        _ => known.contains(&name),
                    };
                    assert!(fine, "{kind} {name} режим {mode}: клиент бы отключился");
                    out.push(format!("{kind}:{mode}"));
                }
                "set_score" => {
                    r.string(64).unwrap();
                    let objective = r.string(64).unwrap();
                    assert!(self.objectives.contains(objective), "счёт без цели");
                    out.push(kind.into());
                }
                _ => out.push(kind.into()),
            }
        }
        out.sort();
        out
    }

    async fn step(&mut self, step: &str, want: &[&str]) {
        self.cmd(&format!("eventprobe board {step}")).await;
        let got = self.take(800).await;
        assert_eq!(got, want, "шаг {step}");
        println!("board {step}: ok");
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let mut first = Viewer::connect(&a[1], "probe", &table).await;
    first.take(1500).await;
    for line in [
        "scoreboard objectives add shown dummy",
        "scoreboard objectives add hidden dummy",
        "scoreboard players set x hidden 3",
        "team add red",
        "team join red x",
    ] {
        first.cmd(line).await;
    }
    // Скрытые цели клиенту не нужны (`ServerScoreboard.trackedObjectives`).
    assert_eq!(
        first.take(800).await,
        ["set_player_team:0", "set_player_team:3"]
    );
    first
        .cmd("scoreboard objectives setdisplay sidebar shown")
        .await;
    first.cmd("scoreboard players set x shown 7").await;
    let shown = ["set_display_objective", "set_objective:0", "set_score"];
    assert_eq!(first.take(800).await, shown);
    println!("main board: ok");

    let mut second = Viewer::connect(&a[1], "probe2", &table).await;
    let got = second.take(1500).await;
    assert_eq!(
        got,
        [
            "set_display_objective",
            "set_objective:0",
            "set_player_team:0",
            "set_score"
        ],
        "вошедший не увидел табло"
    );
    println!("join: ok");

    second
        .step(
            "new",
            &[
                "set_display_objective",
                "set_objective:0",
                "set_objective:1",
                "set_player_team:0",
                "set_player_team:1",
                "set_score",
                "set_score",
            ],
        )
        .await;
    second
        .step("edit", &["set_player_team:2", "set_score"])
        .await;
    second.step("again", &[]).await;
    second.step("hidden", &[]).await;
    second
        .step("reset", &["reset_score", "set_player_team:4"])
        .await;
    // Основное табло меняется, а у игрока со своим — нет.
    first.take(200).await;
    first.cmd("scoreboard players set x shown 8").await;
    assert_eq!(first.take(600).await, ["set_score"]);
    assert!(second.take(300).await.is_empty(), "чужое табло");
    second
        .step(
            "main",
            &[
                "set_display_objective",
                "set_objective:0",
                "set_objective:1",
                "set_player_team:0",
                "set_player_team:1",
                "set_score",
            ],
        )
        .await;
    println!("scoreboard: ok");
}
