//! Подсказки, которые знает только сервер (`SuggestionProviders.serverOnly`).
//!
//! Клиент подсказывает литералы и синхронизированные реестры сам. Метки
//! времени, полоски боссов, функции, теги, рецепты и прочее состояние сервера
//! он спрашивает пакетом `command_suggestion`: у таких аргументов в дереве
//! стоит `ask_server`. Реестры, которых у клиента нет (достижения, таблицы
//! лута, структуры), он спрашивает и без пометки.

use super::dispatch::{Source, Spec, Tree};
use super::{Context, datapack, test_cmd};
use crate::play::PlayPlan;
use crate::play::clocks::{self, CLOCKS, OVERWORLD, THE_END};
use crate::play::commands::scoreboard::Criterion;
use chunkwake_protocol::text::{Parser, StringMode};
use std::path::Path;

/// Откуда берутся варианты аргумента.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Provider {
    TimeMarkers,
    Timelines,
    /// Имена игроков и селекторы.
    ScoreHolders,
    /// Цели-триггеры, открытые исполнителю.
    Triggers,
    /// Цели-триггеры, которые ещё можно открыть.
    LockedTriggers,
    Storages,
    BossBars,
    Stopwatches,
    Functions,
    Scheduled,
    PacksOn,
    PacksOff,
    Ops,
    NotOps,
    Banned,
    BannedIps,
    Whitelisted,
    NotWhitelisted,
    Templates,
    Sequences,
    Recipes,
    Criteria,
    Modifiers,
    EntityTags,
    Tests,
    Advancements,
    /// Структуры; `true` — вместе с `#тегами`.
    Structures(bool),
    /// Файлы датапаков из папки реестра.
    Files(&'static str),
}

/// Источник вариантов по пути в дереве и типу аргумента.
fn provider(path: &[&str], parser: &Parser) -> Option<Provider> {
    use Provider as P;
    // Сначала то, что ясно из места в дереве.
    let by_path = match path {
        ["time", .., "timemarker"] => Some(P::TimeMarkers),
        ["time", .., "timeline"] => Some(P::Timelines),
        ["trigger", "objective"] => Some(P::Triggers),
        ["scoreboard", "players", "enable", "targets", "objective"] => Some(P::LockedTriggers),
        ["bossbar", "get" | "remove" | "set", "id"] | ["execute", .., "bossbar", "id"] => {
            Some(P::BossBars)
        }
        ["stopwatch", "query" | "remove" | "restart", "id"]
        | ["execute", .., "stopwatch", "id"] => Some(P::Stopwatches),
        [.., "storage", _] => Some(P::Storages),
        ["schedule", "clear", "function"] => Some(P::Scheduled),
        ["datapack", "enable", "name"] => Some(P::PacksOff),
        ["datapack", "disable", "name"] | ["datapack", .., "existing"] => Some(P::PacksOn),
        ["op", "targets"] => Some(P::NotOps),
        ["deop", "targets"] => Some(P::Ops),
        ["pardon", "targets"] => Some(P::Banned),
        ["pardon-ip", "target"] => Some(P::BannedIps),
        ["whitelist", "add", "targets"] => Some(P::NotWhitelisted),
        ["whitelist", "remove", "targets"] => Some(P::Whitelisted),
        ["place", "template", "template"] => Some(P::Templates),
        ["random", .., "sequence"] => Some(P::Sequences),
        ["advancement", .., "criterion"] => Some(P::Criteria),
        ["attribute", .., "modifier", "remove", "id"]
        | ["attribute", .., "modifier", "value", "get", "id"] => Some(P::Modifiers),
        ["tag", "targets", "remove", "name"] => Some(P::EntityTags),
        _ => None,
    };
    by_path.or(match parser {
        Parser::ScoreHolder { .. } => Some(P::ScoreHolders),
        Parser::Function => Some(P::Functions),
        Parser::ResourceSelector(_) => Some(P::Tests),
        Parser::Resource("minecraft:recipe") => Some(P::Recipes),
        Parser::Resource("minecraft:advancement") => Some(P::Advancements),
        Parser::Resource("minecraft:worldgen/structure") => Some(P::Structures(false)),
        Parser::ResourceOrTag("minecraft:worldgen/structure") => Some(P::Structures(true)),
        Parser::Resource("minecraft:worldgen/template_pool") => {
            Some(P::Files("worldgen/template_pool"))
        }
        Parser::Feature => Some(P::Files("worldgen/feature")),
        Parser::Loot("minecraft:loot_table", _) => Some(P::Files("loot_table")),
        Parser::Loot("minecraft:loot_predicate", _) => Some(P::Files("predicate")),
        Parser::Loot("minecraft:loot_modifier", _) => Some(P::Files("item_modifier")),
        Parser::Loot("minecraft:slot_source", _) => Some(P::Files("slot_source")),
        _ => None,
    })
}

