//! Администрирование: `/op`, `/deop`, `/kick`, `/whitelist`, `/ban`,
//! `/ban-ip`, `/banlist`, `/pardon`, `/pardon-ip`, `/save-all`, `/save-off`,
//! `/save-on`, `/publish`, `/unpublish`, `/transfer`, `/reload`.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, failed, report, report_lines, success, translate};
use super::entity::usage;
use super::state::{AccessList, canonical_ip};
use crate::live::Event;
use serde_json::{Value, json};

/// `/op <targets>`.
pub(super) fn op(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    set_op(ctx, call, true)
}

/// `/deop <targets>`.
pub(super) fn deop(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    set_op(ctx, call, false)
}

fn set_op(ctx: &Context<'_>, call: &Call<'_>, grant: bool) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage(if grant {
            "/op <targets>"
        } else {
            "/deop <targets>"
        });
    };
    let targets = match ctx.plan.command_targets_named(token) {
        Some(list) if !list.is_empty() => list,
        _ => return Outcome::Feedback(translate("argument.player.unknown", Vec::new())),
    };
    // Сообщение и обновление прав у клиента — в `op_command`: там же запись
    // `ops.json` и рассылка нового дерева команд.
    let mut changed = Vec::new();
    for target in &targets {
        let msg = ctx.plan.op_command(&target.name, grant);
        if msg.get("translate").and_then(|v| v.as_str())
            == Some(if grant {
                "commands.op.success"
            } else {
                "commands.deop.success"
            })
        {
            changed.push(target.name.clone());
        }
    }
    if changed.is_empty() {
        let key = if grant {
            "commands.op.failed"
        } else {
            "commands.deop.failed"
        };
        return Outcome::Feedback(translate(key, Vec::new()));
    }
    let key = if grant {
        "commands.op.success"
    } else {
        "commands.deop.success"
    };
    Outcome::Feedback(translate(key, vec![json!({"text": changed.join(", ")})]))
}

/// `/kick <targets> [reason]`.
pub(super) fn kick(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage("/kick <targets> [reason]");
    };
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    // `KickCommand`: без причины — `multiplayer.disconnect.kicked`.
    let text = args::message(input.rest());
    let reason = if text.is_empty() {
        json!({"translate": "multiplayer.disconnect.kicked"})
    } else {
        json!({"text": text})
    };
    for target in &targets {
        ctx.plan.kick(target.uuid, &reason.to_string(), "KICKED");
    }
    Outcome::Feedback(translate(
        "commands.kick.success",
        vec![
            json!({"text": targets
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
                .join(", ")}),
            reason,
        ],
    ))
}

/// `/whitelist <add|remove|list|reload|on|off>`: подкоманда — литерал дерева,
/// поэтому берётся из [`Call::path`].
pub(super) fn whitelist(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(sub) = call.path.first().map(String::as_str) else {
        return usage("/whitelist <add|remove|list|reload|on|off>");
    };
    match sub {
        "add" | "remove" => {
            let Some(name) = input.word() else {
                return usage("/whitelist <add|remove> <player>");
            };
            let added = sub == "add";
            if !ctx.plan.set_whitelisted(name, added) {
                let key = if added {
                    "commands.whitelist.add.failed"
                } else {
                    "commands.whitelist.remove.failed"
                };
                return failed(key, Vec::new());
            }
            let key = if added {
                "commands.whitelist.add.success"
            } else {
                "commands.whitelist.remove.success"
            };
            success(key, vec![json!({"text": name})], 1)
        }
        "list" => {
            let access = ctx.vars().access();
            let count = access.whitelist.len();
            if count == 0 {
                return report("commands.whitelist.none", Vec::new(), 0);
            }
            report(
                "commands.whitelist.list",
                vec![
                    Value::from(count),
                    json!({"text": access.whitelist.join(", ")}),
                ],
                count as i32,
            )
        }
        "reload" => {
            ctx.plan.reload_whitelist();
            success("commands.whitelist.reloaded", Vec::new(), 1)
        }
        "on" | "off" => {
            let on = sub == "on";
            if ctx.plan.whitelist_enabled() == on {
                let key = if on {
                    "commands.whitelist.alreadyOn"
                } else {
                    "commands.whitelist.alreadyOff"
                };
                return failed(key, Vec::new());
            }
            ctx.plan.set_whitelist_enabled(on);
            let key = if on {
                "commands.whitelist.enabled"
            } else {
                "commands.whitelist.disabled"
            };
            success(key, Vec::new(), 1)
        }
        _ => usage("/whitelist <add|remove|list|reload|on|off>"),
    }
}

