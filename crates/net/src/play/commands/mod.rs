//! Ванильные команды: дерево, разбор, права и обработчики.
//!
//! Команда объявляется один раз в [`registry`]: имя, уровень прав, узлы и
//! обработчик. Из этого же объявления собираются пакет `commands` для
//! клиента и подсказки `command_suggestions`, поэтому дерево, права и
//! выполнение не могут разойтись.
//!
//! Обработчики живут в подмодулях как `impl PlayPlan`: подмодуль `play`
//! видит приватные поля мира, а команды — не отдельная подсистема, а его
//! публичный фасад.

pub mod access;
pub mod admin;
pub mod advancement;
pub mod args;
pub mod attribute;
pub(crate) mod block_predicate;
pub mod chat;
pub mod compute;
mod conditions;
pub mod data;
pub mod datapack;
pub mod dialog;
pub mod dispatch;
pub mod entity;
pub mod execute;
pub mod extra;
pub mod fetchprofile;
pub mod function;
pub mod item;
pub mod item_cmd;
pub mod item_modifier;
pub(crate) mod item_predicate;
pub mod living;
pub mod loot_cmd;
pub mod loot_eval;
pub mod meta;
pub mod net;
pub mod particle;
pub mod perf;
pub mod place_cmd;
pub mod recipe;
pub mod registry;
pub(crate) mod replies;
pub mod ret;
pub mod schedule;
pub mod scoreboard;
pub mod selector;
mod selector_facts;
pub(in crate::play) use selector_facts::kind_height;
pub(crate) mod nbt_text;
pub use crate::{nbt_path, snbt};
pub mod state;
pub mod team;
pub mod test_cmd;
pub(crate) mod text;
mod time_cmd;
pub mod waypoint;
pub mod world;

use crate::play::{PlayPlan, SurvivalData};
use dispatch::{Call, Outcome, Source};
use selector::{Selector, Target};
use state::ServerVars;
use uuid::Uuid;

/// Доступ к миру для обработчиков команд.
pub struct Context<'a> {
    pub plan: &'a PlayPlan,
    /// Позиция выполнения: `/execute positioned … run` меняет её для вложенной
    /// команды, поэтому `~ ~ ~` считается от неё, а не от игрока.
    pub origin: Option<([f64; 3], f32, f32)>,
    /// `anchored eyes`: высота глаз над точкой выполнения.
    pub anchor: f64,
    /// Команда стоит после `/return run`: её результат — результат функции
    /// (`ChainModifiers.isReturn`).
    pub(crate) returning: bool,
}

impl<'a> Context<'a> {
    pub fn new(plan: &'a PlayPlan) -> Self {
        Self {
            plan,
            origin: None,
            anchor: 0.0,
            returning: false,
        }
    }

    /// Тот же мир, но с точкой выполнения цепочки `/execute`.
    pub fn at(plan: &'a PlayPlan, pos: [f64; 3], yaw: f32, pitch: f32) -> Self {
        Self {
            plan,
            origin: Some((pos, yaw, pitch)),
            anchor: 0.0,
            returning: false,
        }
    }

    pub fn anchored(self, anchor: f64) -> Self {
        Self { anchor, ..self }
    }

    /// Вложенная команда из этой же точки (`/execute … run`, строка функции).
    pub(crate) fn run(&self, source: &Source, line: &str) -> Option<Outcome> {
        let plan = self.plan;
        plan.with_source_dim(source, || {
            plan.command_outcome(source, || execute_with(self, source, line))
        })
    }
}

/// Настройки сервера, которые нужны командам.
///
/// Отдельная структура, а не `Properties` из `chunkwake-server`: `net` не
/// зависит от бинарника, а полей немного.
pub struct PlanConfig<'a> {
    pub level_name: &'a str,
    pub motd: &'a str,
    pub seed: i64,
    pub version_name: &'a str,
    pub version_protocol: i32,
    /// Каталог сервера: там `ops.json` для `/reload`.
    pub server_dir: &'a std::path::Path,
    /// `white-list` из `server.properties`.
    pub whitelist: bool,
    /// Стартовое `pvp`, если в `gamerules.json` ключа ещё нет.
    pub pvp: bool,
    /// `allow-flight`: выживание и приключение тоже могут летать.
    pub allow_flight: bool,
}

