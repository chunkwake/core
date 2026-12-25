//! `/waypoint`: цвет и стиль уже существующей путевой точки.
//!
//! Точка есть у игрока (как у `WaypointTransmitter` ванили). Моб и предмет
//! её не имеют, и команда точку не создаёт. Клиенту уходит пакет `waypoint`.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, Source, translate};
use super::entity::usage;
use super::selector::{Kind, Target};
use crate::play::PlayPlan;
use chunkwake_units::own_unit;
use serde_json::{Value, json};
use uuid::Uuid;

/// Иконка точки. `sent` — клиентам уже ушёл `TRACK`, дальше шлём `UPDATE`.
/// `block` — последняя клетка, которая ушла в пакете.
#[derive(Clone, Debug)]
pub struct WaypointIcon {
    pub color: Option<i32>,
    pub style: String,
    pub sent: bool,
    pub block: Option<[i32; 3]>,
}

impl Default for WaypointIcon {
    fn default() -> Self {
        Self {
            color: None,
            style: DEFAULT_STYLE.into(),
            sent: false,
            block: None,
        }
    }
}

const DEFAULT_STYLE: &str = "minecraft:default";

const TEAM_COLORS: &[(&str, i32)] = &[
    ("black", 0x000000),
    ("dark_blue", 0x0000AA),
    ("dark_green", 0x00AA00),
    ("dark_aqua", 0x00AAAA),
    ("dark_red", 0xAA0000),
    ("dark_purple", 0xAA00AA),
    ("gold", 0xFFAA00),
    ("gray", 0xAAAAAA),
    ("dark_gray", 0x555555),
    ("blue", 0x5555FF),
    ("green", 0x55FF55),
    ("aqua", 0x55FFFF),
    ("red", 0xFF5555),
    ("light_purple", 0xFF55FF),
    ("yellow", 0xFFFF55),
    ("white", 0xFFFFFF),
];

#[own_unit]
impl PlayPlan {
    /// Точки, которые видит игрок, только что вошедший в мир.
    ///
    /// Каждый другой игрок того же измерения — `TRACK`. Себя клиент не получает.
    pub(crate) fn waypoint_join_packets(&self, viewer: Uuid) -> Vec<Vec<u8>> {
        self.locator_for(viewer)
    }

    /// Те же пакеты, что уйдут вошедшему: чужие игроки своего измерения.
    pub fn locator_for(&self, viewer: Uuid) -> Vec<Vec<u8>> {
        if !self.vars.flag("locator_bar") {
            return Vec::new();
        }
        let players = self.locator_players();
        let Some(dim) = players
            .iter()
            .find(|(id, _, _)| *id == viewer)
            .map(|(_, dim, _)| *dim)
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (uuid, player_dim, pos) in players {
            if uuid == viewer || player_dim != dim {
                continue;
            }
            let icon = self.remember_locator(uuid, pos, true);
            out.push(self.store_locator(0, uuid, &icon, pos));
        }
        out
    }