/// Стоит ли у аргумента `ask_server` в ванильном дереве. Остальных наших
/// источников клиент спрашивает и так: их реестров у него нет.
pub(super) fn asks_server(path: &[&str], parser: &Parser) -> bool {
    use Provider as P;
    provider(path, parser)
        .is_some_and(|p| !matches!(p, P::Advancements | P::Structures(_) | P::Files(_)))
}

/// Незаконченный аргумент под курсором.
struct Ask<'t, 'l> {
    provider: Provider,
    prefix: &'l str,
    /// Уже набранные аргументы: имя узла и текст.
    args: Vec<(&'t str, &'l str)>,
}

impl<'l> Ask<'_, 'l> {
    fn arg(&self, name: &str) -> Option<&'l str> {
        let found = self.args.iter().rev().find(|(known, _)| *known == name);
        found.map(|(_, value)| *value)
    }
}

/// Обход дерева по набранной строке: литералы и аргументы под курсором.
struct Walk<'t, 'l> {
    tree: &'t Tree,
    level: i32,
    path: Vec<&'t str>,
    args: Vec<(&'t str, &'l str)>,
    literals: Vec<String>,
    asks: Vec<Ask<'t, 'l>>,
}

impl<'t, 'l> Walk<'t, 'l> {
    fn new(tree: &'t Tree, line: &'l str, level: i32) -> Self {
        let mut walk = Self {
            tree,
            level,
            path: Vec::new(),
            args: Vec::new(),
            literals: Vec::new(),
            asks: Vec::new(),
        };
        walk.nodes(tree.specs(), line);
        walk.literals.sort();
        walk.literals.dedup();
        walk
    }

    fn nodes(&mut self, nodes: &'t [Spec], rest: &'l str) {
        let level = self.level;
        let seen = nodes.iter().filter(move |node| level >= node.level);
        // `CommandNode.getRelevantNodes`: совпавший литерал важнее аргументов.
        if let Some((word, tail)) = rest.split_once(char::is_whitespace)
            && let Some(node) = seen
                .clone()
                .find(|node| node.parser.is_none() && node.name == word)
        {
            self.descend(node, tail);
            return;
        }
        for node in seen {
            let Some(parser) = &node.parser else {
                if node.name.starts_with(rest) {
                    self.literals.push(node.name.clone());
                }
                continue;
            };
            match argument_end(parser, rest) {
                Some(end) => {
                    self.args.push((&node.name, &rest[..end]));
                    let tail = &rest[end..];
                    let gap = tail.chars().next().map_or(0, char::len_utf8);
                    self.descend(node, &tail[gap..]);
                    self.args.pop();
                }
                None => {
                    self.path.push(&node.name);
                    if let Some(provider) = provider(&self.path, parser) {
                        self.asks.push(Ask {
                            provider,
                            prefix: rest,
                            args: self.args.clone(),
                        });
                    }
                    self.path.pop();
                }
            }
        }
    }

