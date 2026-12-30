//! Служебные команды: `/help`, `/list`, `/seed`, `/time`, `/tick`, `/tps`,
//! `/perf`, `/top`, `/version`, `/difficulty`, `/stop`, `/setidletimeout`.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, failed, report, report_lines, success, translate};
use serde_json::{Value, json};

/// `/help [команда]`: список доступных команд или её использование.
///
/// Имя в списке и строка использования предлагают команду в чат. Наведение
/// показывает использование (`CommandDispatcher.getSmartUsage`).
pub(super) fn help(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let _ = ctx;
    let mut input = call.t();
    let tree = super::registry::tree();
    let Some(name) = input.word() else {
        let mut specs: Vec<&super::dispatch::Spec> = tree
            .specs()
            .iter()
            .filter(|spec| call.source.level >= spec.level)
            .collect();
        specs.sort_by_key(|spec| spec.name.as_str());
        let mut extra = vec![
            serde_json::json!({"text": "Available commands (", "color": "gray"}),
            serde_json::json!({"text": specs.len().to_string(), "color": "white"}),
            serde_json::json!({"text": "):\n", "color": "gray"}),
        ];
        for (index, spec) in specs.iter().enumerate() {
            if index > 0 {
                extra.push(serde_json::json!({"text": ", ", "color": "gray"}));
            }
            extra.push(name_link(spec, call.source.level));
        }
        return Outcome::Feedback(serde_json::json!({"text": "", "extra": extra}));
    };
    let Some(spec) = tree.spec(name) else {
        return Outcome::Feedback(translate(
            "commands.help.failed",
            vec![Value::String(name.to_owned())],
        ));
    };
    if call.source.level < spec.level {
        return Outcome::Feedback(translate(
            "commands.help.failed",
            vec![Value::String(name.to_owned())],
        ));
    }
    let lines = help_lines(spec, call.source.level);
    let note = permission_note(spec.level);
    let mut extra = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            extra.push(serde_json::json!({"text": "\n"}));
        }
        extra.push(usage_link(line, note));
    }
    extra.push(serde_json::json!({"text": format!("\n{note}"), "color": "yellow"}));
    Outcome::Feedback(serde_json::json!({
        "text": "",
        "extra": extra,
    }))
}

fn permission_note(level: i32) -> &'static str {
    match level {
        0 => "Available to everyone",
        1..=2 => "Requires gamemaster permissions",
        3 => "Requires admin permissions",
        _ => "Requires server owner permissions",
    }
}

fn name_link(spec: &super::dispatch::Spec, level: i32) -> Value {
    let usage = smart_usage(spec, level, false, false).unwrap_or_else(|| spec.name.clone());
    let line = format!("/{usage}");
    serde_json::json!({
        "text": spec.name,
        "color": "white",
        "click_event": {"action": "suggest_command", "command": suggest_of(&line)},
        "hover_event": {
            "action": "show_text",
            "value": {"text": line, "color": "gray"}
        }
    })
}

fn usage_link(line: &str, note: &str) -> Value {
    serde_json::json!({
        "text": line,
        "color": "gray",
        "click_event": {"action": "suggest_command", "command": suggest_of(line)},
        "hover_event": {
            "action": "show_text",
            "value": {"text": note, "color": "yellow"}
        }
    })
}

/// Клик подставляет команду до первого аргумента: `/give `, а не `<targets>`.
fn suggest_of(line: &str) -> String {
    let cut = line
        .find(['<', '(', '['])
        .or_else(|| line.find("->"))
        .unwrap_or(line.len());
    let prefix = line[..cut].trim_end();
    if prefix.is_empty() || prefix == "/" || cut == line.len() {
        line.to_owned()
    } else {
        format!("{prefix} ")
    }
}

/// Строки `/help <команда>`: по одной на ребёнка, как `getSmartUsage`.
fn help_lines(spec: &super::dispatch::Spec, level: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for child in spec.children.iter().filter(|child| level >= child.level) {
        if let Some(usage) = smart_usage(child, level, spec.exec, false) {
            lines.push(format!("/{} {usage}", spec.name));
        }
    }
    if lines.is_empty() {
        lines.push(format!("/{}", spec.name));
    }
    lines
}

