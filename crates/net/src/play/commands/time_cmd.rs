//! `/time`: дерево 26.3 (`TimeCommand`) поверх мировых часов.

use super::Context;
use super::args::{self, Input};
use super::dispatch::{Call, Outcome, Spec, failed, report, success, syntax_error};
use super::registry::GAMEMASTERS;
use crate::play::clocks::{self, CLOCKS, OVERWORLD, THE_END};
use chunkwake_protocol::text::Parser;
use serde_json::{Value, json};

/// `/time [of <clock>] <add|pause|resume|rate|set|query> …`.
fn time(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = Input::new(call.rest);
    let mut word = input.word();
    let mut explicit = None;
    if word == Some("of") {
        let Some(token) = input.word() else {
            return unknown(call);
        };
        let name = args::resource_name(token);
        let Some(clock) = CLOCKS.iter().position(|known| *known == name) else {
            return call.syntax(
                "time",
                token,
                true,
                "argument.resource.not_found",
                vec![json!(name), json!("minecraft:world_clock")],
            );
        };
        explicit = Some(clock);
        word = input.word();
    }
    // `gametime` часов не имеет и есть только без `of`.
    if word == Some("query") && explicit.is_none() && input.peek_word() == Some("gametime") {
        let now = ctx.plan.game_time();
        return report("commands.time.query.gametime", vec![json!(now)], wrap(now));
    }
    let default_clock = || match ctx.plan.active_dimension().key() {
        "minecraft:overworld" => Ok(OVERWORLD),
        "minecraft:the_end" => Ok(THE_END),
        other => Err(failed("commands.time.no_default_clock", vec![json!(other)])),
    };
    let clock = match explicit.map_or_else(default_clock, Ok) {
        Ok(clock) => clock,
        Err(error) => return error,
    };
    let id = CLOCKS[clock];
    match word {
        Some("set") => set(ctx, call, clock, &mut input),
        Some("add") => {
            let Some(token) = input.word() else {
                return unknown(call);
            };
            let delta = match args::time_argument(token, i32::MIN) {
                Ok(delta) => i64::from(delta),
                Err(e) => return failed(e.key, e.with),
            };
            let now = ctx.plan.clock(clock).total_ticks;
            let target = now.saturating_add(delta).max(0);
            move_clock(ctx, clock, target);
            let total = ctx.plan.clock(clock).total_ticks;
            success(
                "commands.time.set.absolute",
                vec![json!(id), json!(total)],
                wrap(total),
            )
        }
        Some(word @ ("pause" | "resume")) => {
            let pause = word == "pause";
            let changed = ctx.plan.modify_clock(clock, |state| {
                if state.paused == pause {
                    return Err(());
                }
                state.paused = pause;
                Ok(())
            });
            let (done, already) = if pause {
                ("commands.time.pause", "commands.time.pause.already_paused")
            } else {
                (
                    "commands.time.resume",
                    "commands.time.pause.already_running",
                )
            };
            match changed {
                Ok(()) => success(done, vec![json!(id)], 1),
                Err(()) => failed(already, vec![json!(id)]),
            }
        }
        Some("rate") => {
            let Some(token) = input.word() else {
                return unknown(call);
            };
            let Ok(rate) = token.parse::<f32>() else {
                return failed("parsing.float.invalid", vec![json!(token)]);
            };
            if rate < 1.0e-5 {
                return failed("argument.float.low", vec![json!("1.0E-5"), json!(token)]);
            }
            if rate > 1000.0 {
                return failed("argument.float.big", vec![json!("1000.0"), json!(token)]);
            }
            let changed = ctx.plan.modify_clock(clock, |state| {
                if state.rate == rate {
                    return Err(());
                }
                state.rate = rate;
                Ok(())
            });
            let with = vec![json!(id), json!(rate)];
            match changed {
                Ok(()) => success("commands.time.rate", with, 1),
                Err(()) => failed("commands.time.rate.already_same", with),
            }
        }
        Some("query") => query(ctx, call, clock, &mut input),
        _ => unknown(call),
    }
}

