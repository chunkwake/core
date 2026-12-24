//! `/team`: состав, цвет, префикс и правила столкновений.
//!
//! Хранится рядом со счётом. `teammsg` шлёт текст только участникам команды
//! отправителя.

use super::Context;
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use crate::play::PlayPlan;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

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

impl Team {
    fn new(name: &str, display: Value) -> Self {
        Self {
            name: name.to_owned(),
            display,
            color: "white".into(),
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
}

/// Все команды мира, по имени.
#[derive(Clone, Default, Debug)]
pub struct Board {
    teams: BTreeMap<String, Team>,
}

impl Board {
    pub(crate) fn is_empty(&self) -> bool {
        self.teams.is_empty()
    }

    /// Команды для `data/chunkwake_scoreboard.json`.
    pub(crate) fn to_json(&self) -> Value {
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
    pub(crate) fn from_json(value: Option<&Value>) -> Self {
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
                .unwrap_or("white")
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

    fn of_member(&self, name: &str) -> Option<&Team> {
        self.teams.values().find(|team| team.members.contains(name))
    }

    /// Имя команды участника (`/spreadplayers` с `respectTeams`).
    /// `Avatar.doTeamsAllowDamage`: союзник без friendly fire не получает удар.
    pub(crate) fn can_harm(&self, attacker: &str, target: &str) -> bool {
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
    pub(crate) fn can_push(&self, a: Option<&str>, b: Option<&str>) -> bool {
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
    pub(crate) fn hears_death(&self, victim: &str, viewer: &str) -> bool {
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
    pub(crate) fn allied(&self, a: &str, b: &str) -> bool {
        match (self.of_member(a), self.of_member(b)) {
            (Some(x), Some(y)) => x.name == y.name,
            _ => false,
        }
    }

    pub(crate) fn team_of(&self, member: &str) -> Option<String> {
        self.of_member(member).map(|team| team.name.clone())
    }

    /// `PlayerTeam.formatNameForTeam`: префикс, имя и суффикс цветом команды.
    pub(crate) fn formatted_member(&self, member: &str) -> Option<Value> {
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

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Team> {
        self.teams.values()
    }
}

const COLORS: &[&str] = &[
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
    "reset",
];

const VISIBILITY: &[&str] = &["always", "never", "hideForOtherTeams", "hideForOwnTeam"];
const COLLISION: &[&str] = &["always", "never", "pushOtherTeams", "pushOwnTeam"];

fn team_color_id(color: &str) -> i32 {
    let name = color.strip_prefix("minecraft:").unwrap_or(color);
    if name == "reset" {
        return 21;
    }
    COLORS
        .iter()
        .position(|candidate| *candidate == name)
        .map_or(15, |index| index as i32)
}

impl PlayPlan {
    /// Снимок команд для тика толчков: лок не держится, пока толкаем сущности.
    pub(crate) fn team_board(&self) -> Board {
        self.teams.lock().unwrap().clone()
    }

    /// Кому уходит чат смерти (`ServerPlayer.die`): онлайн-игроки по правилу команды.
    pub fn death_message_audience(&self, victim: &str) -> Vec<Uuid> {
        let board = self.team_board();
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|player| board.hears_death(victim, &player.entry.name))
            .map(|player| player.entry.uuid)
            .collect()
    }

    /// Мост Bukkit `Team` → Rust: `teamapi <create|remove|set|join|leave> …`.
    pub(crate) fn team_api(&self, line: &str) -> String {
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        match cmd {
            "create" => {
                let (name, display) = rest.split_once(' ').unwrap_or((rest, ""));
                let value = serde_json::from_str(display).unwrap_or_else(|_| json!({"text": name}));
                let mut board = self.teams.lock().unwrap();
                if board.teams.contains_key(name) {
                    return "0".into();
                }
                let team = Team::new(name, value);
                board.teams.insert(name.to_owned(), team.clone());
                drop(board);
                self.team_broadcast(&team, 0, &[]);
                "1".into()
            }
            "remove" => {
                let mut board = self.teams.lock().unwrap();
                let Some(team) = board.teams.remove(rest) else {
                    return "0".into();
                };
                drop(board);
                self.team_broadcast(&team, 1, &[]);
                "1".into()
            }
            "set" => {
                let mut parts = rest.splitn(3, ' ');
                let (Some(name), Some(field), Some(value)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    return "0".into();
                };
                let mut board = self.teams.lock().unwrap();
                let Some(team) = board.teams.get_mut(name) else {
                    return "0".into();
                };
                match field {
                    "display" => {
                        if let Ok(v) = serde_json::from_str(value) {
                            team.display = v;
                        }
                    }
                    "prefix" => {
                        if let Ok(v) = serde_json::from_str(value) {
                            team.prefix = v;
                        }
                    }
                    "suffix" => {
                        if let Ok(v) = serde_json::from_str(value) {
                            team.suffix = v;
                        }
                    }
                    "color" => team.color = value.to_owned(),
                    "friendly_fire" => team.friendly_fire = value == "1",
                    "see_friendly_invisibles" => team.see_friendly_invisibles = value == "1",
                    "nametag" => team.nametag = value.to_owned(),
                    "collision" => team.collision = value.to_owned(),
                    "death_message" => team.death_message = value.to_owned(),
                    _ => return "0".into(),
                }
                let team = team.clone();
                drop(board);
                self.team_broadcast(&team, 2, &[]);
                "1".into()
            }
            "join" => {
                let Some((team_name, entry)) = rest.split_once(' ') else {
                    return "0".into();
                };
                let mut board = self.teams.lock().unwrap();
                let mut left = None;
                for team in board.teams.values_mut() {
                    if team.members.remove(entry) {
                        left = Some(team.clone());
                    }
                }
                let Some(team) = board.teams.get_mut(team_name) else {
                    return "0".into();
                };
                team.members.insert(entry.to_owned());
                let joined = team.clone();
                drop(board);
                if let Some(left) = left {
                    self.team_broadcast(&left, 4, &[entry.to_owned()]);
                }
                self.team_broadcast(&joined, 3, &[entry.to_owned()]);
                "1".into()
            }
            "leave" => {
                let entry = rest;
                let mut board = self.teams.lock().unwrap();
                let mut left = None;
                for team in board.teams.values_mut() {
                    if team.members.remove(entry) {
                        left = Some(team.clone());
                    }
                }
                drop(board);
                if let Some(team) = left {
                    self.team_broadcast(&team, 4, &[entry.to_owned()]);
                    "1".into()
                } else {
                    "0".into()
                }
            }
            "get" => {
                let board = self.teams.lock().unwrap();
                let Some(team) = board.teams.get(rest) else {
                    return String::new();
                };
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
                .to_string()
            }
            "list" => {
                let board = self.teams.lock().unwrap();
                board.teams.keys().cloned().collect::<Vec<_>>().join("\n")
            }
            _ => String::new(),
        }
    }

    fn team_broadcast(&self, team: &Team, mode: u8, players: &[String]) {
        let packet = self.team_packet(team, mode, players);
        self.hub.send(None, packet);
    }

    pub(crate) fn team_packet(&self, team: &Team, mode: u8, players: &[String]) -> Vec<u8> {
        let flags = u8::from(team.friendly_fire) | (u8::from(team.see_friendly_invisibles) << 1);
        let color = team_color_id(&team.color);
        chunkwake_protocol::play::set_player_team(
            self.ids.set_player_team,
            &team.name,
            mode,
            &team.display,
            flags,
            &team.nametag,
            &team.collision,
            color,
            &team.prefix,
            &team.suffix,
            players,
        )
    }

    /// Игроки онлайн из команды `name`. `None` — отправитель ни в одной команде.
    pub(crate) fn team_recipients(&self, name: &str) -> Option<Vec<Uuid>> {
        let members: Vec<String> = {
            let board = self.teams.lock().unwrap();
            board.of_member(name)?.members.iter().cloned().collect()
        };
        let players = self.hub.players.lock().unwrap();
        Some(
            members
                .iter()
                .filter_map(|member| {
                    players
                        .values()
                        .find(|player| player.entry.name == *member)
                        .map(|player| player.entry.uuid)
                })
                .collect(),
        )
    }

    /// `Player.canHarmPlayer`: союзник без friendly fire не получает удар.
    pub(crate) fn can_harm_player(&self, attacker: &str, target: &str) -> bool {
        self.teams.lock().unwrap().can_harm(attacker, target)
    }

    /// `Entity.isAlliedTo`: общая команда.
    pub(crate) fn allied(&self, a: &str, b: &str) -> bool {
        self.teams.lock().unwrap().allied(a, b)
    }
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, boolean, component_parser, score_holder, word};

    let team_arg = |exec: bool| {
        let parser = super::registry::team();
        if exec {
            Spec::arg_leaf("team", GAMEMASTERS, parser, team)
        } else {
            Spec::arg("team", GAMEMASTERS, parser, Vec::new())
        }
    };
    let vis = |names: &[&str]| {
        names
            .iter()
            .map(|name| Spec::leaf(name, GAMEMASTERS, team))
            .collect()
    };
    let component_option = |group: &str, arg: &str| {
        Spec::group(
            group,
            GAMEMASTERS,
            vec![Spec::arg_leaf(arg, GAMEMASTERS, component_parser(), team)],
        )
    };
    vec![
        Spec::group(
            "team",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "add",
                    GAMEMASTERS,
                    vec![
                        Spec::arg_leaf("team", GAMEMASTERS, word(), team).with_children(vec![
                            Spec::arg_leaf("displayName", GAMEMASTERS, component_parser(), team),
                        ]),
                    ],
                ),
                Spec::group("empty", GAMEMASTERS, vec![team_arg(true)]),
                Spec::group(
                    "join",
                    GAMEMASTERS,
                    vec![team_arg(true).with_children(vec![Spec::arg_leaf(
                        "members",
                        GAMEMASTERS,
                        score_holder(true),
                        team,
                    )])],
                ),
                Spec::group(
                    "leave",
                    GAMEMASTERS,
                    vec![Spec::arg_leaf(
                        "members",
                        GAMEMASTERS,
                        score_holder(true),
                        team,
                    )],
                ),
                Spec::exec("list", GAMEMASTERS, team, vec![team_arg(true)]),
                Spec::group(
                    "modify",
                    GAMEMASTERS,
                    vec![team_arg(false).with_children(vec![
                        Spec::group("collisionRule", GAMEMASTERS, vis(COLLISION)),
                        Spec::group(
                            "color",
                            GAMEMASTERS,
                            vec![
                                Spec::leaf("reset", GAMEMASTERS, team),
                                Spec::arg_leaf(
                                    "value",
                                    GAMEMASTERS,
                                    super::registry::team_color(),
                                    team,
                                ),
                            ],
                        ),
                        Spec::group("deathMessageVisibility", GAMEMASTERS, vis(VISIBILITY)),
                        component_option("displayName", "displayName"),
                        Spec::group(
                            "friendlyFire",
                            GAMEMASTERS,
                            vec![Spec::arg_leaf("allowed", GAMEMASTERS, boolean(), team)],
                        ),
                        Spec::group("nametagVisibility", GAMEMASTERS, vis(VISIBILITY)),
                        component_option("prefix", "prefix"),
                        Spec::group(
                            "seeFriendlyInvisibles",
                            GAMEMASTERS,
                            vec![Spec::arg_leaf("allowed", GAMEMASTERS, boolean(), team)],
                        ),
                        component_option("suffix", "suffix"),
                    ])],
                ),
                Spec::group("remove", GAMEMASTERS, vec![team_arg(true)]),
            ],
        )
        .with_handler(team),
    ]
}

fn team(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let sub = call.path.first().map(String::as_str).unwrap_or("");
    let mut input = call.t();
    match sub {
        "add" => add(ctx, &mut input),
        "remove" => remove(ctx, &mut input),
        "empty" => empty(ctx, &mut input),
        "join" => join(ctx, call, &mut input),
        "leave" => leave(ctx, call, &mut input),
        "list" => list(ctx, &mut input),
        "modify" => modify(ctx, &mut input),
        _ => usage("/team <add|remove|empty|join|leave|list|modify>"),
    }
}

fn add(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team add <team> [<displayName>]");
    };
    if !valid_name(name) {
        return Outcome::Feedback(translate(
            "commands.team.add.failed",
            vec![json!({"text": name})],
        ));
    }
    let display = input
        .rest()
        .trim()
        .is_empty()
        .then(|| json!({"text": name}))
        .or_else(|| component(input.greedy()));
    let Some(display) = display else {
        return Outcome::Feedback(translate("argument.component.invalid", Vec::new()));
    };
    let mut board = ctx.plan.teams.lock().unwrap();
    if board.teams.contains_key(name) {
        return Outcome::Feedback(translate(
            "commands.team.add.duplicate",
            vec![json!({"text": name})],
        ));
    }
    board
        .teams
        .insert(name.to_owned(), Team::new(name, display));
    Outcome::Feedback(translate(
        "commands.team.add.success",
        vec![json!({"text": name})],
    ))
}

fn remove(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team remove <team>");
    };
    if ctx.plan.teams.lock().unwrap().teams.remove(name).is_none() {
        return missing(name);
    }
    Outcome::Feedback(translate(
        "commands.team.remove.success",
        vec![json!({"text": name})],
    ))
}

fn empty(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team empty <team>");
    };
    let mut board = ctx.plan.teams.lock().unwrap();
    let Some(team) = board.teams.get_mut(name) else {
        return missing(name);
    };
    let count = team.members.len();
    team.members.clear();
    Outcome::Feedback(translate(
        "commands.team.empty.success",
        vec![Value::from(count as i32), json!({"text": name})],
    ))
}

fn join(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team join <team> [<members>]");
    };
    let Ok(members) = member_names(ctx, call, input.rest().trim()) else {
        return Outcome::Feedback(translate("argument.entity.notfound.entity", Vec::new()));
    };
    if members.is_empty() {
        return usage("/team join <team> [<members>]");
    }
    let mut board = ctx.plan.teams.lock().unwrap();
    if !board.teams.contains_key(name) {
        return missing(name);
    }
    for member in &members {
        for team in board.teams.values_mut() {
            team.members.remove(member);
        }
        if let Some(team) = board.teams.get_mut(name) {
            team.members.insert(member.clone());
        }
    }
    let key = if members.len() == 1 {
        "commands.team.join.success.single"
    } else {
        "commands.team.join.success.multiple"
    };
    Outcome::Feedback(translate(
        key,
        vec![json!({"text": members.join(", ")}), json!({"text": name})],
    ))
}

