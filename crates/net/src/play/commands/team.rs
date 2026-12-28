//! `/team`: состав, цвет, префикс и правила столкновений.
//!
//! Хранится рядом со счётом. `teammsg` шлёт текст только участникам команды
//! отправителя.

use super::Context;
use super::args::ArgError;
use super::dispatch::{Call, Outcome, failed, report, success, translate};
use super::entity::usage;
use super::text::{self, Holder};
use crate::play::PlayPlan;
pub use crate::team::{Board, Team};
use chunkwake_units::own_unit;
use serde_json::{Value, json};

use uuid::Uuid;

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

/// `TeamColor.id`; у команды без цвета (`reset`) его нет.
fn team_color_id(color: &str) -> Option<i32> {
    let name = color.strip_prefix("minecraft:").unwrap_or(color);
    if name == "reset" {
        return None;
    }
    index(COLORS, name)
}

fn index(names: &[&str], name: &str) -> Option<i32> {
    names.iter().position(|n| *n == name).map(|i| i as i32)
}

#[own_unit]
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
        self.send_main_board(team_packet(self.ids.set_player_team, team, mode, players));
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

/// `ClientboundSetPlayerTeamPacket`: `mode` 0 — создать, 1 — убрать, 2 — вид,
/// 3 — добавить игроков, 4 — убрать игроков.
pub(crate) fn team_packet(id: i32, team: &Team, mode: u8, players: &[String]) -> Vec<u8> {
    let flags = u8::from(team.friendly_fire) | (u8::from(team.see_friendly_invisibles) << 1);
    chunkwake_protocol::play::set_player_team(
        id,
        &team.name,
        mode,
        &team.display,
        &team.prefix,
        &team.suffix,
        index(VISIBILITY, &team.nametag).unwrap_or(0),
        index(COLLISION, &team.collision).unwrap_or(0),
        team_color_id(&team.color),
        flags,
        players,
    )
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
    if sub == "list" {
        return list(ctx, &mut input);
    }
    let before = ctx.plan.team_board();
    let outcome = match sub {
        "add" => add(ctx, call, &mut input),
        "remove" => remove(ctx, &mut input),
        "empty" => empty(ctx, &mut input),
        "join" => join(ctx, call, &mut input),
        "leave" => leave(ctx, call, &mut input),
        "modify" => modify(ctx, call, &mut input),
        _ => usage("/team <add|remove|empty|join|leave|list|modify>"),
    };
    ctx.plan.send_team_changes(&before);
    outcome
}

fn add(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team add <team> [<displayName>]");
    };
    if !valid_name(name) {
        // `StringArgumentType.word` обрывается на лишнем символе.
        return failed("command.unknown.argument", Vec::new());
    }
    let raw = input.rest().trim();
    let display = if raw.is_empty() {
        Some(json!({"text": name}))
    } else {
        text::parse(raw).map(|value| ctx.resolved(call, None, &value))
    };
    let Some(display) = display else {
        return Outcome::Feedback(translate("argument.component.invalid", Vec::new()));
    };
    let mut board = ctx.plan.teams.lock().unwrap();
    if board.teams.contains_key(name) {
        return failed("commands.team.add.duplicate", Vec::new());
    }
    let team = Team::new(name, display);
    let shown = text::team(&team);
    board.teams.insert(name.to_owned(), team);
    success(
        "commands.team.add.success",
        vec![shown],
        board.teams.len() as i32,
    )
}

fn remove(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team remove <team>");
    };
    let mut board = ctx.plan.teams.lock().unwrap();
    let Some(team) = board.teams.remove(name) else {
        return missing(name);
    };
    success(
        "commands.team.remove.success",
        vec![text::team(&team)],
        board.teams.len() as i32,
    )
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
    if count == 0 {
        return failed("commands.team.empty.unchanged", Vec::new());
    }
    team.members.clear();
    success(
        "commands.team.empty.success",
        vec![Value::from(count as i32), text::team(team)],
        count as i32,
    )
}

fn join(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team join <team> [<members>]");
    };
    let members = match members(ctx, call, input.rest().trim()) {
        Ok(members) => members,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    if members.is_empty() {
        return usage("/team join <team> [<members>]");
    }
    let mut board = ctx.plan.teams.lock().unwrap();
    let Some(shown) = board.teams.get(name).map(text::team) else {
        return missing(name);
    };
    for member in &members {
        for team in board.teams.values_mut() {
            team.members.remove(&member.name);
        }
        if let Some(team) = board.teams.get_mut(name) {
            team.members.insert(member.name.clone());
        }
    }
    drop(board);
    let count = members.len() as i32;
    let (many, who) = ctx.who_now(members);
    let key = format!("commands.team.join.success.{many}");
    success(&key, vec![who, shown], count)
}

