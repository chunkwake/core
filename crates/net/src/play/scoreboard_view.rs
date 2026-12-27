//! Табло и команды глазами клиента (`ServerScoreboard`, `CraftScoreboardManager`).
//!
//! Клиент знает только показанные цели: пока цели нет ни в одном слоте, пакеты
//! о ней не уходят. Повторное `set_objective` с режимом «создать» роняет клиент,
//! поэтому при смене табло уходит разница между прежним и новым состоянием.
use super::PlayPlan;
use super::commands::scoreboard::Scoreboard;
use super::commands::team::{Board, team_packet};
use chunkwake_protocol::play;
use std::collections::BTreeSet;
use uuid::Uuid;

/// Своё табло игрока (`Player.setScoreboard`): то, что уже видит его клиент.
#[derive(Clone, Debug, Default)]
pub(crate) struct BoardView {
    board: Scoreboard,
    teams: Board,
}

/// Id пакетов табло и команд.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BoardIds {
    pub objective: i32,
    pub score: i32,
    pub reset: i32,
    pub display: i32,
    pub team: i32,
}

/// `ServerScoreboard.getStartTrackingPackets`: цель, её слоты и все счета.
fn start_tracking(ids: BoardIds, board: &Scoreboard, name: &str, out: &mut Vec<Vec<u8>>) {
    let Some(objective) = board.objectives.get(name) else {
        return;
    };
    out.push(play::set_objective(
        ids.objective,
        name,
        0,
        &objective.display_name,
        objective.render_type,
        objective.number_format.as_ref(),
    ));
    for (slot, _) in board.display.iter().filter(|(_, shown)| *shown == name) {
        out.push(play::set_display_objective(ids.display, slot, name));
    }
    for (holder, value) in board.scores.get(name).into_iter().flatten() {
        out.push(board.value_packet(ids.score, holder, name, *value));
    }
}

/// Пакеты, после которых клиент с табло `old` видит `new`.
pub(crate) fn board_changes(ids: BoardIds, old: &Scoreboard, new: &Scoreboard) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let before: BTreeSet<&str> = old.tracked().collect();
    let after: BTreeSet<&str> = new.tracked().collect();
    for name in before.difference(&after) {
        out.push(play::set_objective(
            ids.objective,
            name,
            1,
            &serde_json::Value::Null,
            0,
            None,
        ));
    }
    for name in &after {
        if !before.contains(name) {
            start_tracking(ids, new, name, &mut out);
            continue;
        }
        let (was, now) = (&old.objectives[*name], &new.objectives[*name]);
        if was.display_name != now.display_name
            || was.render_type != now.render_type
            || was.number_format != now.number_format
        {
            out.push(play::set_objective(
                ids.objective,
                name,
                2,
                &now.display_name,
                now.render_type,
                now.number_format.as_ref(),
            ));
        }
        for (holder, value) in new.scores.get(*name).into_iter().flatten() {
            let key = (holder.clone(), (*name).to_owned());
            if old.get(holder, name) != Some(*value)
                || old.custom_names.get(&key) != new.custom_names.get(&key)
                || old.score_formats.get(&key) != new.score_formats.get(&key)
            {
                out.push(new.value_packet(ids.score, holder, name, *value));
            }
        }
        for holder in old.scores.get(*name).into_iter().flatten().map(|(h, _)| h) {
            if new.get(holder, name).is_none() {
                out.push(play::reset_score(ids.reset, holder, Some(name)));
            }
        }
        for (slot, _) in new.display.iter().filter(|(_, shown)| shown == name) {
            if old.display.get(slot).map(String::as_str) != Some(*name) {
                out.push(play::set_display_objective(ids.display, slot, name));
            }
        }
    }
    // Слот опустел, а цель осталась в другом слоте: убранная цель чистит слоты сама.
    for (slot, shown) in &old.display {
        if after.contains(shown.as_str()) && before.contains(shown.as_str()) {
            let empty = new
                .display
                .get(slot)
                .is_none_or(|now| !after.contains(now.as_str()));
            if empty {
                out.push(play::set_display_objective(ids.display, slot, ""));
            }
        }
    }
    out
}