/// `/ban`, `/ban-ip`.
pub(super) fn ban(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    ban_common(ctx, call, AccessList::BannedPlayers)
}

/// `/ban-ip`.
pub(super) fn ban_ip(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    ban_common(ctx, call, AccessList::BannedIps)
}

fn ban_common(ctx: &Context<'_>, call: &Call<'_>, list: AccessList) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage("/ban <target> [reason]");
    };
    let reason = args::message(input.rest());
    let target = if list == AccessList::BannedIps {
        // Как ваниль: `/ban-ip` принимает адрес или *онлайн-игрока*. Офлайн
        // ник в ванили не превращается в адрес, и наша карта известных IP
        // не должна делать команду шире ванильной.
        if name.parse::<std::net::IpAddr>().is_err()
            && ctx.plan.command_targets_named(name).is_none()
        {
            return failed("commands.banip.invalid", Vec::new());
        }
        let Some(ip) = resolve_ip(ctx.vars(), name) else {
            return failed("commands.banip.invalid", Vec::new());
        };
        ip
    } else {
        name.to_owned()
    };
    let changed = ctx.vars().update_access_reason(
        list,
        &target,
        Some(true),
        (!reason.is_empty()).then_some(reason.as_str()),
    );
    if !changed {
        let key = if list == AccessList::BannedIps {
            "commands.banip.failed"
        } else {
            "commands.ban.failed"
        };
        return failed(key, Vec::new());
    }
    // Кикаем забаненного игрока, как ванила: `multiplayer.disconnect.banned`
    // (`ip_banned` для `/ban-ip`), причина бана в сообщение не идёт.
    let (key, cause) = if list == AccessList::BannedIps {
        ("multiplayer.disconnect.ip_banned", "IP_BANNED")
    } else {
        ("multiplayer.disconnect.banned", "BANNED")
    };
    let message = json!({"translate": key}).to_string();
    let mut targets = ctx.plan.command_targets_named(name).unwrap_or_default();
    if list == AccessList::BannedIps
        && let Ok(ip) = target.parse::<std::net::IpAddr>()
    {
        // `/ban-ip <адрес>` выгоняет всех, кто сидит на нём, а не только
        // игрока с ником, совпавшим с аргументом (у адреса ника нет).
        for known in ctx.vars().names_with_ip(ip) {
            if let Some(more) = ctx.plan.command_targets_named(&known) {
                targets.extend(more);
            }
        }
    }
    let mut kicked = std::collections::HashSet::new();
    let mut names = Vec::new();
    for target in &targets {
        if kicked.insert(target.uuid) {
            names.push(target.name.clone());
            ctx.plan.kick(target.uuid, &message, cause);
        }
    }
    // `BanPlayerCommands`/`BanIpCommands`: причина — своя или стандартная.
    let why = if reason.is_empty() {
        json!({"translate": "multiplayer.disconnect.banned.reason.default"})
    } else {
        json!({"text": reason})
    };
    if list != AccessList::BannedIps {
        return success(
            "commands.ban.success",
            vec![json!({"text": target}), why],
            1,
        );
    }
    let shown = success(
        "commands.banip.success",
        vec![json!({"text": target}), why],
        names.len() as i32,
    );
    if !names.is_empty()
        && let Some(viewer) = call.source.uuid
    {
        let info = translate(
            "commands.banip.info",
            vec![json!(names.len()), json!({"text": names.join(", ")})],
        );
        ctx.plan.send_json(viewer, &info.to_string());
    }
    shown
}

/// `/ban-ip <игрок|адрес>`: ник превращается в последний известный адрес,
/// адрес — в канонический вид без IPv4-mapped IPv6.
fn resolve_ip(vars: &super::state::ServerVars, name: &str) -> Option<String> {
    if let Ok(ip) = name.parse::<std::net::IpAddr>() {
        return Some(canonical_ip(ip).to_string());
    }
    vars.known_ip(name).map(|ip| ip.to_string())
}

/// `/banlist [players|ips]`: подкоманда — литерал дерева, поэтому берётся из
/// [`Call::path`].
pub(super) fn banlist(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let only = call
        .path
        .first()
        .map(String::as_str)
        .or_else(|| input.word());
    let access = ctx.vars().access();
    // Без уточнения — и игроки, и адреса.
    let mut entries: Vec<(bool, &String)> = Vec::new();
    if only != Some("ips") {
        entries.extend(access.banned_players.iter().map(|name| (false, name)));
    }
    if only != Some("players") {
        entries.extend(access.banned_ips.iter().map(|ip| (true, ip)));
    }
    if entries.is_empty() {
        return report("commands.banlist.none", Vec::new(), 0);
    }
    let count = entries.len();
    let lines = entries
        .into_iter()
        .map(|(ips, name)| {
            let (source, reason) = ctx
                .vars()
                .ban_details(ips, name)
                .unwrap_or_else(|| ("Server".into(), "Banned by an operator.".into()));
            translate(
                "commands.banlist.entry",
                vec![
                    json!({"text": name}),
                    json!({"text": source}),
                    json!({"text": reason}),
                ],
            )
        })
        .collect();
    report_lines(
        "commands.banlist.list",
        vec![Value::from(count)],
        count as i32,
        lines,
    )
}

