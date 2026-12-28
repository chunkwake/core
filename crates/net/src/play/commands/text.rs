//! Текст команд: разбор аргумента-компонента, списки, скобки и имена.
//!
//! Форма ответов повторяет `ComponentUtils`, `ScoreHolder`, `Objective`,
//! `PlayerTeam` и `CustomBossEvent`: клиент показывает подсказку при наведении
//! и подставляет имя по клику, а плагины видят те же компоненты, что в игре.

use super::Context;
use super::args::ArgError;
use super::dispatch::Source;
use crate::play::PlayPlan;
use serde_json::{Map, Value, json};

/// Ключи содержимого `ComponentContents`: без одного из них объект — не текст.
const CONTENTS: &[&str] = &[
    "text",
    "translate",
    "keybind",
    "score",
    "selector",
    "nbt",
    "object",
    "sprite",
    "player",
];

/// `ComponentArgument`: компонент в записи SNBT или JSON.
pub(super) fn parse(raw: &str) -> Option<Value> {
    let raw = raw.trim();
    let value = serde_json::from_str(raw).ok().or_else(|| {
        chunkwake_mechanics::snbt::parse_value(raw)
            .map(|tag| chunkwake_mechanics::stack_nbt::tag_to_json(&tag))
    })?;
    normal(value)
}

/// Строка — `{"text": …}`, список — первый элемент с остальными в `extra`.
pub(crate) fn normal(value: Value) -> Option<Value> {
    match value {
        Value::String(text) => Some(json!({ "text": text })),
        Value::Array(items) => {
            let mut parts = items.into_iter().map(normal).collect::<Option<Vec<_>>>()?;
            if parts.is_empty() {
                return None;
            }
            let mut first = parts.remove(0);
            append(&mut first, parts);
            Some(first)
        }
        Value::Object(map) => {
            let known = CONTENTS.iter().any(|key| map.contains_key(*key));
            (known && whole(&map)).then_some(Value::Object(map))
        }
        _ => None,
    }
}

/// Читаются ли вложенные части: пакет с одной неверной клиент не разберёт.
fn whole(map: &Map<String, Value>) -> bool {
    let part = |value: &Value| normal(value.clone()).is_some();
    let list = |key: &str, fits: &dyn Fn(&Value) -> bool| match map.get(key) {
        None => true,
        Some(Value::Array(items)) => items.iter().all(fits),
        Some(_) => false,
    };
    list("extra", &part)
        && map.get("extra") != Some(&json!([]))
        && list("with", &|v| v.is_number() || v.is_boolean() || part(v))
        && map.get("color").is_none_or(Value::is_string)
}

fn append(value: &mut Value, more: Vec<Value>) {
    if more.is_empty() {
        return;
    }
    match value.get_mut("extra").and_then(Value::as_array_mut) {
        Some(extra) => extra.extend(more),
        None => value["extra"] = Value::Array(more),
    }
}

/// `Component.withStyle`: ключи `style` поверх своих.
pub(super) fn styled(value: &Value, style: Value) -> Value {
    let mut map = match value {
        Value::Object(map) => map.clone(),
        Value::String(text) => Map::from_iter([("text".to_owned(), json!(text))]),
        other => Map::from_iter([
            ("text".to_owned(), json!("")),
            ("extra".to_owned(), json!([other])),
        ]),
    };
    if let Value::Object(style) = style {
        map.extend(style);
    }
    Value::Object(map)
}

/// `ComponentUtils.wrapInSquareBrackets`.
pub(super) fn brackets(inner: Value) -> Value {
    json!({"translate": "chat.square_brackets", "with": [inner]})
}

fn show_text(text: &str) -> Value {
    json!({"action": "show_text", "value": {"text": text}})
}

/// `ComponentUtils.formatList`: через серую запятую; один элемент — он сам.
pub(super) fn list(items: Vec<Value>) -> Value {
    list_with(items, json!({"text": ", ", "color": "gray"}))
}

pub(super) fn list_with(mut items: Vec<Value>, separator: Value) -> Value {
    match items.len() {
        0 => json!({"text": ""}),
        1 => items.remove(0),
        n => {
            let mut extra = Vec::with_capacity(n * 2);
            for (index, item) in items.into_iter().enumerate() {
                if index > 0 {
                    extra.push(separator.clone());
                }
                extra.push(item);
            }
            json!({"text": "", "extra": extra})
        }
    }
}

/// `ComponentUtils.formatList(Collection<String>)`: зелёные имена по алфавиту.
pub(super) fn green_list(mut names: Vec<String>) -> Value {
    names.sort();
    list(
        names
            .into_iter()
            .map(|name| json!({"text": name, "color": "green"}))
            .collect(),
    )
}

/// `Objective.getFormattedDisplayName`.
pub(super) fn objective(name: &str, display: &Value) -> Value {
    brackets(styled(display, json!({"hover_event": show_text(name)})))
}

/// `PlayerTeam.getFormattedDisplayName`.
pub(super) fn team(team: &crate::team::Team) -> Value {
    let mut out = brackets(styled(
        &team.display,
        json!({"insertion": team.name, "hover_event": show_text(&team.name)}),
    ));
    if team.color != "reset" {
        out["color"] = json!(team.color);
    }
    out
}

/// `CustomBossEvent.getDisplayName`; `color` — номер `BossBarColor`.
pub(super) fn boss_bar(id: &str, name: &Value, color: i32) -> Value {
    // `BossBarColor.getFormatting`.
    let color = match color {
        0 => "red",
        1 => "blue",
        2 => "dark_red",
        3 => "green",
        4 => "yellow",
        5 => "dark_blue",
        _ => "white",
    };
    styled(
        &brackets(name.clone()),
        json!({"color": color, "hover_event": show_text(id), "insertion": id}),
    )
}