/// То же для команд (`ClientboundSetPlayerTeamPacket`).
pub(crate) fn team_changes(id: i32, old: &Board, new: &Board) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (name, team) in &old.teams {
        if !new.teams.contains_key(name) {
            out.push(team_packet(id, team, 1, &[]));
        }
    }
    for (name, team) in &new.teams {
        let Some(was) = old.teams.get(name) else {
            let members: Vec<String> = team.members.iter().cloned().collect();
            out.push(team_packet(id, team, 0, &members));
            continue;
        };
        if !was.same_look(team) {
            out.push(team_packet(id, team, 2, &[]));
        }
    }
    // Состав — после создания: вход в новую команду сам убирает из прежней, а
    // выход из команды, где игрока уже нет, клиент считает ошибкой.
    for (name, team) in &new.teams {
        let Some(was) = old.teams.get(name) else {
            continue;
        };
        let gone: Vec<String> = was
            .members
            .iter()
            .filter(|m| new.of_member(m).is_none())
            .cloned()
            .collect();
        if !gone.is_empty() {
            out.push(team_packet(id, team, 4, &gone));
        }
        let come: Vec<String> = team.members.difference(&was.members).cloned().collect();
        if !come.is_empty() {
            out.push(team_packet(id, team, 3, &come));
        }
    }
    out
}

#[chunkwake_units::own_unit]
impl PlayPlan {
    fn board_ids(&self) -> BoardIds {
        BoardIds {
            objective: self.ids.set_objective,
            score: self.ids.set_score,
            reset: self.ids.reset_score,
            display: self.ids.set_display_objective,
            team: self.ids.set_player_team,
        }
    }

    fn view_changes(&self, old: &BoardView, new: &BoardView) -> Vec<Vec<u8>> {
        let ids = self.board_ids();
        let mut out = team_changes(ids.team, &old.teams, &new.teams);
        out.extend(board_changes(ids, &old.board, &new.board));
        out
    }

    fn main_view(&self) -> BoardView {
        BoardView {
            board: self.scoreboard.lock().unwrap().clone(),
            teams: self.teams.lock().unwrap().clone(),
        }
    }

    /// `PlayerList.updateEntireScoreboard`: команды и показанные цели при входе.
    pub(crate) fn join_board_packets(&self, uuid: Uuid) -> Vec<Vec<u8>> {
        self.forget_board(uuid);
        self.view_changes(&BoardView::default(), &self.main_view())
    }

    pub(crate) fn forget_board(&self, uuid: Uuid) {
        self.own_boards.lock().unwrap().remove(&uuid);
    }

    /// Табло плагина игроку; `None` — вернуть основное.
    pub(crate) fn show_board(&self, uuid: Uuid, own: Option<(Scoreboard, Board)>) {
        let mut views = self.own_boards.lock().unwrap();
        let next = own.map(|(board, teams)| BoardView { board, teams });
        let old = views.remove(&uuid);
        if old.is_none() && next.is_none() {
            return;
        }
        let old = old.unwrap_or_else(|| self.main_view());
        let packets = match next {
            Some(next) => {
                let packets = self.view_changes(&old, &next);
                views.insert(uuid, next);
                packets
            }
            None => self.view_changes(&old, &self.main_view()),
        };
        drop(views);
        for packet in packets {
            self.send_to(uuid, packet);
        }
    }

    /// Пакет основного табло всем, кроме тех, кому плагин показал своё.
    pub(crate) fn send_main_board(&self, packet: Vec<u8>) {
        let own: Vec<Uuid> = self.own_boards.lock().unwrap().keys().copied().collect();
        if own.is_empty() {
            self.hub.send(None, packet);
            return;
        }
        let players: Vec<Uuid> = self.hub.players.lock().unwrap().keys().copied().collect();
        for uuid in players {
            if !own.contains(&uuid) {
                self.send_to(uuid, packet.clone());
            }
        }
    }

    /// Что изменилось в командах основного табло с `before` — всем зрителям.
    pub(crate) fn send_team_changes(&self, before: &Board) {
        let packets = team_changes(
            self.ids.set_player_team,
            before,
            &self.teams.lock().unwrap(),
        );
        for packet in packets {
            self.send_main_board(packet);
        }
    }

