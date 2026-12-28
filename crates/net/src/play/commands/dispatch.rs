//! Диспетчер команд: разбор строки по дереву, права, единый ответ.
//!
//! Ванила держит дерево Brigadier и выполняет найденный узел. Здесь дерево
//! объявлено декларативно ([`super::registry`]), из него же собирается пакет
//! `commands` для клиента и подсказки `command_suggestions`. Диспетчер идёт
//! по литералам, отсекая узлы по уровню прав, и отдаёт обработчику путь и
//! остаток строки — поэтому права объявлены в одном месте, а не в трёх
//! (`builtin_level`, `is_builtin_name`, ветки сессии).

use chunkwake_protocol::text::{Node, Parser, Suggestion};
use serde_json::Value;

use super::args::ArgError;
use super::registry::EVERYONE;

/// Кто выполнил команду.
#[derive(Clone, Debug)]
pub struct Source {
    pub uuid: Option<uuid::Uuid>,
    pub name: String,
    /// Уровень прав: 0 — игрок, 2 — гейм-мастер, 3 — админ, 4 — владелец.
    pub level: i32,
    /// `CommandSource.shouldInformAdmins`. У игрока и консоли всегда истина.
    /// У командного блока — `command_block_output` и включённый `TrackOutput`.
    pub inform_admins: bool,
}

#[chunkwake_units::own_unit]
impl Source {
    pub fn console() -> Self {
        Self {
            uuid: None,
            name: "Server".into(),
            level: 4,
            inform_admins: true,
        }
    }

    pub fn player(uuid: uuid::Uuid, name: impl Into<String>, level: i32) -> Self {
        Self {
            uuid: Some(uuid),
            name: name.into(),
            level,
            inform_admins: true,
        }
    }

    /// Консоль сервера. Командный блок тоже без uuid, но это не сервер:
    /// его успех пишется в лог, если `log_admin_commands` включено.
    pub fn is_console(&self) -> bool {
        self.uuid.is_none() && self.name == "Server"
    }
}

/// Что делать с результатом.
#[derive(Clone, Debug)]
pub enum Outcome {
    /// Сообщение только выполнившему (или в лог консоли).
    Feedback(Value),
    /// Сообщение всем игрокам.
    Broadcast(Value),
    /// Ничего не выводить (отмена плагином, `gamerule` без значения).
    Silent,
}

#[chunkwake_units::own_unit]
impl Outcome {
    pub fn text(text: impl Into<String>) -> Self {
        Outcome::Feedback(text_component(&text.into()))
    }

    pub fn error(text: impl Into<String>) -> Self {
        Outcome::Feedback(error_component(&text.into()))
    }

    pub fn translate(key: &str) -> Self {
        Outcome::Feedback(translate(key, Vec::new()))
    }

    pub fn from_result(result: Result<Value, ArgError>) -> Self {
        match result {
            Ok(v) if v.is_null() => Outcome::Silent,
            Ok(v) => Outcome::Feedback(v),
            Err(e) => Outcome::Feedback(e.component()),
        }
    }
}

/// Обычный текст как компонент.
pub fn text_component(text: &str) -> Value {
    serde_json::json!({"text": text})
}

/// Текст ошибки: красный, как ванильные `sendFailure`.
pub fn error_component(text: &str) -> Value {
    serde_json::json!({"text": text, "color": "red"})
}

/// Перевод с аргументами.
pub fn translate(key: &str, with: Vec<Value>) -> Value {
    if with.is_empty() {
        serde_json::json!({"translate": key})
    } else {
        serde_json::json!({"translate": key, "with": with})
    }
}

thread_local! {
    /// Последний ответ, отданный через [`success`]/[`report`]: компонент,
    /// результат команды (`execute store result`) и флаг `sendSuccess(…, informAdmins)`.
    static REPLY: std::cell::RefCell<Option<(Value, i32, bool)>> =
        const { std::cell::RefCell::new(None) };
    /// Ответ команды, которая не удалась, но ошибкой его не печатает.
    static UNSUCCESSFUL: std::cell::RefCell<Option<Value>> =
        const { std::cell::RefCell::new(None) };
}

fn reply(key: &str, with: Vec<Value>, result: i32, inform: bool) -> Outcome {
    let value = translate(key, with);
    REPLY.with(|slot| *slot.borrow_mut() = Some((value.clone(), result, inform)));
    Outcome::Feedback(value)
}

