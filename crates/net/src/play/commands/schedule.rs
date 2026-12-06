//! `/schedule function|clear`: отложенный запуск функций.

use super::dispatch::{Call, Outcome, Spec, translate};
use super::function;
use super::registry::{GAMEMASTERS, greedy};
use crate::play::{PlayPlan, ScheduledFunction};
use serde_json::{Value, json};

fn usage() -> Outcome {
    Outcome::Feedback(translate(
        "commands.schedule.usage",
        vec![Value::String(
            "/schedule function <name> <time> [append|replace]".into(),
        )],
    ))
}

fn schedule_function(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage();
    };
    let Some(time) = input.word() else {
        return usage();
    };
    let Some(delay) = super::args::time_ticks(time) else {
        return usage();
    };
    let append = input.word() == Some("append");
    ctx.plan.schedule_function(name, delay, call.source, append);
    Outcome::Feedback(translate(
        "commands.schedule.scheduled",
        vec![json!({ "text": name }), json!(time)],
    ))
}

fn schedule_clear(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage();
    };
    let cleared = ctx.plan.clear_scheduled(name);
    Outcome::Feedback(translate(
        "commands.schedule.cleared.success",
        vec![json!(cleared), json!({ "text": name })],
    ))
}

pub(super) fn specs() -> Vec<Spec> {
    vec![
        Spec::group(
            "schedule",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "function",
                    GAMEMASTERS,
                    vec![Spec::arg_leaf(
                        "function",
                        GAMEMASTERS,
                        greedy(),
                        schedule_function,
                    )],
                )
                .with_handler(schedule_function),
                Spec::group(
                    "clear",
                    GAMEMASTERS,
                    vec![Spec::arg_leaf(
                        "function",
                        GAMEMASTERS,
                        greedy(),
                        schedule_clear,
                    )],
                )
                .with_handler(schedule_clear),
            ],
        )
        .with_handler(schedule_function),
    ]
}

impl PlayPlan {
    pub(super) fn schedule_function(
        &self,
        name: &str,
        delay: i64,
        source: &super::dispatch::Source,
        append: bool,
    ) {
        let at = self.game_time().saturating_add(delay.max(0));
        let mut queue = self.scheduled_functions.lock().unwrap();
        if !append {
            queue.retain(|entry| entry.name != name);
        }
        queue.push(ScheduledFunction {
            at,
            name: name.to_owned(),
            source: source.clone(),
        });
    }

    pub(super) fn clear_scheduled(&self, name: &str) -> usize {
        let mut queue = self.scheduled_functions.lock().unwrap();
        let before = queue.len();
        queue.retain(|entry| entry.name != name);
        before - queue.len()
    }

    /// Запуск функций, у которых наступил `game_time`.
    pub(crate) fn tick_scheduled_functions(&self) {
        let now = self.game_time();
        let due: Vec<ScheduledFunction> = {
            let mut queue = self.scheduled_functions.lock().unwrap();
            let mut due = Vec::new();
            let mut pending = Vec::with_capacity(queue.len());
            for entry in queue.drain(..) {
                if entry.at <= now {
                    due.push(entry);
                } else {
                    pending.push(entry);
                }
            }
            *queue = pending;
            due
        };
        for entry in due {
            if let Err(error) = function::run(self, &entry.source, &entry.name) {
                tracing::warn!("scheduled function {}: {error}", entry.name);
            }
        }
    }
}