    /// Правит слоты основного табло и рассылает разницу.
    pub(crate) fn edit_display(&self, edit: impl FnOnce(&mut Scoreboard)) {
        let packets = {
            let mut board = self.scoreboard.lock().unwrap();
            let old = board.clone();
            edit(&mut board);
            board_changes(self.board_ids(), &old, &board)
        };
        for packet in packets {
            self.send_main_board(packet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::commands::scoreboard::{Criterion, Objective};
    use serde_json::json;

    const IDS: BoardIds = BoardIds {
        objective: 1,
        score: 2,
        reset: 3,
        display: 4,
        team: 5,
    };

    fn board(objectives: &[&str], display: &[(&str, &str)]) -> Scoreboard {
        let mut out = Scoreboard::default();
        for name in objectives {
            out.add_objective(Objective {
                name: (*name).into(),
                display_name: json!({"text": name}),
                criterion: Criterion::Dummy,
                criteria: "dummy".into(),
                render_type: 0,
                number_format: None,
                display_auto_update: false,
            });
            out.set("a", name, Some(1));
        }
        for (slot, name) in display {
            out.display.insert((*slot).into(), (*name).into());
        }
        out
    }

    /// Вид пакета и, для цели, режим.
    fn kinds(packets: &[Vec<u8>]) -> Vec<(u8, u8)> {
        packets
            .iter()
            .map(|p| {
                let mode = match p[0] {
                    1 | 5 => p[2 + p[1] as usize],
                    _ => 0,
                };
                (p[0], mode)
            })
            .collect()
    }

    #[test]
    fn hidden_objective_is_not_sent() {
        let none = Scoreboard::default();
        assert!(board_changes(IDS, &none, &board(&["o"], &[])).is_empty());
        let shown = board(&["o"], &[("sidebar", "o")]);
        // Цель, слот, счёт — как `getStartTrackingPackets`.
        assert_eq!(
            kinds(&board_changes(IDS, &none, &shown)),
            [(1, 0), (4, 0), (2, 0)]
        );
        assert!(board_changes(IDS, &shown, &shown.clone()).is_empty());
        assert_eq!(kinds(&board_changes(IDS, &shown, &none)), [(1, 1)]);
    }

    #[test]
    fn switching_boards_sends_only_the_difference() {
        let old = board(&["o", "p"], &[("sidebar", "o"), ("list", "p")]);
        let mut new = old.clone();
        new.set("a", "o", Some(2));
        new.set("b", "o", Some(3));
        new.set("a", "p", None);
        assert_eq!(
            kinds(&board_changes(IDS, &old, &new)),
            [(2, 0), (2, 0), (3, 0)]
        );
        let mut look = old.clone();
        look.modify("o", Some(json!("x")), None);
        assert_eq!(kinds(&board_changes(IDS, &old, &look)), [(1, 2)]);
        // Цель ушла из одного слота, но осталась в другом.
        let both = board(&["o"], &[("sidebar", "o"), ("list", "o")]);
        let one = board(&["o"], &[("list", "o")]);
        assert_eq!(
            board_changes(IDS, &both, &one),
            [play::set_display_objective(4, "sidebar", "")]
        );
    }

    #[test]
    fn teams_differ_by_look_and_members() {
        let teams = |v: serde_json::Value| Board::from_json(Some(&v));
        let old = teams(json!([
            {"name": "a", "members": ["x", "y"]}, {"name": "b", "members": []}, {"name": "c"}
        ]));
        let new = teams(json!([
            {"name": "a", "members": ["y"]}, {"name": "b", "color": "red", "members": ["x", "z"]},
            {"name": "d", "members": ["q"]}
        ]));
        // Убрать c, обновить b, создать d, добавить в b; x ушёл в другую
        // команду, поэтому отдельного выхода из a нет.
        assert_eq!(
            kinds(&team_changes(5, &old, &new)),
            [(5, 1), (5, 2), (5, 0), (5, 3)]
        );
        let left = teams(json!([
            {"name": "a", "members": ["y"]}, {"name": "b", "members": []}, {"name": "c"}
        ]));
        assert_eq!(kinds(&team_changes(5, &old, &left)), [(5, 4)]);
    }
}