/// `sendSuccess(…, true)` с результатом команды.
pub fn success(key: &str, with: Vec<Value>, result: i32) -> Outcome {
    reply(key, with, result, true)
}

/// `sendSuccess(…, true)`, хотя команда вернула провал (`/return fail`).
pub fn unsuccessful(key: &str, with: Vec<Value>) -> Outcome {
    let outcome = reply(key, with, 0, true);
    if let Outcome::Feedback(value) = &outcome {
        UNSUCCESSFUL.with(|slot| *slot.borrow_mut() = Some(value.clone()));
    }
    outcome
}

/// Ответ отдан через [`unsuccessful`].
pub(crate) fn reply_is_unsuccessful(value: &Value) -> bool {
    UNSUCCESSFUL.with(|slot| slot.borrow().as_ref() == Some(value))
}

/// `sendSuccess(…, false)`: запрос, о нём админам не сообщают.
pub fn report(key: &str, with: Vec<Value>, result: i32) -> Outcome {
    reply(key, with, result, false)
}

/// [`report`] с дополнительными строками под переводом (списки `/banlist`).
pub fn report_lines(key: &str, with: Vec<Value>, result: i32, lines: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    let mut extra = Vec::with_capacity(lines.len() * 2);
    for line in lines {
        extra.push(Value::from("\n"));
        extra.push(line);
    }
    if !extra.is_empty() {
        value["extra"] = Value::Array(extra);
    }
    REPLY.with(|slot| *slot.borrow_mut() = Some((value.clone(), result, false)));
    Outcome::Feedback(value)
}

/// Забыть прошлый ответ: вызывается перед каждой командой.
pub(crate) fn forget_reply() {
    REPLY.with(|slot| slot.borrow_mut().take());
    UNSUCCESSFUL.with(|slot| slot.borrow_mut().take());
}

/// Результат, который команда назвала сама.
pub(crate) fn reply_result(value: &Value) -> Option<i32> {
    REPLY.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|(known, _, _)| known == value)
            .map(|(_, result, _)| *result)
    })
}

/// Ответ отдан без уведомления админов.
pub(crate) fn reply_is_quiet(value: &Value) -> bool {
    REPLY.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|(known, _, inform)| !inform && known == value)
    })
}

/// `sendFailure`: красный перевод.
pub fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    value["color"] = Value::from("red");
    Outcome::Feedback(value)
}

/// Ошибка Brigadier, как `Commands.performCommand`: сообщение и строка с
/// местом ошибки (`…<--[HERE]`), клик возвращает команду в чат.
/// `cursor` — байтовое смещение в `line` (строка без `/`).
pub fn syntax_error(line: &str, cursor: usize, key: &str, with: Vec<Value>) -> Outcome {
    let mut cursor = cursor.min(line.len());
    while !line.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let start = line[..cursor]
        .char_indices()
        .rev()
        .nth(9)
        .map_or(0, |(i, _)| i);
    let mut context = Vec::new();
    if start > 0 {
        context.push(serde_json::json!({"text": "..."}));
    }
    context.push(serde_json::json!({"text": &line[start..cursor]}));
    if cursor < line.len() {
        context.push(serde_json::json!({
            "text": &line[cursor..],
            "color": "red",
            "underlined": true,
        }));
    }
    context.push(serde_json::json!({
        "translate": "command.context.here",
        "color": "red",
        "italic": true,
    }));
    let mut value = translate(key, with);
    value["color"] = Value::from("red");
    value["extra"] = serde_json::json!([
        {"text": "\n"},
        {
            "text": "",
            "color": "gray",
            "click_event": {"action": "suggest_command", "command": format!("/{line}")},
            "extra": context,
        }
    ]);
    Outcome::Feedback(value)
}

/// Точка для `commands.locate.*.success`: перевод ждёт один аргумент, не три числа.
///
/// `chat.square_brackets` → `[…]`, внутри `chat.coordinates` (`x, y, z`).
/// Клик подставляет `/tp`.
pub fn coordinates(pos: [i32; 3]) -> Value {
    coordinates_with(pos, true)
}