fn leave(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let members = match members(ctx, call, input.rest().trim()) {
        Ok(members) => members,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    if members.is_empty() {
        return usage("/team leave [<members>]");
    }
    let mut board = ctx.plan.teams.lock().unwrap();
    for member in &members {
        for team in board.teams.values_mut() {
            team.members.remove(&member.name);
        }
    }
    drop(board);
    // `TeamCommand.leaveTeam`: успех и для тех, кто не был ни в какой команде.
    let count = members.len() as i32;
    let (many, who) = ctx.who_now(members);
    let key = format!("commands.team.leave.success.{many}");
    success(&key, vec![who], count)
}

fn list(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let board = ctx.plan.teams.lock().unwrap();
    if let Some(name) = input.word() {
        let Some(team) = board.teams.get(name) else {
            return missing(name);
        };
        let names: Vec<String> = team.members.iter().cloned().collect();
        let count = names.len() as i32;
        if names.is_empty() {
            return report(
                "commands.team.list.members.empty",
                vec![text::team(team)],
                0,
            );
        }
        return report(
            "commands.team.list.members.success",
            vec![
                text::team(team),
                Value::from(count),
                text::green_list(names),
            ],
            count,
        );
    }
    let names: Vec<Value> = board.teams.values().map(text::team).collect();
    let count = names.len() as i32;
    if names.is_empty() {
        return report("commands.team.list.teams.empty", Vec::new(), 0);
    }
    report(
        "commands.team.list.teams.success",
        vec![Value::from(count), text::list(names)],
        count,
    )
}

fn modify(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let Some(name) = input.word() else {
        return usage("/team modify <team> <option> <value>");
    };
    let Some(option) = input.word() else {
        return usage("/team modify <team> <option> <value>");
    };
    let value = input.rest().trim();
    let parsed = text::parse(value).map(|value| ctx.resolved(call, None, &value));
    let mut board = ctx.plan.teams.lock().unwrap();
    let Some(team) = board.teams.get_mut(name) else {
        return missing(name);
    };
    let label = text::team(team);
    let changed = |key: &str, with: Vec<Value>| success(key, with, 0);
    let same = |key: &str| failed(key, Vec::new());
    match option {
        "color" => {
            let color = value.trim();
            if !COLORS.contains(&color) {
                return usage("/team modify <team> color <color>");
            }
            if team.color == color {
                return same("commands.team.option.color.unchanged");
            }
            team.color = color.to_owned();
            let label = text::team(team);
            if color == "reset" {
                changed("commands.team.option.color.clear.success", vec![label])
            } else {
                changed(
                    "commands.team.option.color.success",
                    vec![label, json!({"text": color})],
                )
            }
        }
        "displayName" => {
            let Some(value) = parsed else {
                return failed("argument.component.invalid", Vec::new());
            };
            if team.display == value {
                return same("commands.team.option.name.unchanged");
            }
            team.display = value;
            let label = text::team(team);
            changed("commands.team.option.name.success", vec![label])
        }
        "prefix" | "suffix" => {
            let Some(value) = parsed else {
                return failed("argument.component.invalid", Vec::new());
            };
            let shown = value.clone();
            if option == "prefix" {
                team.prefix = value;
                report("commands.team.option.prefix.success", vec![shown], 1)
            } else {
                team.suffix = value;
                report("commands.team.option.suffix.success", vec![shown], 1)
            }
        }
        "friendlyFire" | "seeFriendlyInvisibles" => {
            let Some(flag) = parse_bool(value.trim()) else {
                return usage("/team modify <team> <option> <true|false>");
            };
            let current = if option == "friendlyFire" {
                &mut team.friendly_fire
            } else {
                &mut team.see_friendly_invisibles
            };
            // В переводах `friendlyfire` — строчными.
            let option = match option {
                "friendlyFire" => "friendlyfire",
                other => other,
            };
            if *current == flag {
                return same(&format!(
                    "commands.team.option.{option}.{}",
                    if flag {
                        "alreadyEnabled"
                    } else {
                        "alreadyDisabled"
                    }
                ));
            }
            *current = flag;
            let key = if flag { "enabled" } else { "disabled" };
            changed(&format!("commands.team.option.{option}.{key}"), vec![label])
        }
        "nametagVisibility" | "deathMessageVisibility" => {
            let value = value.trim();
            if !VISIBILITY.contains(&value) {
                return usage(
                    "/team modify <team> <visibility> <always|never|hideForOtherTeams|hideForOwnTeam>",
                );
            }
            let current = if option == "nametagVisibility" {
                &mut team.nametag
            } else {
                &mut team.death_message
            };
            if current.as_str() == value {
                return same(&format!("commands.team.option.{option}.unchanged"));
            }
            *current = value.to_owned();
            changed(
                &format!("commands.team.option.{option}.success"),
                vec![
                    label,
                    json!({"translate": format!("team.visibility.{value}")}),
                ],
            )
        }
        "collisionRule" => {
            let value = value.trim();
            if !COLLISION.contains(&value) {
                return usage(
                    "/team modify <team> collisionRule <always|never|pushOtherTeams|pushOwnTeam>",
                );
            }
            if team.collision == value {
                return same("commands.team.option.collisionRule.unchanged");
            }
            team.collision = value.to_owned();
            changed(
                "commands.team.option.collisionRule.success",
                vec![
                    label,
                    json!({"translate": format!("team.collision.{value}")}),
                ],
            )
        }
        _ => usage("/team modify <team> <option> <value>"),
    }
}

/// Селектор, список имён или сам отправитель, если аргумента нет.
fn members(ctx: &Context<'_>, call: &Call<'_>, tokens: &str) -> Result<Vec<Holder>, ArgError> {
    if tokens.is_empty() {
        // `getEntityOrException`: у консоли участника нет.
        let source = call.source;
        return match source.uuid {
            Some(_) => ctx.holders(source, &source.name),
            None => Ok(Vec::new()),
        };
    }
    let mut input = super::args::Input::new(tokens);
    let mut out = Vec::new();
    while let Some(token) = input.word() {
        out.extend(ctx.holders(call.source, token)?);
    }
    Ok(out)
}

fn missing(name: &str) -> Outcome {
    failed("team.notFound", vec![json!({"text": name})])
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
