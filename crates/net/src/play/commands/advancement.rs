//! `/advancement grant|revoke <targets> ...` — выдача и отзыв достижений.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, Spec, failed, success, syntax_error};
use super::registry::{GAMEMASTERS, ent, greedy};
use serde_json::json;

/// Мини-дерево для `only/from/through/until` (обработчик один).
fn branch(mode: &str) -> Spec {
    let resource = || chunkwake_protocol::text::Parser::Resource("minecraft:advancement");
    match mode {
        "only" => Spec::group(
            "only",
            GAMEMASTERS,
            vec![
                Spec::arg(
                    "advancement",
                    GAMEMASTERS,
                    resource(),
                    vec![Spec::arg_leaf(
                        "criterion",
                        GAMEMASTERS,
                        greedy(),
                        advancement,
                    )],
                )
                .with_handler(advancement),
            ],
        ),
        other => Spec::group(
            other,
            GAMEMASTERS,
            vec![Spec::arg_leaf(
                "advancement",
                GAMEMASTERS,
                resource(),
                advancement,
            )],
        ),
    }
}

pub(super) fn advancement(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let action = call.path.first().map(String::as_str).unwrap_or("");
    let grant = action == "grant";
    if !grant && action != "revoke" {
        return usage(call);
    }
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage(call);
    };
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(mode) = input.word() else {
        return usage(call);
    };
    let (ids, criterion) = match mode {
        "everything" => (ctx.plan.advancement_all(), None),
        "only" | "from" | "through" | "until" => {
            let Some(raw) = input.word() else {
                return usage(call);
            };
            let name = args::resource_name(raw);
            let name = name.trim_start_matches("minecraft:").to_owned();
            if ctx.plan.advancement_index(&name).is_none() {
                return call.syntax(
                    "advancement",
                    raw,
                    true,
                    "advancement.advancementNotFound",
                    vec![json!(format!("minecraft:{name}"))],
                );
            }
            let ids = match mode {
                "only" => vec![name.clone()],
                "from" => ctx.plan.advancement_from(&name),
                "through" => ctx.plan.advancement_through(&name, true),
                _ => ctx.plan.advancement_through(&name, false),
            };
            let criterion = if mode == "only" {
                input.word().map(str::to_owned)
            } else {
                None
            };
            (ids, criterion)
        }
        _ => return usage(call),
    };
    if let (Some(name), Some(id)) = (criterion.as_deref(), ids.first())
        && !ctx.plan.advancement_has_criterion(id, name)
    {
        return failed(
            "commands.advancement.criterionNotFound",
            vec![ctx.plan.advancement_name(id), json!({"text": name})],
        );
    }
    // Число успешных выдач: пара «игрок, достижение».
    let mut changed = 0;
    let mut touched = Vec::new();
    for target in &targets {
        let before = changed;
        for id in &ids {
            let done = if grant {
                ctx.plan
                    .advancement_grant(target.uuid, id, criterion.as_deref())
            } else {
                ctx.plan
                    .advancement_revoke(target.uuid, id, criterion.as_deref())
            };
            changed += i32::from(done);
        }
        if changed != before {
            touched.push(target);
        }
    }
    // Успех называет только тех, кому что-то досталось, отказ — всех.
    if touched.is_empty() {
        touched.extend(&targets);
    }
    let one_player = touched.len() == 1;
    let who = match touched.first() {
        Some(target) if one_player => target.shown(),
        _ => json!(touched.len()),
    };
    let (shape, with) = match (criterion.as_deref(), ids.as_slice()) {
        (Some(name), [id]) => (
            "criterion",
            vec![json!({"text": name}), ctx.plan.advancement_name(id), who],
        ),
        (_, [id]) => ("one", vec![ctx.plan.advancement_name(id), who]),
        _ => ("many", vec![json!(ids.len()), who]),
    };
    let key = format!(
        "commands.advancement.{action}.{shape}.to.{}.{}",
        if one_player { "one" } else { "many" },
        if changed == 0 { "failure" } else { "success" },
    );
    if changed == 0 {
        return failed(&key, with);
    }
    success(&key, with, changed)
}

fn usage(call: &Call<'_>) -> Outcome {
    let line = format!("advancement {}", call.rest);
    syntax_error(
        line.trim(),
        line.trim().len(),
        "command.unknown.command",
        Vec::new(),
    )
}

pub(super) fn specs() -> Vec<Spec> {
    let targets = || {
        Spec::arg(
            "targets",
            GAMEMASTERS,
            ent(true, false),
            vec![
                Spec::leaf("everything", GAMEMASTERS, advancement),
                branch("only"),
                branch("from"),
                branch("through"),
                branch("until"),
            ],
        )
        .with_handler(advancement)
    };
    vec![Spec::group(
        "advancement",
        GAMEMASTERS,
        vec![
            Spec::group("grant", GAMEMASTERS, vec![targets()]),
            Spec::group("revoke", GAMEMASTERS, vec![targets()]),
        ],
    )]
}