impl<'a> Context<'a> {
    /// Точка появления мира (`setworldspawn` важнее настроек).
    pub fn spawn(&self) -> [f64; 3] {
        self.plan
            .vars
            .world_spawn(self.plan.active_dimension().key())
            .unwrap_or(self.plan.spawn)
    }

    /// Позиция и поворот игрока по UUID.
    pub fn pose(&self, uuid: Uuid) -> Option<([f64; 3], f32, f32)> {
        self.plan.player_at(uuid)
    }

    /// Точка выполнения: цепочка `/execute` важнее позиции игрока.
    pub fn execution_origin(&self) -> Option<([f64; 3], f32, f32)> {
        self.origin
    }

    /// Точка и поворот, от которых считаются `~` и `^`: цепочка `/execute`,
    /// иначе сам источник, а у консоли — точка появления мира.
    pub fn look(&self, source: &Source) -> ([f64; 3], f32, f32) {
        self.origin
            .or_else(|| source.uuid.and_then(|uuid| self.pose(uuid)))
            .unwrap_or_else(|| (self.spawn(), 0.0, 0.0))
    }

    pub fn position(&self, source: &Source) -> [f64; 3] {
        self.look(source).0
    }

    /// Оси `^` источника.
    pub fn basis(&self, source: &Source) -> args::Basis {
        let (_, yaw, pitch) = self.look(source);
        args::Basis::from_rotation(yaw, pitch).anchored(self.anchor)
    }

    /// Все цели мира для селекторов: игроки, мобы, выпавшие предметы.
    pub fn targets(&self) -> Vec<Target> {
        self.plan.command_targets()
    }

    /// Цели по селектору: `@s`/`@p`/`@r`/`@a`/`@e` и имя.
    pub fn select(
        &self,
        source: &Source,
        token: &str,
        allow_entities: bool,
    ) -> Result<Vec<Target>, args::ArgError> {
        let out = self.select_any(source, token, allow_entities)?;
        if out.is_empty() {
            return Err(args::ArgError::new(if allow_entities {
                "argument.entity.notfound.entity"
            } else {
                "argument.entity.notfound.player"
            }));
        }
        Ok(out)
    }

    /// Как [`Self::select`], но пустой результат - это `Ok(vec![])`.
    ///
    /// Нужен условным командам (`execute if entity`): отсутствие целей -
    /// не ошибка аргумента, а ложное условие.
    pub fn select_any(
        &self,
        source: &Source,
        token: &str,
        allow_entities: bool,
    ) -> Result<Vec<Target>, args::ArgError> {
        let mut selector = Selector::parse(token)?;
        selector.check_types(|kind| self.plan.survival.entity_types.contains_key(kind))?;
        if selector.entities && !allow_entities && selector.kind != selector::Kind::Self_ {
            return Err(args::ArgError::new("argument.player.entities"));
        }
        let mut targets = self.targets();
        let own = |t: &Target| Some(t.uuid) == source.uuid;
        if selector.spans_worlds()
            || (selector.kind() == selector::Kind::Self_
                && source.uuid.is_some()
                && !targets.iter().any(own))
        {
            targets.extend(self.plan.targets_away());
        }
        // Цели снимка помечены номером, а в команде — настоящий UUID сущности;
        // `EntitySelector.findEntities` ищет его по всем мирам.
        if let Some(uuid) = selector.uuid
            && !targets.iter().any(|t| t.uuid == uuid)
            && let Some(target) = self.plan.target_anywhere(uuid)
        {
            selector.uuid = Some(target.uuid);
            if !targets.iter().any(|t| t.uuid == target.uuid) {
                targets.push(target);
            }
        }
        let me = source.uuid.and_then(|uuid| {
            targets
                .iter()
                .find(|t| t.uuid == uuid)
                .cloned()
                .or_else(|| {
                    // Игрок ещё не попал в снимок: берём его позицию из сессии.
                    self.pose(uuid).map(|(pos, yaw, pitch)| Target {
                        uuid,
                        name: source.name.clone(),
                        entity_id: -1,
                        pos,
                        yaw,
                        pitch,
                        game_mode: Some(0),
                        tags: Vec::new(),
                        label: None,
                        away: None,
                    })
                })
        });
        let facts = selector_facts::WorldFacts { ctx: self };
        let mut out = selector.apply(
            me.as_ref(),
            self.origin.map(|(pos, _, _)| pos),
            &targets,
            &facts,
        );
        // `findPlayers`: `@s` моба игроком не считается.
        out.retain(|t| allow_entities || t.game_mode.is_some());
        // Подпись нужна и после смерти цели: «Killed Cow» печатается, когда
        // коровы уже нет. Длинные списки пишут только число.
        if out.len() == 1 {
            self.label(&mut out[0]);
        }
        Ok(out)
    }

