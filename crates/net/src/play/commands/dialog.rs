//! `/dialog clear` закрывает диалог пакетом `clear_dialog`.
//!
//! `/dialog show` открывает запись реестра `dialog` тем же `open_dialog`,
//! что и клик по табличке. Имя без пространства имён дополняется до
//! `minecraft:`. Тег `#…` не раскрывается.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::selector::Target;
use serde_json::{Value, json};

/// `/dialog clear <targets>` и `/dialog show <targets> <dialog>`.
pub(super) fn dialog(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    match call.path.first().map(String::as_str) {
        Some("clear") => clear(ctx, call, &mut input),
        Some("show") => show(ctx, call, &mut input),
        _ => usage("/dialog <clear|show>"),
    }
}

fn clear(ctx: &Context<'_>, call: &Call<'_>, input: &mut args::Input<'_>) -> Outcome {
    let Some(token) = input.word() else {
        return usage("/dialog clear <targets>");
    };
    let players = match players(ctx, call, token) {
        Ok(list) => list,
        Err(outcome) => return outcome,
    };
    let packet = chunkwake_protocol::play::clear_dialog(ctx.plan.ids.clear_dialog);
    for player in &players {
        ctx.plan.send_to(player.uuid, packet.clone());
    }
    if players.len() == 1 {
        Outcome::Feedback(translate(
            "commands.dialog.clear.single",
            vec![players[0].shown()],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.dialog.clear.multiple",
            vec![json!(players.len() as i32)],
        ))
    }
}

fn show(ctx: &Context<'_>, call: &Call<'_>, input: &mut args::Input<'_>) -> Outcome {
    let Some(token) = input.word() else {
        return usage("/dialog show <targets> <dialog>");
    };
    let players = match players(ctx, call, token) {
        Ok(list) => list,
        Err(outcome) => return outcome,
    };
    let Some(dialog) = input.balanced() else {
        return usage("/dialog show <targets> <dialog>");
    };
    let id = dialog_id(dialog);
    let mut opened = false;
    if dialog.starts_with('{') {
        // `ResourceOrIdArgument`: диалог целиком, без записи в реестре.
        let Some(tag) = crate::snbt::parse_value(dialog) else {
            return failed("argument.nbt.expected.compound", Vec::new());
        };
        let packet = chunkwake_protocol::play::show_inline_dialog(
            ctx.plan.ids.show_dialog,
            &chunkwake_world::nbt::write_network_tag(&tag),
        );
        for player in &players {
            ctx.plan.send_to(player.uuid, packet.clone());
            opened = true;
        }
    } else {
        for player in &players {
            opened |= ctx.plan.open_dialog(player.uuid, &id);
        }
    }
    if !opened {
        return failed(
            "argument.resource.not_found",
            vec![Value::String(id), Value::String("minecraft:dialog".into())],
        );
    }
    if players.len() == 1 {
        Outcome::Feedback(translate(
            "commands.dialog.show.single",
            vec![players[0].shown()],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.dialog.show.multiple",
            vec![json!(players.len() as i32)],
        ))
    }
}

/// `minecraft:` дописывается, если игрок его не указал. `#тег` остаётся как есть.
fn dialog_id(name: &str) -> String {
    if name.starts_with('#') || name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn players(ctx: &Context<'_>, call: &Call<'_>, token: &str) -> Result<Vec<Target>, Outcome> {
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    let players: Vec<Target> = targets
        .into_iter()
        .filter(|target| target.game_mode.is_some())
        .collect();
    if players.is_empty() {
        return Err(failed("argument.entity.notfound.player", Vec::new()));
    }
    Ok(players)
}

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), json!("red"));
    }
    Outcome::Feedback(value)
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, ent};
    use chunkwake_protocol::text::Parser;
    vec![
        Spec::group(
            "dialog",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "clear",
                    GAMEMASTERS,
                    vec![Spec::arg_leaf(
                        "targets",
                        GAMEMASTERS,
                        ent(true, false),
                        dialog,
                    )],
                ),
                Spec::group(
                    "show",
                    GAMEMASTERS,
                    vec![Spec::arg(
                        "targets",
                        GAMEMASTERS,
                        ent(true, false),
                        vec![Spec::arg_leaf(
                            "dialog",
                            GAMEMASTERS,
                            Parser::Dialog,
                            dialog,
                        )],
                    )],
                ),
            ],
        )
        .with_handler(dialog),
    ]
}