/// То же, но без высоты: `~` вместо `y`, как у `/locate structure` и `poi`.
pub fn coordinates_with(pos: [i32; 3], include_y: bool) -> Value {
    let y = if include_y {
        Value::from(pos[1])
    } else {
        Value::from("~")
    };
    let shown = if include_y {
        pos[1].to_string()
    } else {
        "~".to_owned()
    };
    let command = format!("/tp @s {} {shown} {}", pos[0], pos[2]);
    serde_json::json!({
        "translate": "chat.square_brackets",
        "with": [{
            "translate": "chat.coordinates",
            "with": [pos[0], y, pos[2]]
        }],
        "color": "green",
        "click_event": {"action": "suggest_command", "command": command},
        "hover_event": {
            "action": "show_text",
            "value": {"translate": "chat.coordinates.tooltip"}
        }
    })
}

/// Обработчик команды: источник, путь литералов и остаток строки.
pub type Handler = fn(&super::Context<'_>, &Call<'_>) -> Outcome;

/// Что пришло обработчику.
pub struct Call<'a> {
    pub source: &'a Source,
    /// Имя команды, как его ввели (`tp`).
    pub name: &'a str,
    /// Совпавшие литералы после имени команды (`["set"]` для `/time set`).
    pub path: &'a [String],
    /// Аргументы после литералов, как их ввёл игрок.
    pub rest: &'a str,
}

impl Call<'_> {
    ///
    /// Диспетчер передаёт строку после имени команды целиком, поэтому здесь
    /// пропускаются совпавшие литералы (`set`, `rain`, `objectives`). Так
    /// обработчик видит только то, что осталось разобрать.
    pub fn t(&self) -> super::args::Input<'_> {
        let mut input = super::args::Input::new(self.rest);
        for literal in self.path {
            if input.word() != Some(literal.as_str()) {
                // Литерал не в начале (например путь из двух слов): начинаем
                // разбор заново, чтобы не потерять ввод.
                return super::args::Input::new(self.rest);
            }
        }
        input
    }

    /// Ошибка разбора в токене `token` (срез из [`Call::rest`]) команды `name`.
    /// `after` — курсор за токеном (ресурс уже прочитан), иначе перед ним.
    pub fn syntax(
        &self,
        name: &str,
        token: &str,
        after: bool,
        key: &str,
        with: Vec<Value>,
    ) -> Outcome {
        let line = if self.rest.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {}", self.rest)
        };
        let offset = (token.as_ptr() as usize)
            .checked_sub(self.rest.as_ptr() as usize)
            .filter(|offset| *offset <= self.rest.len());
        let cursor = match offset {
            Some(offset) => name.len() + 1 + offset + if after { token.len() } else { 0 },
            None => line.len(),
        };
        syntax_error(&line, cursor, key, with)
    }

    /// Ошибка аргумента, который вернул курсор в начало строки: так селектор
    /// отвечает на «ожидалась одна цель».
    pub fn syntax_at_start(&self, name: &str, key: &str) -> Outcome {
        syntax_error(&format!("{name} {}", self.rest), 0, key, Vec::new())
    }

    /// Позиция источника или центра мира, если это консоль.
    pub fn position(&self, ctx: &super::Context<'_>) -> [f64; 3] {
        ctx.position(self.source)
    }
}

/// Объявление узла дерева.
#[derive(Clone)]
pub struct Spec {
    pub name: String,
    /// Аргумент или литерал.
    pub parser: Option<Parser>,
    /// Можно ли выполнить команду на этом узле.
    pub exec: bool,
    /// Минимальный уровень прав.
    pub level: i32,
    /// Команда, которой узел передаёт разбор (ванильный алиас `tell` → `msg`,
    /// цикл `/execute … run`, `xp` → `experience`).
    pub redirect: Option<String>,
    pub handler: Option<Handler>,
    pub children: Vec<Spec>,
}

#[chunkwake_units::own_unit]
impl Spec {
    /// Промежуточный литерал (`/time`).
    pub fn group(name: &str, level: i32, children: Vec<Spec>) -> Self {
        Self {
            name: name.into(),
            parser: None,
            exec: false,
            level,
            redirect: None,
            handler: None,
            children,
        }
    }

    /// Исполняемый литерал-лист (`/list`).
    pub fn leaf(name: &str, level: i32, handler: Handler) -> Self {
        Self {
            name: name.into(),
            parser: None,
            exec: true,
            level,
            redirect: None,
            handler: Some(handler),
            children: Vec::new(),
        }
    }