    /// [`Self::select`] от точки цепочки `/execute`: расстояния, рамка и порядок
    /// считаются от неё, а не от игрока.
    pub fn select_from(
        &self,
        pos: [f64; 3],
        source: &Source,
        token: &str,
        allow_entities: bool,
    ) -> Result<Vec<Target>, args::ArgError> {
        Context::at(self.plan, pos, 0.0, 0.0).select(source, token, allow_entities)
    }

    /// Имя цели без оформления: имя игрока, бирка или название вида.
    pub fn plain_name(&self, target: &Target) -> String {
        selector::Facts::plain_name(&selector_facts::WorldFacts { ctx: self }, target)
    }

    fn label(&self, target: &mut Target) {
        target.label = Some(self.plan.target_component(target));
    }

    /// Компонент команды с подставленными `selector`, `score` и `nbt`
    /// (`ComponentArgument.getResolvedComponent`).
    pub(crate) fn resolved(
        &self,
        call: &dispatch::Call<'_>,
        viewer: Option<&str>,
        component: &serde_json::Value,
    ) -> serde_json::Value {
        let mut out = component.clone();
        let origin = Some(call.position(self));
        crate::play::books::resolve_for(self, call.source, origin, viewer, &mut out);
        out
    }

    /// `MessageArgument`: селекторы внутри сообщения — имена целей через запятую.
    ///
    /// Работает только у тех, кому разрешены селекторы; `@` без известного вида
    /// остаётся текстом, а ошибка в скобках — ошибка команды.
    pub fn expand_message(&self, source: &Source, text: &str) -> Result<String, args::ArgError> {
        if source.level < 2 || !text.contains('@') {
            return Ok(text.to_owned());
        }
        let facts = selector_facts::WorldFacts { ctx: self };
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('@') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let known = rest[1..].starts_with(['a', 'e', 'n', 'p', 'r', 's']);
            if !known {
                out.push('@');
                rest = &rest[1..];
                continue;
            }
            let end = if rest[2..].starts_with('[') {
                2 + args::bracket_end(&rest[2..])
            } else {
                2
            };
            let list = self.select_any(source, &rest[..end], true)?;
            let names: Vec<String> = list
                .iter()
                .map(|t| selector::Facts::plain_name(&facts, t))
                .collect();
            out.push_str(&names.join(", "));
            rest = &rest[end..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Первая цель по селектору или `None`.
    ///
    /// Для `limit=1` этого достаточно, а полный снимок мира (игроки, мобы,
    /// предметы) собирать незачем.
    pub fn select_first(
        &self,
        source: &Source,
        token: &str,
        allow_entities: bool,
    ) -> Option<Target> {
        let selector = Selector::parse(token).ok()?;
        if !selector.is_plain() {
            return None;
        }
        match selector.kind() {
            selector::Kind::Self_ => self
                .plan
                .command_target(source.uuid?)
                .filter(|t| allow_entities || t.game_mode.is_some()),
            selector::Kind::Named if selector.uuid.is_none() => {
                self.command_target_by_name(&selector.name)
            }
            _ => None,
        }
    }

    /// Цель по имени без полного снимка мира.
    fn command_target_by_name(&self, name: &str) -> Option<Target> {
        if name.is_empty() {
            return None;
        }
        let uuid = self.plan.player_uuid_by_name(name)?;
        self.plan.command_target(uuid)
    }

    /// Правила сервера.
    pub fn vars(&self) -> &ServerVars {
        &self.plan.vars
    }

    /// Данные выживания: реестры предметов, блоков, эффектов.
    pub fn survival(&self) -> &SurvivalData {
        &self.plan.survival
    }
}

/// Выполнение строки без `/`.
///
/// `None` — команда не наша: сессия отвечает «Unknown command» и отдаёт
/// строку плагинам.
pub fn execute(plan: &PlayPlan, source: &Source, line: &str) -> Option<Outcome> {
    let line = vanilla_line(line, &plan.plugin_commands())?;
    execute_with(&Context::new(plan), source, line)
}

/// Строка для ванильного диспетчера или `None` — она для плагинов.
///
/// Как в Paper: команда плагина с тем же именем заменяет ванильную, а
/// ванильная остаётся доступной как `minecraft:<имя>`.
pub fn vanilla_line<'a>(line: &'a str, plugins: &[PluginCommand]) -> Option<&'a str> {
    if let Some(rest) = line.strip_prefix("minecraft:") {
        return Some(rest);
    }
    let label = line.split(' ').next().unwrap_or_default();
    if plugins.iter().any(|c| c.name.eq_ignore_ascii_case(label)) {
        return None;
    }
    Some(line)
}