    fn descend(&mut self, node: &'t Spec, rest: &'l str) {
        let outer = self.path.clone();
        self.path.push(&node.name);
        let mut target = node;
        // Алиас или следующая стадия `/execute`: путь считается от цели.
        for _ in 0..4 {
            let next = target.redirect.as_deref();
            let Some(next) = next.and_then(|name| self.tree.spec(name)) else {
                break;
            };
            target = next;
            self.path = vec![&target.name];
        }
        // `/execute … run`, `/return run`: дальше любая команда.
        let any = !outer.is_empty() && target.name == "run" && target.children.is_empty();
        if any {
            self.path.clear();
            self.nodes(self.tree.specs(), rest);
        } else {
            self.nodes(&target.children, rest);
        }
        self.path = outer;
    }
}

/// Конец аргумента в строке; `None` — курсор ещё внутри него.
fn argument_end(parser: &Parser, text: &str) -> Option<usize> {
    let words = match parser {
        Parser::BlockPos | Parser::Vec3(_) => 3,
        Parser::ColumnPos | Parser::Vec2(_) | Parser::Rotation => 2,
        Parser::Message | Parser::String(StringMode::Greedy) => return None,
        _ => 1,
    };
    let mut left = words;
    let (mut depth, mut quote, mut escaped, mut start) = (0usize, None, false, true);
    for (at, c) in text.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' if start || depth > 0 => quote = Some(c),
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.saturating_sub(1),
            _ if c.is_whitespace() && depth == 0 => {
                left -= 1;
                if left == 0 {
                    return Some(at);
                }
                start = true;
                continue;
            }
            _ => {}
        }
        start = false;
    }
    None
}

/// `SuggestionContext.matchesSubStr`: начало имени или любой его части.
fn matches_part(typed: &str, name: &str) -> bool {
    let mut at = 0;
    loop {
        if name[at..].starts_with(typed) {
            return true;
        }
        match name[at..].find(['.', '_', '/']) {
            Some(gap) => at += gap + 1,
            None => return false,
        }
    }
}

/// `SuggestionContext.filterResources`: без двоеточия совпасть может и
/// пространство имён, и путь.
fn matches_id(typed: &str, id: &str) -> bool {
    if typed.contains(':') {
        return matches_part(typed, id);
    }
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    matches_part(typed, namespace) || matches_part(typed, path)
}

/// Подходит ли `#тег`: решётку можно не набирать, пока строка пуста.
fn matches_tagged(typed: &str, name: &str) -> bool {
    match name.strip_prefix('#') {
        Some(id) if !typed.is_empty() => typed
            .strip_prefix('#')
            .is_some_and(|typed| matches_id(typed, id)),
        Some(_) => true,
        None => matches_id(typed, name),
    }
}

/// Литералы дерева под курсором.
pub(super) fn literals(tree: &Tree, line: &str, level: i32) -> Vec<String> {
    Walk::new(tree, line.trim_start(), level).literals
}

/// Литералы и ответы на аргументы `ask_server`.
pub(super) fn complete(plan: &PlayPlan, tree: &Tree, source: &Source, line: &str) -> Vec<String> {
    let walk = Walk::new(tree, line.trim_start(), source.level);
    let mut out = walk.literals;
    if !walk.asks.is_empty() {
        plan.with_source_dim(source, || {
            for ask in &walk.asks {
                answer(plan, source, ask, &mut out);
            }
        });
        out.sort();
        out.dedup();
    }
    out
}

/// Подходит ли вариант к набранному.
type Fits = fn(&str, &str) -> bool;