    /// Исполняемый литерал с детьми: `/time` и `/time set …`.
    pub fn exec(name: &str, level: i32, handler: Handler, children: Vec<Spec>) -> Self {
        Self {
            name: name.into(),
            parser: None,
            exec: true,
            level,
            redirect: None,
            handler: Some(handler),
            children,
        }
    }

    /// Алиас: литерал без своих аргументов, разбор уходит в другую команду
    /// (`/tell` → `/msg`). Обработчика нет — вызов идёт через цель.
    pub fn alias(name: &str, level: i32, target: &str) -> Self {
        Self {
            name: name.into(),
            parser: None,
            exec: false,
            level,
            redirect: Some(target.into()),
            handler: None,
            children: Vec::new(),
        }
    }

    /// Аргумент с детьми (`/execute as <targets>`).
    pub fn arg(name: &str, level: i32, parser: Parser, children: Vec<Spec>) -> Self {
        Self {
            name: name.into(),
            parser: Some(parser),
            exec: false,
            level,
            redirect: None,
            handler: None,
            children,
        }
    }

    /// Аргумент, возвращающий разбор в корень другой команды
    /// (`/execute as <targets> …`).
    pub fn arg_redirect(
        name: &str,
        level: i32,
        parser: Parser,
        target: &str,
        children: Vec<Spec>,
    ) -> Self {
        Self {
            name: name.into(),
            parser: Some(parser),
            exec: false,
            level,
            redirect: Some(target.into()),
            handler: None,
            children,
        }
    }

    /// Тот же узел с детьми: объявление остаётся линейным.
    pub fn with_children(mut self, children: Vec<Spec>) -> Self {
        self.children = children;
        self
    }

    /// Обработчик без `executable`: корень с ветками (`/teleport`, `/give`)
    /// принимает строку целиком, но клиент не считает команду законченной.
    pub fn with_handler(mut self, handler: Handler) -> Self {
        self.handler = Some(handler);
        self
    }

    /// Тот же узел, возвращающий разбор в другую команду (`/execute …`).
    pub fn redirect_to(mut self, target: &str) -> Self {
        self.redirect = Some(target.into());
        self
    }

    /// Исполняемый литерал-лист без обработчика-листа (для подкоманд).
    pub fn literal_leaf(name: &str, level: i32, handler: Handler) -> Self {
        Spec::leaf(name, level, handler)
    }

    /// Аргумент с обработчиком, но не `executable`: строка продолжается
    /// дальше (`/setblock <pos> <block>`).
    pub fn arg_group(name: &str, level: i32, parser: Parser, handler: Handler) -> Self {
        Self {
            name: name.into(),
            parser: Some(parser),
            exec: false,
            level,
            redirect: None,
            handler: Some(handler),
            children: Vec::new(),
        }
    }

    /// Исполняемый аргумент-лист.
    pub fn arg_leaf(name: &str, level: i32, parser: Parser, handler: Handler) -> Self {
        Self {
            name: name.into(),
            parser: Some(parser),
            exec: true,
            level,
            redirect: None,
            handler: Some(handler),
            children: Vec::new(),
        }
    }

    /// Узел протокола; дети фильтруются по уровню прав.
    pub fn node(&self, level: i32) -> Node {
        self.node_at(level, EVERYONE, &mut Vec::new())
    }

    /// `required` — права, которых уже потребовал предок: пометку «нужны
    /// права» ваниль ставит только узлу, который требует их сам.
    fn node_at<'a>(&'a self, level: i32, required: i32, path: &mut Vec<&'a str>) -> Node {
        path.push(&self.name);
        let children = self
            .children
            .iter()
            .filter(|c| level >= c.level)
            .map(|c| c.node_at(level, required.max(self.level), path))
            .collect();
        let node = match &self.parser {
            Some(parser) => Node::argument(&self.name, self.exec, parser.clone(), children)
                .suggests(client_suggestion(path)),
            None => Node::literal(&self.name, self.exec, children),
        }
        .restricted(self.level > required);
        path.pop();
        match &self.redirect {
            Some(target) => node.redirect_to(target),
            None => node,
        }
    }
}