/// Команда плагина в дереве клиента: имя и кому она видна.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginCommand {
    pub name: String,
    pub access: PluginAccess,
}

/// Кому видна команда плагина: default её права в Bukkit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginAccess {
    Everyone,
    Ops,
    NotOps,
    Nobody,
}

/// `SelectorContents.resolve`: имена целей через разделитель.
pub(crate) fn selected_names(
    plan: &PlayPlan,
    targets: &[Target],
    separator: Option<&serde_json::Value>,
) -> serde_json::Value {
    let names = targets.iter().map(|t| plan.target_component(t)).collect();
    match separator {
        Some(separator) => text::list_with(names, separator.clone()),
        None => text::list(names),
    }
}

#[chunkwake_units::own_unit]
impl PluginCommand {
    /// Строка моста: `имя` или `имя\tdefault` (`true`, `op`, `notop`, `false`).
    pub fn parse(line: &str) -> Option<Self> {
        let (name, access) = line.split_once('\t').unwrap_or((line, "true"));
        if name.is_empty() {
            return None;
        }
        let access = match access {
            "op" => PluginAccess::Ops,
            "notop" => PluginAccess::NotOps,
            "false" => PluginAccess::Nobody,
            _ => PluginAccess::Everyone,
        };
        Some(Self {
            name: name.to_owned(),
            access,
        })
    }

    /// Видна ли игроку с этим уровнем прав: оператор — уровень выше 0, как
    /// `Player.isOp` моста.
    pub fn visible(&self, level: i32) -> bool {
        match self.access {
            PluginAccess::Everyone => true,
            PluginAccess::Ops => level > 0,
            PluginAccess::NotOps => level <= 0,
            PluginAccess::Nobody => false,
        }
    }
}

/// Корни ванильного дерева без перекрытых плагинами, и без алиасов, которые
/// ведут в перекрытые: иначе у клиента `redirect` в никуда.
fn vanilla_roots(level: i32, plugins: &[PluginCommand]) -> Vec<chunkwake_protocol::text::Node> {
    use chunkwake_protocol::text::Node;
    let shadowed = |name: &str| plugins.iter().any(|c| c.name.eq_ignore_ascii_case(name));
    registry::tree()
        .nodes_for(level)
        .into_iter()
        .filter(|node| match node {
            Node::Literal { name, redirect, .. } => {
                !shadowed(name) && !redirect.as_deref().is_some_and(shadowed)
            }
            _ => true,
        })
        .collect()
}