    /// Снимает пакеты шкалы, ушедшие остальным игрокам.
    pub fn take_locator_packets(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.locator_packets.lock().unwrap())
    }

    /// Новый игрок: остальным в его измерении уходит `TRACK`.
    pub(crate) fn announce_locator(&self, uuid: Uuid) {
        if !self.vars.flag("locator_bar") {
            return;
        }
        let Some((dim, pos)) = self.locator_place(uuid) else {
            return;
        };
        let icon = self.remember_locator(uuid, pos, true);
        self.emit_locator(dim, uuid, 0, uuid, &icon, pos);
    }

    /// Выход или смена измерения: `UNTRACK` в прежнем мире.
    pub(crate) fn silence_locator(&self, uuid: Uuid, dim: crate::play::Dimension) {
        let icon = {
            let mut map = self.waypoints.lock().unwrap();
            let Some(icon) = map.get_mut(&uuid) else {
                return;
            };
            if !icon.sent {
                return;
            }
            icon.sent = false;
            icon.clone()
        };
        let pos = icon.block.unwrap_or([0, 0, 0]);
        self.emit_locator(dim, uuid, 1, uuid, &icon, pos);
    }

    /// Смена клетки: `UPDATE`, если точка уже была на шкале, иначе `TRACK`.
    pub(crate) fn move_locator(&self, uuid: Uuid) {
        if !self.vars.flag("locator_bar") {
            return;
        }
        let Some((dim, pos)) = self.locator_place(uuid) else {
            return;
        };
        let current = self
            .waypoints
            .lock()
            .unwrap()
            .get(&uuid)
            .cloned()
            .unwrap_or_default();
        if current.sent && current.block == Some(pos) {
            return;
        }
        let operation = i32::from(current.sent) * 2;
        let icon = self.remember_locator(uuid, pos, true);
        self.emit_locator(dim, uuid, operation, uuid, &icon, pos);
    }

    fn locator_players(&self) -> Vec<(Uuid, crate::play::Dimension, [i32; 3])> {
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .map(|player| (player.entry.uuid, player.dimension, block_of(player.pos)))
            .collect()
    }

    fn locator_place(&self, uuid: Uuid) -> Option<(crate::play::Dimension, [i32; 3])> {
        let players = self.hub.players.lock().unwrap();
        let player = players.get(&uuid)?;
        Some((player.dimension, block_of(player.pos)))
    }

    fn remember_locator(&self, uuid: Uuid, pos: [i32; 3], sent: bool) -> WaypointIcon {
        let mut map = self.waypoints.lock().unwrap();
        let icon = map.entry(uuid).or_default();
        icon.block = Some(pos);
        icon.sent = sent;
        icon.clone()
    }

    fn store_locator(
        &self,
        operation: i32,
        uuid: Uuid,
        icon: &WaypointIcon,
        pos: [i32; 3],
    ) -> Vec<u8> {
        let packet = waypoint_packet(self.ids.waypoint, operation, uuid, icon, pos);
        let mut log = self.locator_packets.lock().unwrap();
        if log.len() >= 64 {
            log.remove(0);
        }
        log.push(packet.clone());
        packet
    }

    fn emit_locator(
        &self,
        dim: crate::play::Dimension,
        skip: Uuid,
        operation: i32,
        uuid: Uuid,
        icon: &WaypointIcon,
        pos: [i32; 3],
    ) {
        let packet = self.store_locator(operation, uuid, icon, pos);
        self.hub.send_dim_except(dim, Some(skip), packet);
    }

    fn paint(&self, uuid: Uuid, edit: impl FnOnce(&mut WaypointIcon)) {
        let enabled = self.vars.flag("locator_bar");
        let Some((dim, pos)) = self.locator_place(uuid) else {
            return;
        };
        let (icon, operation) = {
            let mut map = self.waypoints.lock().unwrap();
            let icon = map.entry(uuid).or_default();
            edit(icon);
            icon.block = Some(pos);
            if !enabled {
                let was_sent = icon.sent;
                icon.sent = false;
                if !was_sent {
                    return;
                }
                (icon.clone(), 1)
            } else {
                let operation = if icon.sent { 2 } else { 0 };
                icon.sent = true;
                (icon.clone(), operation)
            }
        };
        self.emit_locator(dim, uuid, operation, uuid, &icon, pos);
    }

    /// `Entity.get/setWaypointColor|Style`: `color <rgb|->` или `style <id|->`;
    /// ответ — цвет (или `-`) и стиль.
    pub(crate) fn plugin_waypoint(&self, uuid: Uuid, arg: &str) -> String {
        let edit = arg.split_once(' ').map(|(what, value)| {
            let value = (value != "-").then(|| value.to_owned());
            (what == "color", value)
        });
        if let Some((color, value)) = edit {
            let change = |icon: &mut WaypointIcon| {
                if color {
                    icon.color = value.as_deref().and_then(|v| v.parse().ok());
                } else {
                    icon.style = value.clone().unwrap_or_else(|| DEFAULT_STYLE.into());
                }
            };
            if self.locator_place(uuid).is_some() {
                self.paint(uuid, change);
            } else {
                change(self.waypoints.lock().unwrap().entry(uuid).or_default());
            }
        }
        let icon = self.waypoints.lock().unwrap().get(&uuid).cloned();
        let icon = icon.unwrap_or_default();
        let color = icon.color.map_or_else(|| "-".into(), |c| c.to_string());
        format!("{color}\n{}", icon.style)
    }

    /// `locator_bar`: включить — `TRACK` каждого игрока, выключить — `UNTRACK`.
    pub(crate) fn sync_locator_bar(&self, on: bool) {
        let players = self.locator_players();
        if on {
            for (uuid, dim, pos) in players {
                let icon = self.remember_locator(uuid, pos, true);
                self.emit_locator(dim, uuid, 0, uuid, &icon, pos);
            }
            return;
        }
        for (uuid, dim, pos) in players {
            let sent = self
                .waypoints
                .lock()
                .unwrap()
                .get(&uuid)
                .is_some_and(|icon| icon.sent);
            if !sent {
                continue;
            }
            let icon = self.remember_locator(uuid, pos, false);
            self.emit_locator(dim, uuid, 1, uuid, &icon, pos);
        }
    }
}