/// Аргументы, которым ваниль называет свой источник подсказок на клиенте.
///
/// `ask_server` здесь нет: сервер отвечает не на все такие аргументы, а с этой
/// пометкой клиент перестал бы подсказывать и то, что знает сам.
fn client_suggestion(path: &[&str]) -> Option<Suggestion> {
    Some(match path {
        ["playsound" | "stopsound", .., "sound"] => Suggestion::AvailableSounds,
        ["posteffect", .., "posteffect"] => Suggestion::PostEffects,
        ["summon", "entity"] | ["execute", "summon", "entity"] => Suggestion::SummonableEntities,
        ["tick", "rate", "rate"] => Suggestion::Literal(&["20"]),
        ["tick", "sprint", "time"] => Suggestion::Literal(&["60s", "1d", "3d"]),
        ["tick", "step", "time"] => Suggestion::Literal(&["1t", "1s"]),
        _ => return None,
    })
}

/// Имя команды и остаток строки.
fn split_head(line: &str) -> (&str, &str) {
    match line.trim().split_once(char::is_whitespace) {
        Some((head, rest)) => (head, rest.trim_start()),
        None => (line.trim(), ""),
    }
}

/// Совпадение пути с объявленным деревом.
pub struct Resolved<'a> {
    /// Узел, на котором остановился разбор.
    pub spec: &'a Spec,
    /// Совпавшие литералы после имени команды.
    pub path: Vec<String>,
    /// Все аргументы после имени команды, как их ввёл игрок.
    ///
    /// Литералы из `path` здесь тоже остаются: обработчику проще разобрать
    /// строку целиком, а путь нужен для прав и подсказок.
    pub args: String,
    /// Уровень, требуемый всем путём: максимум по пройденным узлам.
    pub level: i32,
}

/// Таблица объявленных команд.
pub struct Tree {
    specs: Vec<Spec>,
    /// Имя верхней команды → индекс в `specs`. Линейный поиск по 200 командам
    /// был на каждый вызов, включая каждый вложенный `/execute … run`.
    roots: std::collections::HashMap<String, usize>,
}

#[chunkwake_units::own_unit]
impl Tree {
    pub fn new(specs: Vec<Spec>) -> Self {
        let roots = specs
            .iter()
            .enumerate()
            .map(|(index, spec)| (spec.name.clone(), index))
            .collect();
        Self { specs, roots }
    }

    pub fn specs(&self) -> &[Spec] {
        &self.specs
    }

    /// Дерево для пакета `commands`: только доступное по уровню.
    pub fn nodes_for(&self, level: i32) -> Vec<Node> {
        self.specs
            .iter()
            .filter(|s| level >= s.level)
            .map(|s| s.node(level))
            .collect()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.specs.iter().map(|s| s.name.as_str())
    }

    pub fn spec(&self, name: &str) -> Option<&Spec> {
        self.roots.get(name).map(|index| &self.specs[*index])
    }

    pub fn level_of(&self, name: &str) -> Option<i32> {
        self.spec(name).map(|s| s.level)
    }