fn answer(plan: &PlayPlan, source: &Source, ask: &Ask<'_, '_>, out: &mut Vec<String>) {
    use Provider as P;
    let typed = ask.prefix.to_lowercase();
    let (values, fits): (Vec<String>, Fits) = match ask.provider {
        P::TimeMarkers => (clock_names(plan, ask, clocks::marker_names), matches_id),
        P::Timelines => (clock_names(plan, ask, clocks::timeline_names), matches_id),
        P::ScoreHolders => (score_holders(plan, source, ask.prefix), matches_part),
        P::Triggers | P::LockedTriggers => (triggers(plan, source, ask), matches_part),
        P::Storages => (storages(plan), matches_id),
        P::BossBars => (
            plan.boss_bars.lock().unwrap().keys().cloned().collect(),
            matches_id,
        ),
        P::Stopwatches => (
            plan.stopwatches.lock().unwrap().keys().cloned().collect(),
            matches_id,
        ),
        P::Functions => (functions(plan), matches_tagged),
        P::Scheduled => {
            let queue = plan.scheduled_functions.lock().unwrap();
            (queue.iter().map(|f| f.name.clone()).collect(), matches_id)
        }
        P::PacksOn => (datapack::names(plan, true), matches_part),
        P::PacksOff => (datapack::names(plan, false), matches_part),
        P::Ops => (
            plan.ops.get().map(|ops| ops.names()).unwrap_or_default(),
            matches_part,
        ),
        P::NotOps => (
            online(plan, |uuid, _| plan.op_level(uuid) == 0),
            matches_part,
        ),
        P::Banned => (plan.vars.access().banned_players, matches_part),
        P::BannedIps => (plan.vars.access().banned_ips, matches_part),
        P::Whitelisted => (plan.vars.access().whitelist, matches_part),
        P::NotWhitelisted => {
            let listed = plan.vars.access().whitelist;
            let free = |name: &str| !listed.iter().any(|l| l.eq_ignore_ascii_case(name));
            (online(plan, |_, name| free(name)), matches_part)
        }
        P::Templates => (files(plan, "structure", "nbt"), matches_id),
        P::Sequences => (
            plan.random_seq.lock().unwrap().keys().cloned().collect(),
            matches_part,
        ),
        P::Recipes => (
            plan.recipe_book_ids().into_iter().map(full_id).collect(),
            matches_id,
        ),
        P::Criteria => {
            let id = ask.arg("advancement").map(super::args::resource_name);
            (
                id.map(|id| plan.advancement_criteria(id.trim_start_matches("minecraft:")))
                    .unwrap_or_default(),
                matches_part,
            )
        }
        P::Modifiers => (modifiers(plan, source, ask), matches_id),
        P::EntityTags => {
            let targets = select(plan, source, ask.arg("targets"));
            (
                targets.into_iter().flat_map(|t| t.tags).collect(),
                matches_part,
            )
        }
        P::Tests => (test_cmd::names(plan), matches_id),
        P::Advancements => (
            plan.advancement_ids().into_iter().map(full_id).collect(),
            matches_id,
        ),
        P::Structures(tags) => (
            plan.structure_names
                .iter()
                .filter(|name| tags || !name.starts_with('#'))
                .cloned()
                .collect(),
            matches_tagged,
        ),
        P::Files(folder) => (files(plan, folder, "json"), matches_id),
    };
    // Набранное целиком не подсказывается (`SuggestionsBuilder.suggest`).
    out.extend(
        values
            .into_iter()
            .filter(|value| fits(&typed, &value.to_lowercase()) && value != ask.prefix),
    );
}

fn full_id(id: String) -> String {
    if id.contains(':') {
        id
    } else {
        format!("minecraft:{id}")
    }
}

/// Часы из `of <clock>`, иначе часы измерения игрока.
fn clock_names(
    plan: &PlayPlan,
    ask: &Ask<'_, '_>,
    names: fn(usize) -> Vec<&'static str>,
) -> Vec<String> {
    let clock = match ask.arg("clock").map(super::args::resource_name) {
        Some(name) => CLOCKS.iter().position(|known| *known == name),
        None => match plan.active_dimension().key() {
            "minecraft:overworld" => Some(OVERWORLD),
            "minecraft:the_end" => Some(THE_END),
            _ => None,
        },
    };
    let names = clock.map(names).unwrap_or_default();
    names.into_iter().map(str::to_owned).collect()
}

fn online(plan: &PlayPlan, keep: impl Fn(uuid::Uuid, &str) -> bool) -> Vec<String> {
    let players: Vec<(uuid::Uuid, String)> = {
        let players = plan.hub.players.lock().unwrap();
        players
            .iter()
            .map(|(uuid, p)| (*uuid, p.entry.name.clone()))
            .collect()
    };
    players
        .into_iter()
        .filter(|(uuid, name)| keep(*uuid, name))
        .map(|(_, name)| name)
        .collect()
}