/// `/waypoint list` и `/waypoint modify`.
pub(super) fn waypoint(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.first().map(String::as_str) {
        Some("list") => list_waypoints(ctx),
        Some("modify") => {
            let mut input = call.t();
            modify(ctx, call.source, &mut input)
        }
        _ => usage("/waypoint <list|modify>"),
    }
}

fn list_waypoints(ctx: &Context<'_>) -> Outcome {
    let dimension = ctx.plan.login.spawn.dimension.clone();
    let mut players: Vec<String> = ctx
        .targets()
        .into_iter()
        .filter(|target| target.game_mode.is_some())
        .map(|target| target.name)
        .collect();
    if players.is_empty() {
        return Outcome::Feedback(translate(
            "commands.waypoint.list.empty",
            vec![json!(dimension)],
        ));
    }
    players.sort();
    let count = players.len() as i32;
    Outcome::Feedback(translate(
        "commands.waypoint.list.success",
        vec![
            json!(count),
            json!(dimension),
            json!({"text": players.join(", ")}),
        ],
    ))
}

fn modify(ctx: &Context<'_>, source: &Source, input: &mut args::Input<'_>) -> Outcome {
    let Some(who) = input.word() else {
        return usage("/waypoint modify <entity> <color|style>");
    };
    let target = match one_entity(ctx, source, who) {
        Ok(target) => target,
        Err(outcome) => return outcome,
    };
    if target.game_mode.is_none() {
        return failed("argument.waypoint.invalid", Vec::new());
    }
    match input.word() {
        Some("color") => color(ctx, &target, input),
        Some("style") => style(ctx, &target, input),
        _ => usage("/waypoint modify <entity> <color|style>"),
    }
}

fn color(ctx: &Context<'_>, target: &Target, input: &mut args::Input<'_>) -> Outcome {
    match input.word() {
        Some("reset") => {
            ctx.plan.paint(target.uuid, |icon| icon.color = None);
            Outcome::Feedback(translate(
                "commands.waypoint.modify.color.reset",
                Vec::new(),
            ))
        }
        Some("hex") => {
            let Some(token) = input.word() else {
                return usage("/waypoint modify <entity> color hex <color>");
            };
            let Some(rgb) = parse_hex(token) else {
                return failed("argument.hexcolor.invalid", vec![json!({"text": token})]);
            };
            ctx.plan.paint(target.uuid, |icon| icon.color = Some(rgb));
            Outcome::Feedback(translate(
                "commands.waypoint.modify.color",
                vec![colored(&format!("{rgb:06X}"), rgb)],
            ))
        }
        Some(name) => {
            let Some(rgb) = team_rgb(name) else {
                return failed("argument.enum.invalid", vec![json!({"text": name})]);
            };
            let label = name.to_owned();
            ctx.plan.paint(target.uuid, |icon| icon.color = Some(rgb));
            Outcome::Feedback(translate(
                "commands.waypoint.modify.color",
                vec![colored(&label, rgb)],
            ))
        }
        None => usage("/waypoint modify <entity> color <color>"),
    }
}

