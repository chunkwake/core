//! `/return`: выход из текущей функции.
//!
//! Вне `.mcfunction` команда отвечает ошибкой. Внутри останавливает только
//! свой кадр: `<value>` — успех с этим числом, `fail` — провал, `run` забирает
//! результат и успех хвоста.

use super::dispatch::{Call, Outcome};
use super::execute::{command_failed, command_result};
use super::function::{in_function, request_return};
use serde_json::json;

const OUTSIDE: &str = "return only works inside a function, and this server does not run functions";

/// `/return <value>`, `/return fail`, `/return run …`.
pub(super) fn ret(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    if !in_function() {
        return Outcome::Feedback(json!({"text": OUTSIDE, "color": "red"}));
    }
    let mut input = call.t();
    match call.path.first().map(String::as_str) {
        Some("fail") => {
            request_return(0, true);
            Outcome::Silent
        }
        Some("run") => {
            let line = input.rest().trim();
            if line.is_empty() {
                return Outcome::Feedback(json!({"text": "Expected command", "color": "red"}));
            }
            let outcome = match ctx.plan.run_command(call.source, line) {
                Some(outcome) => outcome,
                None => Outcome::Feedback(json!({
                    "translate": "command.unknown.command",
                    "with": [{"text": line}],
                    "color": "red"
                })),
            };
            // Вложенный `/return` уже записал этот кадр: повтор не затирает его.
            let value = command_result(&outcome);
            request_return(value, command_failed(&outcome));
            Outcome::Silent
        }
        _ => {
            let Some(token) = input.word() else {
                return Outcome::Feedback(json!({"text": "Expected integer", "color": "red"}));
            };
            if !input.rest().trim().is_empty() {
                return Outcome::Feedback(json!({"text": "Expected integer", "color": "red"}));
            }
            let Ok(value) = token.parse::<i32>() else {
                return Outcome::Feedback(json!({"text": "Expected integer", "color": "red"}));
            };
            request_return(value, false);
            Outcome::Silent
        }
    }
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, int};
    vec![
        Spec::group(
            "return",
            GAMEMASTERS,
            vec![
                Spec::literal_leaf("fail", GAMEMASTERS, ret),
                Spec::group("run", GAMEMASTERS, Vec::new()),
                Spec::arg_leaf("value", GAMEMASTERS, int(i32::MIN, i32::MAX), ret),
            ],
        )
        .with_handler(ret),
    ]
}