/// `/pardon`, `/pardon-ip`.
pub(super) fn pardon(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    pardon_common(ctx, call, AccessList::BannedPlayers)
}

/// `/pardon-ip`.
pub(super) fn pardon_ip(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    pardon_common(ctx, call, AccessList::BannedIps)
}

fn pardon_common(ctx: &Context<'_>, call: &Call<'_>, list: AccessList) -> Outcome {
    let mut input = call.t();
    let Some(name) = input.word() else {
        return usage("/pardon <name>");
    };
    let target = if list == AccessList::BannedIps {
        // `/pardon-ip` в ванили принимает только адрес, не ник.
        let Ok(ip) = name.parse::<std::net::IpAddr>() else {
            return failed("commands.pardonip.invalid", Vec::new());
        };
        canonical_ip(ip).to_string()
    } else {
        name.to_owned()
    };
    let changed = ctx.vars().update_access(list, &target, Some(false));
    let (done, not) = if list == AccessList::BannedIps {
        ("commands.pardonip.success", "commands.pardonip.failed")
    } else {
        ("commands.pardon.success", "commands.pardon.failed")
    };
    if !changed {
        return failed(not, Vec::new());
    }
    success(done, vec![json!({"text": target})], 1)
}

/// `/save-all [flush]`.
pub(super) fn save_all(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    // Ванильный `/save-all` блокируется до записи; `flush` лишь отключает
    // фоновую очередь в vanilla, у нас сейв и так синхронный.
    match ctx.plan.save_now() {
        Some(Ok(_)) | None => Outcome::Feedback(translate("commands.save.success", Vec::new())),
        Some(Err(e)) => Outcome::error(e),
    }
}

/// `/save-off`.
pub(super) fn save_off(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    ctx.vars().set_saving(false);
    Outcome::Feedback(translate("commands.save.disabled", Vec::new()))
}

/// `/save-on`.
pub(super) fn save_on(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    ctx.vars().set_saving(true);
    Outcome::Feedback(translate("commands.save.enabled", Vec::new()))
}

/// `/publish [port]`.
pub(super) fn publish(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let port = input
        .word()
        .and_then(|t| args::int(t, 1, 65_535))
        .unwrap_or(25565);
    if let Some(current) = ctx.vars().published() {
        return failed(
            "commands.publish.alreadyPublished",
            vec![Value::from(current)],
        );
    }
    ctx.vars().set_published(Some(port as u16));
    success("commands.publish.started", vec![Value::from(port)], port)
}

/// `/unpublish`.
pub(super) fn unpublish(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    if ctx.vars().published().is_none() {
        return failed("commands.unpublish.notPublished", Vec::new());
    }
    ctx.vars().set_published(None);
    success("commands.unpublish.success", Vec::new(), 1)
}

/// `/transfer <host> [<port>] [<players>]`.
pub(super) fn transfer(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(host) = input.word() else {
        return usage("/transfer <host> [<port>] [<players>]");
    };
    let port = input
        .word()
        .and_then(|t| args::int(t, 1, 65_535))
        .unwrap_or(25565);
    let token = input.word().unwrap_or("@a");
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    if targets.is_empty() {
        return failed("commands.transfer.error.no_players", Vec::new());
    }
    for target in &targets {
        ctx.plan.transfer(target.uuid, host, port as u16);
    }
    let single = targets.len() == 1;
    let (key, who) = if single {
        (
            "commands.transfer.success.single",
            json!({"text": targets[0].name}),
        )
    } else {
        (
            "commands.transfer.success.multiple",
            Value::from(targets.len()),
        )
    };
    success(
        key,
        vec![who, json!({"text": host}), Value::from(port)],
        targets.len() as i32,
    )
}

/// `/reload`: перечитать `ops.json`, белый список и правила с диска.
pub(super) fn reload(ctx: &Context<'_>, _call: &Call<'_>) -> Outcome {
    ctx.plan.reload_configuration();
    ctx.plan
        .notify_event(Event::ResourcesReloaded, uuid::Uuid::nil(), || {
            "COMMAND".into()
        });
    Outcome::Feedback(translate("commands.reload.success", Vec::new()))
}

