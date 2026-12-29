//! `/schedule function|clear`: отложенный запуск функций.

use super::dispatch::{Call, Outcome, Spec, failed, success, syntax_error};
use super::function;
use super::registry::{GAMEMASTERS, resource_location, time};
use crate::play::{PlayPlan, ScheduledFunction};
use chunkwake_protocol::text::Parser;
use chunkwake_units::own_unit;
use serde_json::json;

fn usage(call: &Call<'_>) -> Outcome {
    let line = format!("schedule {}", call.rest);
    syntax_error(
        line.trim(),
        line.trim().len(),
        "command.unknown.command",
        Vec::new(),
    )
}

fn schedule_function(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage(call);
    };
    let Some(time) = input.word() else {
        return usage(call);
    };
    let delay = match super::args::time_argument(time, 0) {
        Ok(delay) => i64::from(delay),
        Err(e) => return call.syntax("schedule", time, false, e.key, e.with),
    };
    // `ScheduleCommand.ERROR_SAME_TICK`.
    if delay == 0 {
        return failed("commands.schedule.same_tick", Vec::new());
    }
    let append = input.word() == Some("append");
    ctx.plan.schedule_function(name, delay, call.source, append);
    let at = ctx.plan.game_time().saturating_add(delay);
    let (key, id) = match name.strip_prefix('#') {
        Some(tag) => ("commands.schedule.created.tag", tag),
        None => ("commands.schedule.created.function", name),
    };
    success(
        key,
        vec![
            json!({"text": super::args::resource_name(id)}),
            json!(delay),
            json!(at),
        ],
        at.rem_euclid(i64::from(i32::MAX)) as i32,
    )
}

fn schedule_clear(ctx: &super::Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage(call);
    };
    let cleared = ctx.plan.clear_scheduled(name);
    if cleared == 0 {
        return failed(
            "commands.schedule.cleared.failure",
            vec![json!({"text": name})],
        );
    }
    success(
        "commands.schedule.cleared.success",
        vec![json!(cleared), json!({ "text": name })],
        cleared as i32,
    )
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
                    vec![Spec::arg(
                        "function",
                        GAMEMASTERS,
                        Parser::Function,
                        vec![
                            Spec::arg_leaf("time", GAMEMASTERS, time(0), schedule_function)
                                .with_children(vec![
                                    Spec::literal_leaf("append", GAMEMASTERS, schedule_function),
                                    Spec::literal_leaf("replace", GAMEMASTERS, schedule_function),
                                ]),
                        ],
                    )],
                )
                .with_handler(schedule_function),
                Spec::group(
                    "clear",
                    GAMEMASTERS,
                    vec![Spec::arg_leaf(
                        "function",
                        GAMEMASTERS,
                        resource_location(),
                        schedule_clear,
                    )],
                )
                .with_handler(schedule_clear),
            ],
        )
        .with_handler(schedule_function),
    ]
}

#[own_unit]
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
            if let Err(error) =
                function::run(&super::Context::new(self), &entry.source, &entry.name)
            {
                tracing::warn!("scheduled function {}: {error}", entry.name);
            }
        }
    }
}