fn leave(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Ok(members) = member_names(ctx, call, input.rest().trim()) else {
        return Outcome::Feedback(translate("argument.entity.notfound.entity", Vec::new()));
    };
    if members.is_empty() {
        return usage("/team leave [<members>]");
    }
    let mut board = ctx.plan.teams.lock().unwrap();
    let mut left = Vec::new();
    for member in &members {
        let was = board
            .teams
            .values()
            .any(|team| team.members.contains(member));
        for team in board.teams.values_mut() {
            team.members.remove(member);
        }
        if was {
            left.push(member.clone());
        }
    }
    if left.is_empty() {
        return Outcome::Feedback(translate(
            "commands.team.leave.failed",
            vec![json!({"text": members.join(", ")})],
        ));
    }
    let key = if left.len() == 1 {
        "commands.team.leave.success.single"
    } else {
        "commands.team.leave.success.multiple"
    };
    Outcome::Feedback(translate(key, vec![json!({"text": left.join(", ")})]))
}

fn list(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let board = ctx.plan.teams.lock().unwrap();
    if let Some(name) = input.word() {
        let Some(team) = board.teams.get(name) else {
            return missing(name);
        };
        let names: Vec<&str> = team.members.iter().map(String::as_str).collect();
        return Outcome::Feedback(translate(
            "commands.team.list.members.success",
            vec![
                json!({"text": name}),
                Value::from(names.len() as i32),
                json!({"text": names.join(", ")}),
            ],
        ));
    }
    let names: Vec<&str> = board.teams.keys().map(String::as_str).collect();
    Outcome::Feedback(translate(
        "commands.team.list.teams.success",
        vec![
            Value::from(names.len() as i32),
            json!({"text": names.join(", ")}),
        ],
    ))
}

