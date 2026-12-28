//! Команды счёта: состав, цвет и правила столкновений. Сама `/team` живёт в
//! `chunkwake-net`, здесь только данные — их читают цели мобов и бой.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Одна команда (`Team`).
#[derive(Clone, Debug)]
pub struct Team {
    pub name: String,
    pub display: Value,
    pub color: String,
    pub prefix: Value,
    pub suffix: Value,
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
    pub nametag: String,
    pub collision: String,
    pub death_message: String,
    pub members: BTreeSet<String>,
}

#[chunkwake_units::own_unit]
impl Team {
    pub fn new(name: &str, display: Value) -> Self {
        Self {
            name: name.to_owned(),
            display,
            // `PlayerTeam.color`: у новой команды цвета нет.
            color: "reset".into(),
            prefix: json!({"text": ""}),
            suffix: json!({"text": ""}),
            friendly_fire: true,
            see_friendly_invisibles: true,
            nametag: "always".into(),
            collision: "always".into(),
            death_message: "always".into(),
            members: BTreeSet::new(),
        }
    }

    /// Всё, кроме состава, что видит клиент.
    pub fn same_look(&self, other: &Self) -> bool {
        self.display == other.display
            && self.color == other.color
            && self.prefix == other.prefix
            && self.suffix == other.suffix
            && self.friendly_fire == other.friendly_fire
            && self.see_friendly_invisibles == other.see_friendly_invisibles
            && self.nametag == other.nametag
            && self.collision == other.collision
    }
}

/// Все команды мира, по имени.
#[derive(Clone, Default, Debug)]
pub struct Board {
    pub teams: BTreeMap<String, Team>,
}

#[chunkwake_units::own_unit]
impl Board {
    pub fn is_empty(&self) -> bool {
        self.teams.is_empty()
    }

    /// Команды для `data/chunkwake_scoreboard.json`.
    pub fn to_json(&self) -> Value {
        let teams: Vec<Value> = self
            .teams
            .values()
            .map(|team| {
                json!({
                    "name": team.name,
                    "display": team.display,
                    "color": team.color,
                    "prefix": team.prefix,
                    "suffix": team.suffix,
                    "friendly_fire": team.friendly_fire,
                    "see_friendly_invisibles": team.see_friendly_invisibles,
                    "nametag": team.nametag,
                    "collision": team.collision,
                    "death_message": team.death_message,
                    "members": team.members,
                })
            })
            .collect();
        Value::Array(teams)
    }

    /// Обратное чтение; битые записи пропускаются.
    pub fn from_json(value: Option<&Value>) -> Self {
        let mut board = Board::default();
        let Some(list) = value.and_then(Value::as_array) else {
            return board;
        };
        for entry in list {
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            let display = entry
                .get("display")
                .cloned()
                .unwrap_or_else(|| json!({"text": name}));
            let mut team = Team::new(name, display);
            team.color = entry
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or("reset")
                .to_owned();
            team.prefix = entry
                .get("prefix")
                .cloned()
                .unwrap_or_else(|| json!({"text": ""}));
            team.suffix = entry
                .get("suffix")
                .cloned()
                .unwrap_or_else(|| json!({"text": ""}));
            team.friendly_fire = entry
                .get("friendly_fire")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            team.see_friendly_invisibles = entry
                .get("see_friendly_invisibles")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            team.nametag = entry
                .get("nametag")
                .and_then(Value::as_str)
                .unwrap_or("always")
                .to_owned();
            team.collision = entry
                .get("collision")
                .and_then(Value::as_str)
                .unwrap_or("always")
                .to_owned();
            team.death_message = entry
                .get("death_message")
                .and_then(Value::as_str)
                .unwrap_or("always")
                .to_owned();
            if let Some(members) = entry.get("members").and_then(Value::as_array) {
                for member in members {
                    if let Some(member) = member.as_str() {
                        team.members.insert(member.to_owned());
                    }
                }
            }
            board.teams.insert(name.to_owned(), team);
        }
        board
    }

    pub fn of_member(&self, name: &str) -> Option<&Team> {
        self.teams.values().find(|team| team.members.contains(name))
    }

    /// Имя команды участника (`/spreadplayers` с `respectTeams`).
    /// `Avatar.doTeamsAllowDamage`: союзник без friendly fire не получает удар.
    pub fn can_harm(&self, attacker: &str, target: &str) -> bool {
        let Some(team) = self.of_member(attacker) else {
            return true;
        };
        if !team.members.contains(target) {
            return true;
        }
        team.friendly_fire
    }

    /// `EntitySelector.pushableBy`: можно ли этим двоим толкать друг друга.
    ///
    /// Нет команды — правило `always`. `never` с любой стороны запрещает толчок.
    /// `pushOwnTeam` не толкает союзников, `pushOtherTeams` не толкает чужих.
    /// Две команды с `pushOwnTeam` всё равно толкают чужих: так считает ваниль.
    pub fn can_push(&self, a: Option<&str>, b: Option<&str>) -> bool {
        let rule = |name: Option<&str>| {
            name.and_then(|n| self.of_member(n))
                .map(|team| team.collision.as_str())
                .unwrap_or("always")
        };
        let same = match (a, b) {
            (Some(a), Some(b)) => self.allied(a, b),
            _ => false,
        };
        let (rule_a, rule_b) = (rule(a), rule(b));
        if rule_a == "never" || rule_b == "never" {
            return false;
        }
        let own = rule_a == "pushOwnTeam" || rule_b == "pushOwnTeam";
        let other = rule_a == "pushOtherTeams" || rule_b == "pushOtherTeams";
        (!own || !same) && (!other || same)
    }

    /// `Team.Visibility` для чата смерти: решает правило команды погибшего.
    ///
    /// `always` — всем, `never` — никому, `hideForOtherTeams` — только своим,
    /// `hideForOwnTeam` — всем, кроме своих. Без команды видно всем.
    pub fn hears_death(&self, victim: &str, viewer: &str) -> bool {
        let visibility = self
            .of_member(victim)
            .map(|team| team.death_message.as_str())
            .unwrap_or("always");
        let same = self.allied(victim, viewer);
        match visibility {
            "never" => false,
            "hideForOtherTeams" => same,
            "hideForOwnTeam" => !same,
            _ => true,
        }
    }

    /// `Entity.isAlliedTo`: одна команда (разящий удар союзников не задевает).
    pub fn allied(&self, a: &str, b: &str) -> bool {
        match (self.of_member(a), self.of_member(b)) {
            (Some(x), Some(y)) => x.name == y.name,
            _ => false,
        }
    }

    pub fn team_of(&self, member: &str) -> Option<String> {
        self.of_member(member).map(|team| team.name.clone())
    }

    /// `PlayerTeam.formatNameForTeam`: префикс, имя и суффикс цветом команды.
    pub fn formatted_member(&self, member: &str) -> Option<Value> {
        let team = self.of_member(member)?;
        let mut name = json!({
            "text": "",
            "extra": [team.prefix.clone(), {"text": member}, team.suffix.clone()]
        });
        if team.color != "reset" {
            name["color"] = json!(team.color);
        }
        Some(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Team> {
        self.teams.values()
    }
}