/// Держатель счёта: имя в таблице и `ScoreHolder.getFeedbackDisplayName`.
#[derive(Clone, Debug)]
pub(super) struct Holder {
    pub name: String,
    pub shown: Value,
    /// Сущность за именем: её вид меняется вместе с командой.
    entity: Option<uuid::Uuid>,
}

/// `CommandResponseTracker`: один — его имя, несколько — их число.
pub(super) fn who(holders: &[Holder]) -> (&'static str, Value) {
    match holders {
        [one] => ("single", one.shown.clone()),
        _ => ("multiple", Value::from(holders.len())),
    }
}

#[chunkwake_units::own_unit]
impl PlayPlan {
    /// `Player.getDisplayName`: имя в цвете команды, клик, наведение и вставка.
    pub(crate) fn player_component(&self, uuid: uuid::Uuid, name: &str) -> Value {
        let shown = self
            .teams
            .lock()
            .unwrap()
            .formatted_member(name)
            .unwrap_or_else(|| json!({"text": name}));
        styled(
            &shown,
            json!({
                "insertion": name,
                "click_event": {"action": "suggest_command", "command": format!("/tell {name} ")},
                "hover_event": {
                    "action": "show_entity",
                    "id": "minecraft:player",
                    "uuid": uuid.to_string(),
                    "name": name,
                },
            }),
        )
    }
}

impl Context<'_> {
    /// `CommandSourceStack.getDisplayName`.
    pub(super) fn source_component(&self, source: &Source) -> Value {
        match source.uuid {
            Some(uuid) if self.pose(uuid).is_some() => {
                self.plan.player_component(uuid, &source.name)
            }
            _ => json!({"text": source.name}),
        }
    }

    /// `ScoreHolderArgument.getNames`: селектор, `*`, игрок в сети или имя.
    /// `CommandResponseTracker` спрашивает имя уже после правки: у
    /// вступившего в команду оно с её цветом и приставкой.
    pub(super) fn who_now(&self, mut holders: Vec<Holder>) -> (&'static str, Value) {
        if let [one] = holders.as_mut_slice()
            && let Some(target) = one.entity.and_then(|id| self.plan.command_target(id))
        {
            let shown = self.plan.target_component(&target);
            *one = entity_holder(std::mem::take(&mut one.name), &shown, target.uuid);
        }
        who(&holders)
    }

    pub(super) fn holders(&self, source: &Source, token: &str) -> Result<Vec<Holder>, ArgError> {
        if token == "*" {
            let all: Vec<Holder> = self
                .plan
                .objective_holders()
                .into_iter()
                .map(plain_holder)
                .collect();
            return if all.is_empty() {
                Err(ArgError::new("argument.scoreHolder.empty"))
            } else {
                Ok(all)
            };
        }
        if token.starts_with('@') {
            let targets = self.select(source, token, true)?;
            if targets.is_empty() {
                return Err(ArgError::new("argument.entity.notfound.entity"));
            }
            return Ok(targets
                .iter()
                .map(|target| {
                    let name = self.plan.holder_of(target);
                    let shown = self.plan.target_component(target);
                    entity_holder(name, &shown, target.uuid)
                })
                .collect());
        }
        let online = self
            .plan
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|player| player.entry.name.eq_ignore_ascii_case(token))
            .map(|player| (player.entry.uuid, player.entry.name.clone()));
        Ok(vec![match online {
            Some((uuid, name)) => {
                let shown = self.plan.player_component(uuid, &name);
                entity_holder(name, &shown, uuid)
            }
            None => plain_holder(token.to_owned()),
        }])
    }
}

fn entity_holder(name: String, shown: &Value, entity: uuid::Uuid) -> Holder {
    let shown = styled(shown, json!({"hover_event": show_text(&name)}));
    let entity = Some(entity);
    Holder {
        name,
        shown,
        entity,
    }
}

fn plain_holder(name: String) -> Holder {
    let shown = json!({"text": name});
    Holder {
        name,
        shown,
        entity: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_argument_reads_snbt_and_json() {
        assert_eq!(parse("Team"), Some(json!({"text": "Team"})));
        assert_eq!(parse("\"[\""), Some(json!({"text": "["})));
        assert_eq!(
            parse("{text:'a b',bold:true}"),
            Some(json!({"text": "a b", "bold": true}))
        );
        assert_eq!(
            parse("[\"a\",{\"text\":\"b\"}]"),
            Some(json!({"text": "a", "extra": [{"text": "b"}]}))
        );
        // Число, пустой список и объект без содержимого — не компонент.
        for bad in ["5", "[]", "{\"bold\":true}", "two words", ""] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn lists_follow_component_utils() {
        let item = |text: &str| json!({"text": text});
        assert_eq!(list(vec![item("a")]), item("a"));
        assert_eq!(
            list(vec![item("a"), item("b")])["extra"],
            json!([item("a"), {"text": ", ", "color": "gray"}, item("b")])
        );
        assert_eq!(
            green_list(vec!["b".into(), "a".into()])["extra"][0],
            json!({"text": "a", "color": "green"})
        );
    }

    #[test]
    fn bossbar_name_is_bracketed_and_coloured() {
        let shown = boss_bar("test:b", &json!({"text": "Boss"}), 2);
        assert_eq!(shown["with"][0]["text"], "Boss");
        assert_eq!(shown["color"], "dark_red");
        assert_eq!(shown["insertion"], "test:b");
    }
}