fn style(ctx: &Context<'_>, target: &Target, input: &mut args::Input<'_>) -> Outcome {
    match input.word() {
        Some("reset") => {
            ctx.plan
                .paint(target.uuid, |icon| icon.style = DEFAULT_STYLE.into());
            Outcome::Feedback(translate("commands.waypoint.modify.style", Vec::new()))
        }
        Some("set") => {
            let Some(token) = input.word() else {
                return usage("/waypoint modify <entity> style set <style>");
            };
            let Some(name) = location(token) else {
                return failed("argument.id.invalid", vec![json!({"text": token})]);
            };
            ctx.plan.paint(target.uuid, |icon| icon.style = name);
            Outcome::Feedback(translate("commands.waypoint.modify.style", Vec::new()))
        }
        _ => usage("/waypoint modify <entity> style <set|reset>"),
    }
}

fn one_entity(ctx: &Context<'_>, source: &Source, who: &str) -> Result<Target, Outcome> {
    let selector = match super::selector::Selector::parse(who) {
        Ok(selector) => selector,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    if !selector.wants_one() && selector.kind != Kind::Self_ {
        return Err(failed("argument.entity.toomany", Vec::new()));
    }
    // `limit=1` гарантирует одну цель: полный снимок мира не нужен,
    // перебор останавливается на первой подходящей.
    if let Some(found) = ctx.select_first(source, who, true) {
        return Ok(found);
    }
    let targets = match ctx.select(source, who, true) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    if targets.len() != 1 {
        return Err(failed("argument.entity.toomany", Vec::new()));
    }
    Ok(targets.into_iter().next().unwrap())
}

fn waypoint_packet(
    id: i32,
    operation: i32,
    uuid: Uuid,
    icon: &WaypointIcon,
    pos: [i32; 3],
) -> Vec<u8> {
    chunkwake_protocol::play::waypoint_position(id, operation, uuid, &icon.style, icon.color, pos)
}

fn block_of(pos: [f64; 3]) -> [i32; 3] {
    [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ]
}

fn team_rgb(name: &str) -> Option<i32> {
    TEAM_COLORS
        .iter()
        .find(|(color, _)| *color == name)
        .map(|(_, rgb)| *rgb)
}

fn parse_hex(token: &str) -> Option<i32> {
    let hex = token.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    i32::from_str_radix(hex, 16).ok()
}

fn colored(label: &str, rgb: i32) -> Value {
    json!({
        "text": label,
        "color": format!("#{rgb:06X}"),
    })
}

fn location(token: &str) -> Option<String> {
    let name = args::resource_name(token);
    let (namespace, path) = name.split_once(':')?;
    let ok = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'_' | b'.' | b'/' | b'-')
            })
    };
    (ok(namespace) && ok(path)).then_some(name)
}

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(obj) = value.as_object_mut() {
        obj.insert("color".into(), json!("red"));
    }
    Outcome::Feedback(value)
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, ent, resource_location, team_color};
    use chunkwake_protocol::text::Parser;
    vec![
        Spec::group(
            "waypoint",
            GAMEMASTERS,
            vec![
                Spec::literal_leaf("list", GAMEMASTERS, waypoint),
                Spec::group(
                    "modify",
                    GAMEMASTERS,
                    vec![Spec::arg(
                        "waypoint",
                        GAMEMASTERS,
                        ent(false, true),
                        vec![
                            Spec::group(
                                "color",
                                GAMEMASTERS,
                                vec![
                                    Spec::arg_leaf("color", GAMEMASTERS, team_color(), waypoint),
                                    Spec::group(
                                        "hex",
                                        GAMEMASTERS,
                                        vec![Spec::arg_leaf(
                                            "color",
                                            GAMEMASTERS,
                                            Parser::HexColor,
                                            waypoint,
                                        )],
                                    ),
                                    Spec::literal_leaf("reset", GAMEMASTERS, waypoint),
                                ],
                            ),
                            Spec::group(
                                "style",
                                GAMEMASTERS,
                                vec![
                                    Spec::literal_leaf("reset", GAMEMASTERS, waypoint),
                                    Spec::group(
                                        "set",
                                        GAMEMASTERS,
                                        vec![Spec::arg_leaf(
                                            "style",
                                            GAMEMASTERS,
                                            resource_location(),
                                            waypoint,
                                        )],
                                    ),
                                ],
                            ),
                        ],
                    )],
                ),
            ],
        )
        .with_handler(waypoint),
    ]
}