/// `CommandDispatcher.getSmartUsage`: `deep` не раскрывает детей дальше.
fn smart_usage(
    spec: &super::dispatch::Spec,
    level: i32,
    optional: bool,
    deep: bool,
) -> Option<String> {
    if level < spec.level {
        return None;
    }
    let token = if spec.parser.is_some() {
        format!("<{}>", spec.name)
    } else {
        spec.name.clone()
    };
    let self_text = if optional {
        format!("[{token}]")
    } else {
        token
    };
    if deep {
        return Some(self_text);
    }
    if let Some(target) = &spec.redirect {
        return Some(format!("{self_text} -> {target}"));
    }
    let children: Vec<&super::dispatch::Spec> = spec
        .children
        .iter()
        .filter(|child| level >= child.level)
        .collect();
    let child_optional = spec.exec;
    if children.len() == 1 {
        if let Some(usage) = smart_usage(children[0], level, child_optional, child_optional) {
            return Some(format!("{self_text} {usage}"));
        }
    } else if children.len() > 1 {
        let mut unique = Vec::new();
        for child in &children {
            if let Some(usage) = smart_usage(child, level, child_optional, true)
                && !unique.iter().any(|seen: &String| seen == &usage)
            {
                unique.push(usage);
            }
        }
        if unique.len() == 1 {
            let usage = if child_optional {
                format!("[{}]", unique[0])
            } else {
                unique[0].clone()
            };
            return Some(format!("{self_text} {usage}"));
        }
        if unique.len() > 1 {
            let (open, close) = if child_optional {
                ("[", "]")
            } else {
                ("(", ")")
            };
            let body = children
                .iter()
                .map(|child| {
                    if child.parser.is_some() {
                        format!("<{}>", child.name)
                    } else {
                        child.name.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join("|");
            return Some(format!("{self_text} {open}{body}{close}"));
        }
    }
    Some(self_text)
}

/// `/list [uuids]`: сколько игроков онлайн и кто они.
pub(super) fn list(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let players = ctx.plan.online_players();
    let uuids = call.path.iter().any(|p| p == "uuids");
    let mut players: Vec<(String, uuid::Uuid)> =
        players.iter().map(|p| (p.name.clone(), p.uuid)).collect();
    players.sort();
    let mut names = Vec::with_capacity(players.len() * 2);
    for (index, (name, uuid)) in players.iter().enumerate() {
        if index > 0 {
            names.push(Value::from(", "));
        }
        names.push(if uuids {
            translate(
                "commands.list.nameAndId",
                vec![json!({"text": name}), json!({"text": uuid.to_string()})],
            )
        } else {
            json!({"text": name})
        });
    }
    report(
        "commands.list.players",
        vec![
            Value::from(players.len()),
            Value::from(ctx.plan.max_players()),
            json!({"text": "", "extra": names}),
        ],
        players.len() as i32,
    )
}

/// `/seed`: зерно мира.
pub(super) fn seed(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    Outcome::Feedback(translate(
        "commands.seed.success",
        vec![Value::from(ctx.plan.seed())],
    ))
}

fn usage(text: &str) -> Outcome {
    Outcome::Feedback(super::dispatch::error_component(text))
}

/// `/tick query|rate|freeze|unfreeze|step|sprint`: подкоманда — литерал
/// дерева, поэтому берётся из [`Call::path`].
pub(super) fn tick(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    // `/tick` без подкоманды — `query`.
    let sub = call.path.first().map(String::as_str).unwrap_or("query");
    match sub {
        "query" => tick_query(ctx),
        "rate" => {
            let Some(token) = input.word() else {
                return usage("/tick rate <rate>");
            };
            let Ok(rate) = token.parse::<f32>() else {
                return failed("parsing.float.invalid", vec![json!(token)]);
            };
            if rate < 1.0 {
                return failed("argument.float.low", vec![json!("1.0"), json!(token)]);
            }
            if rate > 10_000.0 {
                return failed("argument.float.big", vec![json!("10000.0"), json!(token)]);
            }
            ctx.plan.set_tick_rate(f64::from(rate));
            success(
                "commands.tick.rate.success",
                vec![json!(format!("{rate:.1}"))],
                rate as i32,
            )
        }
        "freeze" => {
            ctx.plan.finish_sprint(Some(call.source));
            ctx.plan.stop_steps();
            ctx.plan.set_tick_frozen(true);
            success("commands.tick.status.frozen", Vec::new(), 1)
        }
        "unfreeze" => {
            ctx.plan.set_tick_frozen(false);
            success("commands.tick.status.running", Vec::new(), 0)
        }
        "step" => {
            // `step stop` — литерал дерева; `step <time>` — аргумент.
            if call.path.get(1).map(String::as_str) == Some("stop") {
                if !ctx.plan.stop_steps() {
                    return failed("commands.tick.step.stop.fail", Vec::new());
                }
                return success("commands.tick.step.stop.success", Vec::new(), 1);
            }
            let ticks = match input.word() {
                None => 1,
                Some(token) => match args::time_argument(token, 1) {
                    Ok(ticks) => ticks,
                    Err(e) => return failed(e.key, e.with),
                },
            };
            if !ctx.plan.tick_frozen() {
                return failed("commands.tick.step.fail", Vec::new());
            }
            ctx.plan.request_steps(ticks as u64);
            success("commands.tick.step.success", vec![json!(ticks)], 1)
        }
        "sprint" => {
            // `sprint stop` — литерал дерева.
            if call.path.get(1).map(String::as_str) == Some("stop") {
                if ctx.plan.finish_sprint(Some(call.source)).is_none() {
                    return failed("commands.tick.sprint.stop.fail", Vec::new());
                }
                return success("commands.tick.sprint.stop.success", Vec::new(), 1);
            }
            let Some(token) = input.word() else {
                return usage("/tick sprint <time|stop>");
            };
            let ticks = match args::time_argument(token, 1) {
                Ok(ticks) => ticks,
                Err(e) => return failed(e.key, e.with),
            };
            if ctx.plan.start_sprint(ticks as u64) {
                ctx.plan.send_success(
                    call.source,
                    &translate("commands.tick.sprint.stop.success", Vec::new()),
                );
            }
            success("commands.tick.status.sprinting", Vec::new(), 1)
        }
        _ => usage("/tick <query|rate|freeze|unfreeze|step|sprint> <value>"),
    }
}

/// `TickCommand.tickQuery`: состояние, скорость и перцентили одним ответом.
fn tick_query(ctx: &Context<'_>) -> Outcome {
    let tick = ctx.plan.load_snapshot().tick;
    let target = 1000.0 / tick.rate;
    let status = if tick.frozen {
        "commands.tick.status.frozen"
    } else if tick.sprint {
        "commands.tick.status.sprinting"
    } else if tick.mspt_1m > target {
        "commands.tick.status.lagging"
    } else {
        "commands.tick.status.running"
    };
    let one = |value: f64| json!(format!("{value:.1}"));
    let rate = if tick.sprint {
        translate(
            "commands.tick.query.rate.sprinting",
            vec![one(tick.rate), one(tick.mspt_1m)],
        )
    } else {
        translate(
            "commands.tick.query.rate.running",
            vec![one(tick.rate), one(tick.mspt_1m), one(target)],
        )
    };
    let percentiles = translate(
        "commands.tick.query.percentiles",
        vec![
            one(tick.mspt_p50),
            one(tick.mspt_p95),
            one(tick.mspt_p99),
            json!(ctx.plan.tick_samples()),
        ],
    );
    report_lines(
        status,
        Vec::new(),
        tick.rate as i32,
        vec![rate, percentiles],
    )
}

/// `/tps` — короткий алиас `tick query` в прежнем формате для лаборатории.
pub(super) fn tps(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    Outcome::text(ctx.plan.tick_meter_line())
}

/// `/perf` и `/top`: неинтерактивный снимок нагрузки.
pub(super) fn top(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let section = input.word();
    let snapshot = ctx.plan.load_snapshot();
    Outcome::Feedback(crate::play::commands::perf::render(&snapshot, section))
}

/// `/version`.
pub(super) fn version(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    let (name, protocol) = ctx.plan.version();
    Outcome::text(format!(
        "This server is running Chunkwake on Minecraft {name} (protocol {protocol})"
    ))
}

/// `/difficulty <level>`: уровень приходит литералом дерева.
pub(super) fn difficulty(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let level = match call.path.first().map(String::as_str) {
        Some(token) => match difficulty_of(token) {
            Some(level) => level,
            None => return usage("/difficulty <peaceful|easy|normal|hard>"),
        },
        None => {
            let Some(token) = input.word() else {
                let current = match ctx.plan.difficulty() {
                    crate::survival::Difficulty::Peaceful => "peaceful",
                    crate::survival::Difficulty::Easy => "easy",
                    crate::survival::Difficulty::Normal => "normal",
                    crate::survival::Difficulty::Hard => "hard",
                };
                return report(
                    "commands.difficulty.query",
                    vec![translate(
                        &format!("options.difficulty.{current}"),
                        Vec::new(),
                    )],
                    i32::from(difficulty_of(current).unwrap_or(0)),
                );
            };
            match difficulty_of(token) {
                Some(level) => level,
                None => return usage("/difficulty <peaceful|easy|normal|hard|0-3>"),
            }
        }
    };
    let now = match ctx.plan.difficulty() {
        crate::survival::Difficulty::Peaceful => 0,
        crate::survival::Difficulty::Easy => 1,
        crate::survival::Difficulty::Normal => 2,
        crate::survival::Difficulty::Hard => 3,
    };
    if now == level {
        return failed("commands.difficulty.failure", vec![json!(name_of(level))]);
    }
    ctx.plan.set_difficulty(level, true);
    success(
        "commands.difficulty.success",
        vec![translate(
            &format!("options.difficulty.{}", name_of(level)),
            Vec::new(),
        )],
        0,
    )
}

fn difficulty_of(token: &str) -> Option<u8> {
    Some(match token {
        "peaceful" | "p" | "0" => 0,
        "easy" | "e" | "1" => 1,
        "normal" | "n" | "2" => 2,
        "hard" | "h" | "3" => 3,
        _ => return None,
    })
}

fn name_of(level: u8) -> &'static str {
    match level {
        0 => "peaceful",
        1 => "easy",
        2 => "normal",
        _ => "hard",
    }
}

/// `/setidletimeout <minutes>`.
pub(super) fn idle_timeout(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage("/setidletimeout <minutes>");
    };
    let Some(minutes) = token.parse::<i64>().ok().filter(|m| *m >= 0) else {
        return usage("/setidletimeout <minutes>");
    };
    ctx.vars().set_idle_timeout(minutes);
    Outcome::Feedback(translate(
        "commands.setidletimeout.success",
        vec![Value::from(minutes)],
    ))
}

/// `/stop`: сохранить мир и выйти.
pub(super) fn stop(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    ctx.plan.request_shutdown();
    Outcome::text("Stopping the server")
}

/// `/debug start|stop` — только сообщение, профилировщик отдельный этап.
pub(super) fn debug(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.first().map(String::as_str) {
        Some("start") => {
            ctx.plan.start_debug_profile();
            Outcome::text("Started debug profiling")
        }
        Some("stop") => {
            let Some(path) = ctx.plan.stop_debug_profile() else {
                return Outcome::text("Debug profiling is not running");
            };
            Outcome::text(format!(
                "Stopped debug profiling; profile at {}",
                path.display()
            ))
        }
        _ => usage("/debug start|stop"),
    }
}

/// `/jfr start|stop`: Java Flight Recorder во встроенной JVM.
pub(super) fn jfr(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.first().map(String::as_str) {
        Some("start") => {
            let result = ctx
                .plan
                .hooks()
                .ok_or_else(|| "Java runtime is not available".to_owned())
                .and_then(|hooks| hooks.jfr_start());
            match result {
                Ok(()) => Outcome::Feedback(translate("commands.jfr.started", Vec::new())),
                Err(_) => Outcome::Feedback(serde_json::json!({
                    "translate": "commands.jfr.start.failed",
                    "color": "red",
                })),
            }
        }
        Some("stop") => {
            let result = ctx
                .plan
                .hooks()
                .ok_or_else(|| "Java runtime is not available".to_owned())
                .and_then(|hooks| hooks.jfr_stop());
            match result {
                Ok(path) => Outcome::Feedback(serde_json::json!({
                    "translate": "commands.jfr.stopped",
                    "with": [{
                        "text": path,
                        "underlined": true,
                        "click_event": {"action": "copy_to_clipboard", "value": path},
                        "hover_event": {
                            "action": "show_text",
                            "value": {"translate": "chat.copy.click"}
                        }
                    }]
                })),
                Err(message) => Outcome::Feedback(serde_json::json!({
                    "translate": "commands.jfr.dump.failed",
                    "with": [message],
                    "color": "red",
                })),
            }
        }
        _ => usage("/jfr start|stop"),
    }
}

/// Узлы дерева служебных команд.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{ADMINS, EVERYONE, GAMEMASTERS, OWNERS, arg, int, word};

    vec![
        Spec::exec(
            "help",
            EVERYONE,
            help,
            vec![arg("command", EVERYONE, super::registry::greedy(), help)],
        ),
        Spec::exec(
            "list",
            EVERYONE,
            list,
            vec![Spec::literal_leaf("uuids", EVERYONE, list)],
        ),
        Spec::leaf("seed", GAMEMASTERS, seed),
        Spec::leaf("tps", EVERYONE, tps),
        Spec::exec(
            "top",
            GAMEMASTERS,
            top,
            vec![arg("section", GAMEMASTERS, word(), top)],
        ),
        super::time_cmd::spec(),
        Spec::exec(
            "difficulty",
            GAMEMASTERS,
            difficulty,
            ["peaceful", "easy", "normal", "hard"]
                .into_iter()
                .map(|name| Spec::literal_leaf(name, GAMEMASTERS, difficulty))
                .collect(),
        ),
        Spec::group(
            "tick",
            ADMINS,
            vec![
                Spec::literal_leaf("query", ADMINS, tick),
                Spec::group(
                    "rate",
                    ADMINS,
                    vec![Spec::arg_leaf(
                        "rate",
                        ADMINS,
                        super::registry::float(1.0, 10_000.0),
                        tick,
                    )],
                ),
                Spec::literal_leaf("freeze", ADMINS, tick),
                Spec::literal_leaf("unfreeze", ADMINS, tick),
                Spec::exec(
                    "step",
                    ADMINS,
                    tick,
                    vec![
                        Spec::arg_leaf("time", ADMINS, super::registry::time(1), tick),
                        Spec::literal_leaf("stop", ADMINS, tick),
                    ],
                ),
                Spec::group(
                    "sprint",
                    ADMINS,
                    vec![
                        Spec::literal_leaf("stop", ADMINS, tick),
                        Spec::arg_leaf("time", ADMINS, super::registry::time(1), tick),
                    ],
                ),
            ],
        ),
        Spec::group(
            "perf",
            OWNERS,
            vec![
                Spec::literal_leaf("start", OWNERS, perf_start),
                Spec::literal_leaf("stop", OWNERS, perf_stop),
            ],
        ),
        Spec::leaf("version", GAMEMASTERS, version),
        Spec::leaf("mspt", ADMINS, mspt),
        Spec::group(
            "setidletimeout",
            ADMINS,
            vec![arg("minutes", ADMINS, int(0, 1_000_000), idle_timeout)],
        ),
        Spec::leaf("stop", OWNERS, stop),
        Spec::group(
            "debug",
            ADMINS,
            vec![
                Spec::literal_leaf("start", ADMINS, debug),
                Spec::literal_leaf("stop", ADMINS, debug),
            ],
        ),
        Spec::group(
            "jfr",
            OWNERS,
            vec![
                Spec::literal_leaf("start", OWNERS, jfr),
                Spec::literal_leaf("stop", OWNERS, jfr),
            ],
        ),
    ]
}

/// `/perf start`: снимок нагрузки и запуск профиля тика.
/// `/mspt`: времена тиков как у Paper (avg/min/max для 5с, 10с, 1м).
fn mspt(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    Outcome::text(ctx.plan.tick_meter_line())
}

fn perf_start(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    let started = ctx.plan.start_debug_profile();
    let snapshot = crate::play::commands::perf::render_snapshot(ctx.plan);
    let note = if started {
        "Debug profiling started"
    } else {
        "Debug profiling is already running"
    };
    Outcome::Feedback(serde_json::json!({
        "text": format!("{note}\n"),
        "extra": [snapshot],
    }))
}

/// `/perf stop`: остановить профиль и отдать путь к файлу.
fn perf_stop(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    match ctx.plan.stop_debug_profile() {
        Some(path) => Outcome::text(format!("Stopped profiling; profile at {}", path.display())),
        None => Outcome::text("Debug profiling is not running"),
    }
}