/// То же, но с точкой выполнения цепочки `/execute`.
pub fn execute_with(ctx: &Context<'_>, source: &Source, line: &str) -> Option<Outcome> {
    let plan = ctx.plan;
    let line = line.strip_prefix("minecraft:").unwrap_or(line);
    let tree = registry::tree();
    let resolved = tree.parse(line)?;
    if source.level < resolved.level {
        // Ванила прячет такие команды и отвечает как на неизвестную.
        return None;
    }
    dispatch::forget_reply();
    let Some(handler) = resolved.spec.handler else {
        return Some(dispatch::syntax_error(
            line.trim(),
            line.trim().len(),
            "command.unknown.command",
            Vec::new(),
        ));
    };
    // Бюджет читается один раз. `/execute` платит за каждую стадию, `/function`
    // — за вызов внутри `run`, остальные команды — здесь.
    let _limits = execute::LimitsGuard::open(plan);
    if _limits.is_some() {
        // Ответы прошлой строки никто не забрал (командный блок, табличка).
        replies::take();
    }
    // `path` — литералы после имени, самого имени там нет.
    let head = line.split_whitespace().next();
    if head != Some("execute") && head != Some("function") && !execute::spend_sequence() {
        return Some(Outcome::Silent);
    }
    let call = Call {
        source,
        name: head.unwrap_or_default(),
        path: &resolved.path,
        rest: &resolved.args,
    };
    Some(match handler(ctx, &call) {
        // Обработчик не разобрал аргументы: Brigadier отвечает ошибкой с
        // указателем на конец строки, а не подсказкой.
        Outcome::Feedback(value) if is_usage(&value) => dispatch::syntax_error(
            line.trim(),
            line.trim().len(),
            "command.unknown.command",
            Vec::new(),
        ),
        outcome => outcome,
    })
}

/// Строка использования от обработчика: голый текст с `/` в начале.
fn is_usage(value: &serde_json::Value) -> bool {
    value.as_object().is_some_and(|map| {
        map.keys().all(|k| k == "text" || k == "color")
            && map
                .get("text")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|text| text.starts_with('/'))
    })
}