/// `ScoreHolderArgument.SUGGEST_SCORE_HOLDERS`: игроки, а оператору и селекторы.
fn score_holders(plan: &PlayPlan, source: &Source, typed: &str) -> Vec<String> {
    const SELECTORS: [&str; 6] = ["@a", "@e", "@n", "@p", "@r", "@s"];
    let mut out = online(plan, |_, _| true);
    if source.level >= super::registry::GAMEMASTERS {
        if SELECTORS.contains(&typed) {
            return vec![format!("{typed}[")];
        }
        out.extend(SELECTORS.map(str::to_owned));
    }
    out
}

fn select(plan: &PlayPlan, source: &Source, token: Option<&str>) -> Vec<super::selector::Target> {
    token
        .and_then(|token| Context::new(plan).select_any(source, token, true).ok())
        .unwrap_or_default()
}

fn triggers(plan: &PlayPlan, source: &Source, ask: &Ask<'_, '_>) -> Vec<String> {
    let locked = ask.provider == Provider::LockedTriggers;
    let everyone = locked && ask.arg("targets") == Some("*");
    let mut holders: Vec<String> = if !locked {
        // У консоли своего счёта нет.
        source
            .uuid
            .map(|_| source.name.clone())
            .into_iter()
            .collect()
    } else {
        match ask.arg("targets") {
            Some(token) if token.starts_with('@') => select(plan, source, Some(token))
                .iter()
                .map(|target| plan.holder_of(target))
                .collect(),
            Some("*") | None => Vec::new(),
            Some(name) => vec![name.to_owned()],
        }
    };
    let board = plan.scoreboard.lock().unwrap();
    if everyone {
        let known = board.scores.values().flat_map(|scores| scores.keys());
        holders.extend(known.cloned());
    }
    board
        .objectives
        .values()
        .filter(|objective| objective.criterion == Criterion::Trigger)
        .filter(|objective| {
            holders.iter().any(|holder| {
                let key = (holder.clone(), objective.name.clone());
                board.primed.contains(&key) != locked
            })
        })
        .map(|objective| objective.name.clone())
        .collect()
}

/// `CommandStorage.keys`: только то, что уже трогали в этом запуске.
fn storages(plan: &PlayPlan) -> Vec<String> {
    let map = plan.command_storage.lock().unwrap();
    let filled = map.iter().filter(|(_, root)| !root.is_empty());
    filled.map(|(id, _)| id.clone()).collect()
}

fn modifiers(plan: &PlayPlan, source: &Source, ask: &Ask<'_, '_>) -> Vec<String> {
    let Some(attribute) = ask.arg("attribute").map(super::args::resource_name) else {
        return Vec::new();
    };
    select(plan, source, ask.arg("target"))
        .iter()
        .flat_map(|target| super::attribute::modifier_ids(plan, target, &attribute))
        .collect()
}

/// Функции и `#теги` функций датапаков.
fn functions(plan: &PlayPlan) -> Vec<String> {
    let Some(dir) = plan.world_dir.as_deref() else {
        return Vec::new();
    };
    let root = dir.join(".chunkwake-datapack-data");
    let mut out = Vec::new();
    list_files(&root, "function", "mcfunction", &mut out);
    let mut tags = Vec::new();
    list_files(&root, "tags/function", "json", &mut tags);
    out.extend(tags.into_iter().map(|tag| format!("#{tag}")));
    out
}

/// Имена файлов реестра: датапаки мира и ванильные данные.
///
/// Ванильный каталог не меняется, поэтому читается один раз: таблиц лута больше
/// тысячи, а клиент спрашивает на каждое нажатие.
fn files(plan: &PlayPlan, folder: &'static str, ext: &str) -> Vec<String> {
    let mut out = {
        let mut cache = plan.data_names.lock().unwrap();
        let names = cache.entry(folder).or_insert_with(|| {
            let mut names = Vec::new();
            list_files(&plan.survival.data_dir, folder, ext, &mut names);
            names
        });
        names.clone()
    };
    if let Some(dir) = plan.world_dir.as_deref() {
        list_files(&dir.join(".chunkwake-datapack-data"), folder, ext, &mut out);
    }
    out
}