/// Узлы дерева административных команд: форма сверена с ванильным
/// `commands.json` 26.3.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{ADMINS, OWNERS, ent, game_profile, message, word};

    // `/op`, `/deop`, `/pardon`: цель — `minecraft:game_profile` (имя игрока,
    // в том числе офлайн).
    let profile = |name: &str, handler: super::dispatch::Handler| {
        Spec::group(
            name,
            ADMINS,
            vec![Spec::arg_leaf("targets", ADMINS, game_profile(), handler)],
        )
    };
    vec![
        profile("op", op),
        profile("deop", deop),
        Spec::group(
            "kick",
            ADMINS,
            vec![
                Spec::arg_leaf("targets", ADMINS, ent(true, false), kick)
                    .with_children(vec![Spec::arg_leaf("reason", ADMINS, message(), kick)]),
            ],
        ),
        Spec::group(
            "whitelist",
            ADMINS,
            vec![
                Spec::group(
                    "add",
                    ADMINS,
                    vec![Spec::arg_leaf("targets", ADMINS, game_profile(), whitelist)],
                ),
                Spec::literal_leaf("list", ADMINS, whitelist),
                Spec::literal_leaf("off", ADMINS, whitelist),
                Spec::literal_leaf("on", ADMINS, whitelist),
                Spec::literal_leaf("reload", ADMINS, whitelist),
                Spec::group(
                    "remove",
                    ADMINS,
                    vec![Spec::arg_leaf("targets", ADMINS, game_profile(), whitelist)],
                ),
            ],
        ),
        Spec::group(
            "ban",
            ADMINS,
            vec![
                Spec::arg_leaf("targets", ADMINS, game_profile(), ban)
                    .with_children(vec![Spec::arg_leaf("reason", ADMINS, message(), ban)]),
            ],
        ),
        Spec::group(
            "ban-ip",
            ADMINS,
            vec![
                args_group("target", ADMINS, word(), ban_ip).with_children(vec![Spec::arg_leaf(
                    "reason",
                    ADMINS,
                    message(),
                    ban_ip,
                )]),
            ],
        ),
        Spec::exec(
            "banlist",
            ADMINS,
            banlist,
            vec![
                Spec::literal_leaf("ips", ADMINS, banlist),
                Spec::literal_leaf("players", ADMINS, banlist),
            ],
        ),
        profile("pardon", pardon),
        Spec::group(
            "pardon-ip",
            ADMINS,
            vec![Spec::arg_leaf("target", ADMINS, word(), pardon_ip)],
        ),
        Spec::exec(
            "save-all",
            OWNERS,
            save_all,
            vec![Spec::literal_leaf("flush", OWNERS, save_all)],
        ),
        Spec::leaf("save-off", OWNERS, save_off),
        Spec::leaf("save-on", OWNERS, save_on),
        Spec::exec(
            "publish",
            OWNERS,
            publish,
            vec![Spec::arg_leaf(
                "port",
                OWNERS,
                super::registry::int(1, 65_535),
                publish,
            )],
        ),
        Spec::leaf("unpublish", OWNERS, unpublish),
        Spec::group(
            "transfer",
            ADMINS,
            vec![
                args_group("hostname", ADMINS, word(), transfer).with_children(vec![
                    args_group("port", ADMINS, super::registry::int(1, 65_535), transfer)
                        .with_children(vec![Spec::arg_leaf(
                            "players",
                            ADMINS,
                            ent(true, false),
                            transfer,
                        )]),
                ]),
            ],
        ),
        Spec::leaf("reload", super::registry::GAMEMASTERS, reload),
    ]
}

/// Узел-аргумент с обработчиком, чьи дети подключаются отдельно.
fn args_group(
    name: &str,
    level: i32,
    parser: chunkwake_protocol::text::Parser,
    handler: super::dispatch::Handler,
) -> super::dispatch::Spec {
    super::dispatch::Spec::arg(name, level, parser, Vec::new()).with_handler(handler)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_ip_uses_last_login_and_canonical_address() {
        let vars = super::super::state::ServerVars::ephemeral();
        vars.ensure_known_ip("Steve", "203.0.113.7".parse().unwrap());
        assert_eq!(resolve_ip(&vars, "steve"), Some("203.0.113.7".into()));
        assert_eq!(
            resolve_ip(&vars, "::ffff:203.0.113.7"),
            Some("203.0.113.7".into())
        );
        assert_eq!(resolve_ip(&vars, "unknown"), None);
    }
}