/// Пакет `commands` для уровня прав: встроенные и команды плагинов.
pub fn commands_packet(
    plan: &PlayPlan,
    level: i32,
    shown: impl FnOnce(Vec<&str>) -> Option<Vec<String>>,
) -> Vec<u8> {
    let plugins = plan.plugin_commands();
    let mut roots = vanilla_roots(level, &plugins);
    roots.extend(plugins.iter().filter(|c| c.visible(level)).map(|c| {
        chunkwake_protocol::text::Node::literal(
            &c.name,
            true,
            vec![chunkwake_protocol::text::Node::argument(
                "args",
                true,
                chunkwake_protocol::text::Parser::String(
                    chunkwake_protocol::text::StringMode::Greedy,
                ),
                vec![],
            )],
        )
    }));
    // `PlayerCommandSendEvent`: плагины убирают корни из дерева игрока.
    let names = roots
        .iter()
        .filter_map(|n| match n {
            chunkwake_protocol::text::Node::Literal { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    if let Some(hidden) = shown(names) {
        roots.retain(|n| match n {
            chunkwake_protocol::text::Node::Literal { name, .. } => {
                !hidden.iter().any(|h| h.as_str() == name.as_str())
            }
            _ => true,
        });
    }
    chunkwake_protocol::text::commands_tree(plan.commands_id(), &roots, plan.parsers().clone())
}

/// Подсказки встроенных команд и команд плагинов.
pub fn suggestions(plan: &PlayPlan, line: &str, level: i32) -> Vec<String> {
    let line = line.trim_start_matches('/');
    let mut out = registry::tree().suggest(line, level);
    if let Some((registry, prefix)) = registry::tree().pending_resource(line, level)
        && registry == "minecraft:worldgen/structure"
    {
        out.extend(
            plan.structure_names
                .iter()
                .filter(|name| structure_match(name, prefix))
                .cloned(),
        );
        out.sort();
        out.dedup();
    }
    // Имена плагинов — только на верхнем уровне.
    if !line.contains(char::is_whitespace) {
        out.extend(
            plan.plugin_commands()
                .into_iter()
                .filter(|c| c.visible(level) && c.name.starts_with(line))
                .map(|c| c.name),
        );
        out.sort();
        out.dedup();
    }
    out
}

/// `village` совпадает с `minecraft:village_plains`, `#vil` — с `#minecraft:village`.
fn structure_match(name: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    let prefix = prefix.to_ascii_lowercase();
    let name_l = name.to_ascii_lowercase();
    if name_l.starts_with(&prefix) {
        return true;
    }
    let tag = name_l.starts_with('#');
    if tag != prefix.starts_with('#') {
        return false;
    }
    let bare = name_l.trim_start_matches('#');
    let path = bare.split_once(':').map(|(_, p)| p).unwrap_or(bare);
    let typed = prefix.trim_start_matches('#');
    let typed = typed.split_once(':').map(|(_, p)| p).unwrap_or(typed);
    if typed.is_empty() {
        return tag;
    }
    path.starts_with(typed)
}

#[cfg(test)]
mod plugin_tests {
    use super::*;

    fn cmds(lines: &[&str]) -> Vec<PluginCommand> {
        lines
            .iter()
            .filter_map(|l| PluginCommand::parse(l))
            .collect()
    }

    #[test]
    fn usage_lines_are_told_from_other_answers() {
        use serde_json::json;
        assert!(is_usage(&json!({"text": "/give <targets> <item>"})));
        assert!(is_usage(&json!({"text": "/execute …", "color": "red"})));
        assert!(!is_usage(&json!({"text": "Alice"})));
        assert!(!is_usage(&json!({"text": "/give", "click_event": {}})));
        assert!(!is_usage(&json!({"translate": "commands.help.failed"})));
    }

    /// Как в Paper: `/version` плагина заменяет ванильную, `minecraft:` её возвращает.
    #[test]
    fn plugin_commands_shadow_vanilla() {
        let plugins = cmds(&["version\ttrue", "pl"]);
        assert_eq!(vanilla_line("version", &plugins), None);
        assert_eq!(vanilla_line("VERSION x", &plugins), None);
        assert_eq!(vanilla_line("minecraft:version", &plugins), Some("version"));
        assert_eq!(vanilla_line("tp @s 0 0 0", &plugins), Some("tp @s 0 0 0"));
        assert_eq!(vanilla_line("version", &[]), Some("version"));
    }

    #[test]
    fn access_by_level() {
        let [all, op, notop, none, bare] = ["a\ttrue", "b\top", "c\tnotop", "d\tfalse", "e"]
            .map(|l| PluginCommand::parse(l).unwrap());
        assert!(all.visible(0) && all.visible(4));
        assert!(!op.visible(0) && op.visible(1) && op.visible(4));
        assert!(notop.visible(0) && !notop.visible(2));
        assert!(!none.visible(0) && !none.visible(4));
        assert_eq!(bare.access, PluginAccess::Everyone);
        assert!(PluginCommand::parse("").is_none());
    }

    /// Перекрытая команда и её алиасы уходят из ванильного дерева.
    #[test]
    fn shadowed_roots_and_aliases_dropped() {
        use chunkwake_protocol::text::Node;
        let names = |roots: Vec<Node>| -> Vec<String> {
            roots
                .into_iter()
                .filter_map(|n| match n {
                    Node::Literal { name, .. } => Some(name),
                    _ => None,
                })
                .collect()
        };
        let all = names(vanilla_roots(4, &[]));
        assert!(all.iter().any(|n| n == "teleport") && all.iter().any(|n| n == "tp"));
        let left = names(vanilla_roots(4, &cmds(&["teleport"])));
        assert!(
            !left.iter().any(|n| n == "teleport" || n == "tp"),
            "{left:?}"
        );
        assert!(left.iter().any(|n| n == "give"));
    }
}