    /// Разбор строки без `/`.
    ///
    /// `None` — команда не наша: сессия отдаёт её плагинам и отвечает
    /// `Unknown command`.
    pub fn parse(&self, line: &str) -> Option<Resolved<'_>> {
        // Алиас (`/tell` → `/msg`, `/tp` → `/teleport`, `/xp` →
        // `/experience`): имя заменяется на целевое, и разбор идёт заново.
        // Редиректы внутри веток (`/execute as …`) нужны только клиенту.
        let mut line = line.trim();
        let mut owned: String;
        let mut level = 0;
        for _ in 0..4 {
            let (head, rest) = split_head(line);
            let root = self.spec(head)?;
            level = level.max(root.level);
            match root.redirect.as_deref() {
                Some(target) => {
                    // Аллоцируем только когда есть алиас, а не на каждый вызов.
                    owned = if rest.is_empty() {
                        target.to_owned()
                    } else {
                        format!("{target} {rest}")
                    };
                    line = owned.as_str();
                }
                None => return Some(self.descend(root, rest, level)),
            }
        }
        None
    }

    /// Разбор после имени команды: литералы в `path`, остальное — аргументы.
    fn descend<'a>(&self, root: &'a Spec, rest: &str, level: i32) -> Resolved<'a> {
        let mut spec = root;
        let mut level = level;
        let mut path = Vec::new();
        // Аргументы целиком: обработчику проще разобрать всю строку.
        let args = rest.to_owned();
        let mut rest = rest;
        while let Some((word, tail)) = rest.split_once(char::is_whitespace) {
            let tail = tail.trim_start();
            // Продолжаем путь только по литералам: аргумент забирает обработчик.
            let Some(child) = spec
                .children
                .iter()
                .find(|c| c.parser.is_none() && c.name == word)
            else {
                break;
            };
            level = level.max(child.level);
            path.push(word.to_owned());
            spec = child;
            rest = tail;
        }
        let mut leftover = !rest.is_empty();
        // Последнее слово без хвоста тоже может быть литералом.
        if !rest.is_empty()
            && !rest.contains(char::is_whitespace)
            && let Some(child) = spec
                .children
                .iter()
                .find(|c| c.parser.is_none() && c.name == rest)
        {
            level = level.max(child.level);
            path.push(rest.to_owned());
            spec = child;
            leftover = false;
        }
        // Глубокий узел без обработчика (`/time query`, `/execute as @a run`)
        // выполняет ближайшего предка с обработчиком — он разбирает хвост сам.
        // Сверху вниз запоминаем последний исполнимый узел пути.
        if spec.handler.is_none() {
            let mut found = if root.handler.is_some() {
                Some(root)
            } else {
                None
            };
            let mut walk = root;
            for literal in &path {
                match walk
                    .children
                    .iter()
                    .find(|c| c.parser.is_none() && c.name == *literal)
                {
                    Some(child) => {
                        if child.handler.is_some() {
                            found = Some(child);
                        }
                        walk = child;
                    }
                    None => break,
                }
            }
            if let Some(ancestor) = found {
                spec = ancestor;
            }
        }
        // Группа без обработчика (`/weather`): ищем единственного исполнителя
        // среди потомков, чтобы вызов нашёл обработчик и не потерял права.
        while spec.handler.is_none() {
            let mut executable: Vec<&Spec> = spec
                .children
                .iter()
                .filter(|c| c.handler.is_some())
                .collect();
            // Остаток строки — не литерал: `/tick sprint 100` рядом с
            // `/tick sprint stop`.
            if leftover && executable.iter().any(|c| c.parser.is_some()) {
                executable.retain(|c| c.parser.is_some());
            }
            let only = match executable.len() {
                1 => executable.pop(),
                _ => None,
            };
            match only {
                Some(child) => {
                    level = level.max(child.level);
                    spec = child;
                }
                None => break,
            }
        }
        Resolved {
            spec,
            path,
            args,
            level,
        }
    }

    /// Подсказки для tab-complete на текущей глубине.
    ///
    /// Литералы клиент подсказывает сам по дереву; сюда приходит то, что
    /// требует сервера (`ask_server`) и верхний уровень. Алиас разворачивается
    /// в цель, чтобы `/tell <tab>` показывал аргументы `/msg`.
    pub fn suggest(&self, line: &str, level: i32) -> Vec<String> {
        let trimmed = line.trim_start();
        let (body, prefix) = split_last_word(trimmed).unwrap_or(("", trimmed));
        let words: Vec<&str> = body.split_whitespace().collect();
        let children: &[Spec] = match words.split_first() {
            None => &self.specs,
            Some((first, rest)) => match self.spec(first) {
                Some(root) => match self.walk_from(root, rest) {
                    Some(node) => &node.children,
                    None => return Vec::new(),
                },
                None => return Vec::new(),
            },
        };
        let mut out: Vec<String> = children
            .iter()
            .filter(|child| {
                child.parser.is_none() && level >= child.level && child.name.starts_with(prefix)
            })
            .map(|child| child.name.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Узел после имени команды: алиас ведёт в цель, дальше — литералы.
    fn walk_from<'a>(&'a self, root: &'a Spec, words: &[&str]) -> Option<&'a Spec> {
        let mut spec = root;
        let mut hops = 0;
        while let Some(target) = spec.redirect.as_deref() {
            if hops == 4 {
                return None;
            }
            hops += 1;
            spec = self.spec(target)?;
        }
        for word in words {
            spec = spec
                .children
                .iter()
                .find(|c| c.parser.is_none() && c.name == *word)?;
        }
        Some(spec)
    }

    /// Аргумент-реестр под курсором (`/locate structure …`) и уже набранный префикс.
    ///
    /// Клиент сам знает синхронизированные реестры (`worldgen/biome`). Структуры
    /// туда не входят, поэтому id и `#теги` отдаёт сервер.
    pub fn pending_resource<'a>(
        &self,
        line: &'a str,
        level: i32,
    ) -> Option<(&'static str, &'a str)> {
        let trimmed = line.trim_start();
        let (body, prefix) = split_last_word(trimmed)?;
        let words: Vec<&str> = body.split_whitespace().collect();
        let (first, rest) = words.split_first()?;
        let root = self.spec(first)?;
        let node = self.walk_from(root, rest)?;
        let arg = node.children.iter().find(|c| {
            level >= c.level
                && matches!(
                    c.parser,
                    Some(chunkwake_protocol::text::Parser::ResourceOrTag(_))
                )
        })?;
        let reg = match arg.parser.as_ref()? {
            chunkwake_protocol::text::Parser::ResourceOrTag(r) => *r,
            _ => return None,
        };
        Some((reg, prefix))
    }
}