fn modify(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team modify <team> <option> <value>");
    };
    let Some(option) = input.word() else {
        return usage("/team modify <team> <option> <value>");
    };
    let value = input.greedy();
    let mut board = ctx.plan.teams.lock().unwrap();
    let Some(team) = board.teams.get_mut(name) else {
        return missing(name);
    };
    let label = json!({"text": name});
    match option {
        "color" => {
            let color = value.trim();
            if !COLORS.contains(&color) {
                return usage("/team modify <team> color <color>");
            }
            team.color = color.to_owned();
            Outcome::Feedback(translate(
                "commands.team.option.color.success",
                vec![label, json!({"text": color})],
            ))
        }
        "displayName" => {
            let Some(text) = component(value) else {
                return Outcome::Feedback(translate("argument.component.invalid", Vec::new()));
            };
            team.display = text;
            Outcome::Feedback(translate(
                "commands.team.option.displayName.success",
                vec![label],
            ))
        }
        "prefix" | "suffix" => {
            let Some(text) = component(value) else {
                return Outcome::Feedback(translate("argument.component.invalid", Vec::new()));
            };
            if option == "prefix" {
                team.prefix = text;
            } else {
                team.suffix = text;
            }
            Outcome::Feedback(translate(
                &format!("commands.team.option.{option}.success"),
                vec![label],
            ))
        }
        "friendlyFire" | "seeFriendlyInvisibles" => {
            let Some(flag) = parse_bool(value.trim()) else {
                return usage("/team modify <team> <option> <true|false>");
            };
            if option == "friendlyFire" {
                team.friendly_fire = flag;
            } else {
                team.see_friendly_invisibles = flag;
            }
            let key = if flag { "enabled" } else { "disabled" };
            Outcome::Feedback(translate(
                &format!("commands.team.option.{option}.{key}"),
                vec![label],
            ))
        }
        "nametagVisibility" | "deathMessageVisibility" => {
            let value = value.trim();
            if !VISIBILITY.contains(&value) {
                return usage(
                    "/team modify <team> <visibility> <always|never|hideForOtherTeams|hideForOwnTeam>",
                );
            }
            if option == "nametagVisibility" {
                team.nametag = value.to_owned();
            } else {
                team.death_message = value.to_owned();
            }
            Outcome::Feedback(translate(
                &format!("commands.team.option.{option}.success"),
                vec![label, json!({"text": value})],
            ))
        }
        "collisionRule" => {
            let value = value.trim();
            if !COLLISION.contains(&value) {
                return usage(
                    "/team modify <team> collisionRule <always|never|pushOtherTeams|pushOwnTeam>",
                );
            }
            team.collision = value.to_owned();
            Outcome::Feedback(translate(
                "commands.team.option.collisionRule.success",
                vec![label, json!({"text": value})],
            ))
        }
        _ => usage("/team modify <team> <option> <value>"),
    }
}