/// `data/<namespace>/<folder>/**.<ext>` как `namespace:path`.
fn list_files(root: &Path, folder: &str, ext: &str, out: &mut Vec<String>) {
    let Ok(spaces) = std::fs::read_dir(root.join("data")) else {
        return;
    };
    for space in spaces.flatten() {
        if let Some(namespace) = space.file_name().to_str() {
            let prefix = format!("{namespace}:");
            walk_files(&space.path().join(folder), &prefix, ext, out);
        }
    }
}

fn walk_files(dir: &Path, prefix: &str, ext: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            walk_files(&entry.path(), &format!("{prefix}{name}/"), ext, out);
        } else if let Some(stem) = name.strip_suffix(ext).and_then(|s| s.strip_suffix('.')) {
            out.push(format!("{prefix}{stem}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::commands::registry;

    fn asked(line: &str) -> Vec<(Provider, &str)> {
        let walk = Walk::new(registry::tree(), line, 4);
        walk.asks.iter().map(|a| (a.provider, a.prefix)).collect()
    }

    /// Аргумент под курсором находится за другими аргументами, за стадиями
    /// `/execute` и за алиасом.
    #[test]
    fn cursor_argument_is_found_behind_other_arguments() {
        use Provider as P;
        assert_eq!(asked("time set da"), [(P::TimeMarkers, "da")]);
        assert_eq!(
            asked("time of minecraft:the_end set "),
            [(P::TimeMarkers, "")]
        );
        assert_eq!(
            asked("execute as @e[type=cow, limit=1] at @s run time set d"),
            [(P::TimeMarkers, "d")]
        );
        assert_eq!(
            asked("execute if data storage a:b c run function x"),
            [(P::Functions, "x")]
        );
        assert_eq!(
            asked("execute positioned ~ ~1 ~ if function f"),
            [(P::Functions, "f")]
        );
        assert_eq!(
            asked("advancement grant @s only minecraft:story/root cra"),
            [(P::Criteria, "cra")]
        );
        assert_eq!(asked("tag \"a b\" remove "), [(P::EntityTags, "")]);
        assert_eq!(
            asked("loot give @s loot bl"),
            [(P::Files("loot_table"), "bl")]
        );
        assert_eq!(asked("give @s dia"), []);
        assert_eq!(asked("bossbar add x"), [], "новое имя не подсказывается");
        // Права: игрок не видит чужих команд.
        assert!(
            Walk::new(registry::tree(), "time set da", 0)
                .asks
                .is_empty()
        );
    }

    /// `matchesSubStr` и `filterResources` ванили.
    #[test]
    fn names_match_by_parts() {
        assert!(matches_id("da", "minecraft:day"));
        assert!(matches_id("mine", "minecraft:day"));
        assert!(matches_id("sleep", "minecraft:wake_up_from_sleep"));
        assert!(matches_id("minecraft:da", "minecraft:day"));
        assert!(!matches_id("ay", "minecraft:day"));
        assert!(!matches_id("other:da", "minecraft:day"));
        assert!(matches_tagged("", "#minecraft:village"));
        assert!(matches_tagged("#vil", "#minecraft:village"));
        assert!(!matches_tagged("vil", "#minecraft:village"));
        assert!(!matches_tagged("#vil", "minecraft:village_plains"));
        assert!(matches_part("", ""));
    }

    #[test]
    fn literals_follow_arguments() {
        let tree = registry::tree();
        assert_eq!(literals(tree, "bossbar set a:b vis", 4), ["visible"]);
        assert!(literals(tree, "execute as @s ru", 4).contains(&"run".to_owned()));
        assert!(literals(tree, "execute as @s run weat", 4).contains(&"weather".to_owned()));
    }
}