/// Делит строку по последнему пробельному символу: всё до него и слово после.
/// Пробел бывает многобайтным (U+3000, U+00A0): срез по `i + 1` попадал внутрь
/// символа и ронял сервер паникой от одного пакета подсказки.
fn split_last_word(text: &str) -> Option<(&str, &str)> {
    let (i, ch) = text.char_indices().rev().find(|(_, c)| c.is_whitespace())?;
    Some((&text[..i], &text[i + ch.len_utf8()..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::commands::registry;

    #[test]
    fn suggest_survives_multibyte_whitespace() {
        let tree = registry::tree();
        for line in [
            "a\u{3000}b",
            "give\u{a0}",
            "\u{2028}",
            "time\u{3000}set\u{3000}",
        ] {
            let _ = tree.suggest(line, 4);
            let _ = tree.pending_resource(line, 4);
        }
        assert_eq!(split_last_word("a\u{3000}b"), Some(("a", "b")));
        assert_eq!(split_last_word("time set"), Some(("time", "set")));
        assert_eq!(split_last_word("time"), None);
    }

    #[test]
    fn parses_known_commands() {
        let tree = registry::tree();
        let resolved = tree.parse("time set day").unwrap();
        assert_eq!(resolved.path, ["set"]);
        assert_eq!(resolved.args, "set day");
        let resolved = tree.parse("give").unwrap();
        assert!(resolved.path.is_empty());
        assert!(tree.parse("nosuch").is_none());
    }

    #[test]
    fn deepest_literal_wins_over_argument() {
        let tree = registry::tree();
        // `/tp` не имеет литералов после себя: имя игрока уходит в аргументы.
        // Литерал рядом с аргументом: `/tick sprint stop` и `/tick sprint 100`.
        for line in ["tick sprint 100", "tick sprint 5s", "tick sprint stop"] {
            assert!(tree.parse(line).unwrap().spec.handler.is_some(), "{line}");
        }
        assert!(tree.parse("tick sprint").unwrap().spec.handler.is_none());
        let resolved = tree.parse("tp Alice 1 2 3").unwrap();
        assert!(resolved.path.is_empty());
        assert_eq!(resolved.args, "Alice 1 2 3");
    }

    #[test]
    fn hidden_by_level() {
        let tree = registry::tree();
        assert!(tree.level_of("op").unwrap() >= 3);
        let nodes = tree.nodes_for(0);
        let names: Vec<&str> = nodes.iter().map(Node::name).collect();
        assert!(!names.contains(&"op"));
        assert!(names.contains(&"list"));
        assert!(names.contains(&"tps"));
    }

    #[test]
    fn suggests_subcommands() {
        let tree = registry::tree();
        let out = tree.suggest("time ", 4);
        assert!(out.contains(&"set".to_owned()), "{out:?}");
        let out = tree.suggest("ti", 4);
        assert!(out.contains(&"time".to_owned()));
        let out = tree.suggest("op ", 0);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn every_root_is_a_literal_with_a_level() {
        for spec in registry::commands() {
            assert!(spec.parser.is_none(), "{}", spec.name);
        }
    }
}
