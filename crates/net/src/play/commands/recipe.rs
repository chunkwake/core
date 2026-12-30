//! `/recipe give|take <targets> <recipe|*>`: выдача и отзыв рецептов.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, Spec, failed, success, syntax_error};
use super::registry::{GAMEMASTERS, ent};
use serde_json::json;

fn recipe(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let action = call.path.first().map(String::as_str).unwrap_or("");
    let give = match action {
        "give" => true,
        "take" => false,
        _ => return usage(call),
    };
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage(call);
    };
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(what) = input.word() else {
        return usage(call);
    };
    let ids = if what == "*" {
        ctx.plan.recipe_book_ids()
    } else {
        let name = args::resource_name(what);
        let name = name.trim_start_matches("minecraft:").to_owned();
        let full = match name.contains(':') {
            true => name.clone(),
            false => format!("minecraft:{name}"),
        };
        let with = vec![json!(full), json!("minecraft:recipe")];
        match ctx.plan.recipe_book_entry(&name) {
            Some(entry) if !entry.hidden => {}
            // `ResourceArgument.getLearnableRecipe`: рецепт есть, но в книгу
            // не попадает, — отказ уже при выполнении.
            Some(_) => return failed("argument.resource.not_found", with),
            None if name == "decorated_pot" || name.starts_with("brewing/") => {
                return failed("argument.resource.not_found", with);
            }
            None => {
                return call.syntax("recipe", what, true, "argument.resource.not_found", with);
            }
        }
        vec![name]
    };
    let mut total = 0;
    for target in &targets {
        total += if give {
            ctx.plan.recipe_give(target.uuid, &ids)
        } else {
            ctx.plan.recipe_take(target.uuid, &ids)
        };
    }
    let key = match (give, targets.len() == 1) {
        (true, true) => "commands.recipe.give.success.single",
        (true, false) => "commands.recipe.give.success.multiple",
        (false, true) => "commands.recipe.take.success.single",
        (false, false) => "commands.recipe.take.success.multiple",
    };
    let mut with = vec![json!(total)];
    match targets.first() {
        Some(t) if targets.len() == 1 => with.push(t.shown()),
        _ => with.push(json!(targets.len())),
    }
    if total == 0 {
        let key = if give {
            "commands.recipe.give.failed"
        } else {
            "commands.recipe.take.failed"
        };
        return failed(key, Vec::new());
    }
    success(key, with, total as i32)
}

fn usage(call: &Call<'_>) -> Outcome {
    let line = format!("recipe {}", call.rest);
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
                Spec::literal_leaf("*", GAMEMASTERS, recipe),
                Spec::arg_leaf(
                    "recipe",
                    GAMEMASTERS,
                    chunkwake_protocol::text::Parser::Resource("minecraft:recipe"),
                    recipe,
                ),
            ],
        )
        .with_handler(recipe)
    };
    vec![Spec::group(
        "recipe",
        GAMEMASTERS,
        vec![
            Spec::group("give", GAMEMASTERS, vec![targets()]),
            Spec::group("take", GAMEMASTERS, vec![targets()]),
        ],
    )]
}