/// Селектор, список имён или сам отправитель, если аргумента нет.
fn member_names(ctx: &Context<'_>, call: &Call<'_>, token: &str) -> Result<Vec<String>, ()> {
    if token.is_empty() {
        return if call.source.uuid.is_some() {
            Ok(vec![call.source.name.clone()])
        } else {
            Ok(Vec::new())
        };
    }
    if token.starts_with('@') {
        return ctx
            .select(call.source, token, false)
            .map(|list| list.into_iter().map(|target| target.name).collect())
            .map_err(|_| ());
    }
    Ok(token.split_whitespace().map(str::to_owned).collect())
}

fn missing(name: &str) -> Outcome {
    Outcome::Feedback(translate("team.notFound", vec![json!({"text": name})]))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

fn parse_bool(token: &str) -> Option<bool> {
    match token {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn component(raw: &str) -> Option<Value> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('{') || raw.starts_with('[') || raw.starts_with('"') {
        return serde_json::from_str(raw).ok();
    }
    Some(json!({"text": raw}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(team: &str, friendly: bool, members: &[&str]) -> Board {
        let mut board = Board::default();
        let mut t = Team::new(team, json!({"text": team}));
        t.friendly_fire = friendly;
        t.members = members.iter().map(|m| (*m).to_owned()).collect();
        board.teams.insert(team.to_owned(), t);
        board
    }

    #[test]
    fn json_roundtrip_keeps_team_options_and_members() {
        let mut before = board("red", false, &["Alice", "Bob"]);
        let team = before.teams.get_mut("red").unwrap();
        team.color = "red".into();
        team.prefix = json!({"text": "[R] "});
        team.nametag = "hideForOtherTeams".into();
        team.collision = "pushOtherTeams".into();
        let back = Board::from_json(Some(&before.to_json()));
        let team = back.teams.get("red").unwrap();
        assert!(!team.friendly_fire);
        assert_eq!(team.color, "red");
        assert_eq!(team.prefix, json!({"text": "[R] "}));
        assert_eq!(team.nametag, "hideForOtherTeams");
        assert_eq!(team.collision, "pushOtherTeams");
        assert_eq!(team.members.len(), 2);
        assert!(team.members.contains("Alice"));
    }

    #[test]
    fn friendly_fire_blocks_only_teammates() {
        let board = board("red", false, &["alice", "bob"]);
        assert!(!board.can_harm("alice", "bob"));
        assert!(board.can_harm("alice", "carol"));
        assert!(board.can_harm("carol", "dave"));
        assert!(board.allied("alice", "bob"));
        assert!(!board.allied("alice", "carol"));
    }

    #[test]
    fn friendly_fire_allows_teammate_damage() {
        let board = board("red", true, &["alice", "bob"]);
        assert!(board.can_harm("alice", "bob"));
        assert!(board.allied("alice", "bob"));
    }

    fn rule(board: &mut Board, team: &str, collision: &str) {
        board.teams.get_mut(team).unwrap().collision = collision.into();
    }

    #[test]
    fn collision_rule_matches_vanilla_pushable_by() {
        let mut board = board("red", true, &["ada"]);
        board
            .teams
            .insert("blue".into(), Team::new("blue", json!({"text": "blue"})));
        board
            .teams
            .get_mut("blue")
            .unwrap()
            .members
            .insert("bea".into());

        assert!(board.can_push(Some("ada"), None));
        assert!(board.can_push(None, None));

        rule(&mut board, "red", "never");
        assert!(!board.can_push(Some("ada"), None));
        assert!(!board.can_push(Some("ada"), Some("bea")));

        rule(&mut board, "red", "pushOwnTeam");
        rule(&mut board, "blue", "always");
        assert!(!board.can_push(Some("ada"), Some("ada")));
        assert!(board.can_push(Some("ada"), Some("bea")));
        assert!(board.can_push(Some("ada"), None));

        rule(&mut board, "red", "pushOtherTeams");
        assert!(board.can_push(Some("ada"), Some("ada")));
        assert!(!board.can_push(Some("ada"), Some("bea")));
        assert!(!board.can_push(Some("ada"), None));

        rule(&mut board, "blue", "pushOwnTeam");
        rule(&mut board, "red", "pushOwnTeam");
        assert!(board.can_push(Some("ada"), Some("bea")));
        assert!(!board.can_push(Some("ada"), Some("ada")));
    }
}