fn set(ctx: &Context<'_>, call: &Call<'_>, clock: usize, input: &mut Input<'_>) -> Outcome {
    let id = CLOCKS[clock];
    let Some(token) = input.word() else {
        return unknown(call);
    };
    // Число — аргумент `time`, остальное — метка времени.
    if token.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
        let ticks = match args::time_argument(token, 0) {
            Ok(ticks) => i64::from(ticks),
            Err(e) => return failed(e.key, e.with),
        };
        if ctx.plan.clock(clock).total_ticks == ticks {
            return failed(
                "commands.time.set.already_at_time",
                vec![json!(id), json!(ticks)],
            );
        }
        move_clock(ctx, clock, ticks);
        return success(
            "commands.time.set.absolute",
            vec![json!(id), json!(ticks)],
            wrap(ticks),
        );
    }
    let name = args::resource_name(token);
    let Some(marker) = clocks::time_marker(clock, &name) else {
        return failed(
            "commands.time.no_time_marker_found",
            vec![json!(name), json!(id)],
        );
    };
    let now = ctx.plan.clock(clock).total_ticks;
    if marker.occurs_at(now) {
        return failed(
            "commands.time.set.already_at_time_marker",
            vec![json!(id), json!(marker.name)],
        );
    }
    move_clock(ctx, clock, marker.resolve(now));
    let total = ctx.plan.clock(clock).total_ticks;
    success(
        "commands.time.set.time_marker",
        vec![json!(id), json!(marker.name)],
        wrap(total),
    )
}

/// Перевод стрелок с `TimeSkipEvent` (Paper зовёт его для часов верхнего мира).
fn move_clock(ctx: &Context<'_>, clock: usize, to: i64) {
    let to = if clock == OVERWORLD {
        match ctx.plan.time_skip("COMMAND", to) {
            Some(to) => to,
            None => return,
        }
    } else {
        to
    };
    let _ = ctx.plan.modify_clock(clock, |state| {
        state.set_total(to);
        Ok::<(), ()>(())
    });
}

fn query(ctx: &Context<'_>, call: &Call<'_>, clock: usize, input: &mut Input<'_>) -> Outcome {
    let id = CLOCKS[clock];
    let total = ctx.plan.clock(clock).total_ticks;
    let Some(token) = input.word() else {
        return unknown(call);
    };
    if token == "time" {
        return report(
            "commands.time.query.absolute",
            vec![json!(id), json!(total)],
            wrap(total),
        );
    }
    // `daytime` — не ванильный алиас таймлайна `day` для старых скриптов.
    let name = if token == "daytime" {
        "minecraft:day".to_owned()
    } else {
        args::resource_name(token)
    };
    let Some(period) = clocks::timeline_period(&name) else {
        return call.syntax(
            "time",
            token,
            true,
            "argument.resource.not_found",
            vec![json!(name), json!("minecraft:timeline")],
        );
    };
    if clock != OVERWORLD {
        return failed(
            "commands.time.wrong_timeline_for_clock",
            vec![json!(id), json!(name)],
        );
    }
    let (key, value) = if input.word() == Some("repetition") {
        (
            "commands.time.query.timeline.repetitions",
            period.map_or(0, |period| total / period),
        )
    } else {
        (
            "commands.time.query.timeline",
            period.map_or(total, |period| total % period),
        )
    };
    report(key, vec![json!(name), json!(value)], wrap(value))
}

/// `TimeCommand.wrapTime`.
fn wrap(ticks: i64) -> i32 {
    (ticks % i64::from(i32::MAX)) as i32
}

fn unknown(call: &Call<'_>) -> Outcome {
    let line = format!("time {}", call.rest);
    let line = line.trim();
    syntax_error(
        line,
        line.len(),
        "command.unknown.command",
        Vec::<Value>::new(),
    )
}

/// Узлы `set`/`add`/`pause`/`resume`/`rate`/`query` — общие для `of <clock>`.
fn nodes(gametime: bool) -> Vec<Spec> {
    let leaf = |name: &str, parser: Parser| Spec::arg_leaf(name, GAMEMASTERS, parser, time);
    let literal = |name: &str| Spec::literal_leaf(name, GAMEMASTERS, time);
    let mut query = vec![
        literal("time"),
        leaf("timeline", Parser::Resource("minecraft:timeline"))
            .with_children(vec![literal("repetition")]),
    ];
    if gametime {
        query.push(literal("gametime"));
    }
    vec![
        Spec::group(
            "add",
            GAMEMASTERS,
            vec![leaf("time", super::registry::time(i32::MIN))],
        ),
        literal("pause"),
        Spec::group("query", GAMEMASTERS, query),
        Spec::group(
            "rate",
            GAMEMASTERS,
            vec![leaf("rate", super::registry::float(1.0e-5, 1000.0))],
        ),
        literal("resume"),
        Spec::group(
            "set",
            GAMEMASTERS,
            vec![
                leaf("time", super::registry::time(0)),
                leaf("timemarker", super::registry::resource_location()),
            ],
        ),
    ]
}

pub(super) fn spec() -> Spec {
    let mut children = nodes(true);
    children.push(Spec::group(
        "of",
        GAMEMASTERS,
        vec![
            Spec::arg_group(
                "clock",
                GAMEMASTERS,
                Parser::Resource("minecraft:world_clock"),
                time,
            )
            .with_children(nodes(false)),
        ],
    ));
    Spec::group("time", GAMEMASTERS, children).with_handler(time)
}
