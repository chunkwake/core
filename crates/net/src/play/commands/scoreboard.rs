//! `/scoreboard`: цели, счёт игроков и отображение в сайдбаре.
//!
//! Хранилище живёт в мире: `/execute if score`, `team` и плагины читают его
//! напрямую. Пакеты `set_objective`/`set_score`/`set_display_objective`
//! рассылаются как ванильные, иначе счёт на клиенте расходится с сервером.

use super::Context;
use super::dispatch::{Call, Outcome, failed, report, success, translate};
use super::entity::usage;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Критерий цели: ванила знает десятки; нам достаточно типа хранения.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Criterion {
    /// `dummy` — значение ставится командами и плагинами.
    Dummy,
    /// `trigger` — игрок меняет свой счёт через `/trigger`, пока его не закрыли.
    Trigger,
    /// Всё остальное принимаем и храним как `dummy`.
    Other,
}

#[chunkwake_units::own_unit]
impl Criterion {
    pub fn parse(token: &str) -> Option<Self> {
        let name = token.strip_prefix("minecraft:").unwrap_or(token);
        Some(match name {
            "dummy" => Criterion::Dummy,
            "trigger" => Criterion::Trigger,
            _ if name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c == '.') =>
            {
                Criterion::Other
            }
            _ => return None,
        })
    }
}

/// Одна цель (`ScoreboardObjective`).
#[derive(Clone, Debug, PartialEq)]
pub struct Objective {
    pub name: String,
    pub display_name: Value,
    pub criterion: Criterion,
    /// Имя критерия как его передал плагин или команда (`dummy`, `health`, …).
    ///
    /// [`Criterion`] хранит только способ хранения; Bukkit-плагинам нужен
    /// исходный критерий целиком, включая незнакомые ваниле имена.
    pub criteria: String,
    /// `integer` или `hearts` — как число рисует клиент.
    pub render_type: i32,
    /// Формат числа. `None` — клиент рисует обычное число.
    pub number_format: Option<chunkwake_protocol::play::NumberFormat>,
    /// `ScoreAccess.set`: при смене числа копировать текущее имя держателя.
    ///
    /// Команда `/scoreboard objectives add` создаёт цель с `false`.
    pub display_auto_update: bool,
}

/// Состояние счёта: цели, значения и отображаемые слоты.
#[derive(Default, Debug, Clone)]
pub struct Scoreboard {
    /// Цели по имени, в порядке создания.
    pub objectives: BTreeMap<String, Objective>,
    /// `цель → (держатель → значение)`.
    pub scores: BTreeMap<String, BTreeMap<String, i32>>,
    /// Слот отображения (`sidebar`, `list`, `below_name`) → цель.
    pub display: BTreeMap<String, String>,
    /// Формат отдельного счёта. Пишется в `set_score`, иначе клиент его забывает.
    pub score_formats: BTreeMap<(String, String), chunkwake_protocol::play::NumberFormat>,
    /// Своё имя отдельного счёта (`Score.customName`).
    pub custom_names: BTreeMap<(String, String), Value>,
    /// Открытые trigger-счета: `(держатель, цель)`. Закрытый счёт `/trigger` не берёт.
    pub primed: BTreeSet<(String, String)>,
}

#[chunkwake_units::own_unit]
impl Scoreboard {
    /// Состояние для `data/chunkwake_scoreboard.json`.
    pub fn to_json(&self) -> Value {
        let objectives: Vec<Value> = self
            .objectives
            .values()
            .map(|o| {
                json!({
                    "name": o.name,
                    "display_name": o.display_name,
                    "criterion": match o.criterion {
                        Criterion::Dummy => "dummy",
                        Criterion::Trigger => "trigger",
                        Criterion::Other => "other",
                    },
                    "criteria": o.criteria,
                    "render_type": o.render_type,
                    "number_format": o.number_format.as_ref().map(format_json),
                    "display_auto_update": o.display_auto_update,
                })
            })
            .collect();
        let scores: Vec<Value> = self
            .scores
            .iter()
            .flat_map(|(objective, entries)| {
                entries.iter().map(move |(holder, value)| {
                    json!({"objective": objective, "holder": holder, "value": value})
                })
            })
            .collect();
        let score_formats: Vec<Value> = self
            .score_formats
            .iter()
            .map(|((holder, objective), format)| {
                json!({"holder": holder, "objective": objective, "format": format_json(format)})
            })
            .collect();
        let score_custom: Vec<Value> = self
            .custom_names
            .iter()
            .map(|((holder, objective), name)| {
                json!({"holder": holder, "objective": objective, "name": name})
            })
            .collect();
        let primed: Vec<Value> = self
            .primed
            .iter()
            .map(|(holder, objective)| json!({"holder": holder, "objective": objective}))
            .collect();
        json!({
            "objectives": objectives,
            "scores": scores,
            "display": self.display,
            "score_formats": score_formats,
            "score_custom": score_custom,
            "primed": primed,
        })
    }

    /// Обратное чтение; битые записи пропускаются.
    pub fn from_json(value: &Value) -> Option<Self> {
        let mut out = Scoreboard::default();
        if let Some(list) = value.get("objectives").and_then(Value::as_array) {
            for entry in list {
                let Some(name) = entry.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let criterion = match entry.get("criterion").and_then(Value::as_str) {
                    Some("trigger") => Criterion::Trigger,
                    Some("other") => Criterion::Other,
                    _ => Criterion::Dummy,
                };
                let display_name = entry
                    .get("display_name")
                    .cloned()
                    .unwrap_or_else(|| json!({"text": name}));
                out.objectives.insert(
                    name.to_owned(),
                    Objective {
                        name: name.to_owned(),
                        display_name,
                        criterion,
                        criteria: entry
                            .get("criteria")
                            .and_then(Value::as_str)
                            .unwrap_or("dummy")
                            .to_owned(),
                        render_type: entry
                            .get("render_type")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32,
                        number_format: entry.get("number_format").and_then(format_from),
                        display_auto_update: entry
                            .get("display_auto_update")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    },
                );
                out.scores.entry(name.to_owned()).or_default();
            }
        }
        if let Some(list) = value.get("scores").and_then(Value::as_array) {
            for entry in list {
                let (Some(objective), Some(holder), Some(score)) = (
                    entry.get("objective").and_then(Value::as_str),
                    entry.get("holder").and_then(Value::as_str),
                    entry.get("value").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                out.scores
                    .entry(objective.to_owned())
                    .or_default()
                    .insert(holder.to_owned(), score as i32);
            }
        }
        if let Some(display) = value.get("display").and_then(Value::as_object) {
            for (slot, name) in display {
                if let Some(name) = name.as_str() {
                    out.display.insert(slot.clone(), name.to_owned());
                }
            }
        }
        if let Some(list) = value.get("score_formats").and_then(Value::as_array) {
            for entry in list {
                let (Some(holder), Some(objective), Some(format)) = (
                    entry.get("holder").and_then(Value::as_str),
                    entry.get("objective").and_then(Value::as_str),
                    entry.get("format").and_then(format_from),
                ) else {
                    continue;
                };
                out.score_formats
                    .insert((holder.to_owned(), objective.to_owned()), format);
            }
        }
        if let Some(list) = value.get("score_custom").and_then(Value::as_array) {
            for entry in list {
                let (Some(holder), Some(objective), Some(name)) = (
                    entry.get("holder").and_then(Value::as_str),
                    entry.get("objective").and_then(Value::as_str),
                    entry.get("name"),
                ) else {
                    continue;
                };
                out.custom_names
                    .insert((holder.to_owned(), objective.to_owned()), name.clone());
            }
        }
        if let Some(list) = value.get("primed").and_then(Value::as_array) {
            for entry in list {
                if let (Some(holder), Some(objective)) = (
                    entry.get("holder").and_then(Value::as_str),
                    entry.get("objective").and_then(Value::as_str),
                ) {
                    out.primed.insert((holder.to_owned(), objective.to_owned()));
                }
            }
        }
        Some(out)
    }

    /// Цели, показанные хотя бы в одном слоте: только о них знает клиент.
    pub fn tracked(&self) -> impl Iterator<Item = &str> {
        self.display
            .values()
            .filter(|name| self.objectives.contains_key(*name))
            .map(String::as_str)
    }

    pub fn is_tracked(&self, name: &str) -> bool {
        self.tracked().any(|shown| shown == name)
    }

    /// Значение счёта; `None` — нет такого держателя или цели.
    pub fn get(&self, holder: &str, objective: &str) -> Option<i32> {
        self.scores
            .get(objective)
            .and_then(|m| m.get(holder).copied())
    }

    /// Ставит значение: `None` — снять счёт.
    pub fn set(&mut self, holder: &str, objective: &str, value: Option<i32>) -> bool {
        if !self.objectives.contains_key(objective) {
            return false;
        }
        let entry = self.scores.entry(objective.to_owned()).or_default();
        match value {
            Some(v) => {
                entry.insert(holder.to_owned(), v);
                true
            }
            None => {
                let key = (holder.to_owned(), objective.to_owned());
                self.primed.remove(&key);
                self.custom_names.remove(&key);
                self.score_formats.remove(&key);
                entry.remove(holder).is_some()
            }
        }
    }

    /// Критерий цели. `None` — цели нет.
    pub fn criterion(&self, name: &str) -> Option<Criterion> {
        self.objectives
            .get(name)
            .map(|objective| objective.criterion)
    }

    /// `/scoreboard players enable`: открывает trigger и ставит 0.
    ///
    /// `Ok(false)` — уже открыт. `Err(false)` — цель не trigger. `Err(true)` — цели нет.
    pub fn enable_trigger(&mut self, holder: &str, objective: &str) -> Result<bool, bool> {
        match self.criterion(objective) {
            None => return Err(true),
            Some(Criterion::Trigger) => {}
            Some(_) => return Err(false),
        }
        let key = (holder.to_owned(), objective.to_owned());
        if !self.primed.insert(key) {
            return Ok(false);
        }
        self.set(holder, objective, Some(0));
        Ok(true)
    }

    /// `/trigger`: забирает открытый счёт и ставит новое значение.
    ///
    /// `Err(true)` — цели нет, `Err(false)` — это не trigger или он закрыт.
    pub fn pull_trigger(
        &mut self,
        holder: &str,
        objective: &str,
        value: i32,
        add: bool,
    ) -> Result<i32, bool> {
        match self.criterion(objective) {
            None => return Err(true),
            Some(Criterion::Trigger) => {}
            Some(_) => return Err(false),
        }
        let key = (holder.to_owned(), objective.to_owned());
        if !self.primed.remove(&key) {
            return Err(false);
        }
        let current = self.get(holder, objective).unwrap_or(0);
        let next = if add {
            current.saturating_add(value)
        } else {
            value
        };
        self.set(holder, objective, Some(next));
        Ok(next)
    }

    /// Добавляет цель; `false` — имя занято.
    pub fn add_objective(&mut self, objective: Objective) -> bool {
        if self.objectives.contains_key(&objective.name) {
            return false;
        }
        self.scores.entry(objective.name.clone()).or_default();
        self.objectives.insert(objective.name.clone(), objective);
        true
    }

    /// Меняет подпись или способ рисования; `false` — цели нет.
    pub fn modify(&mut self, name: &str, display: Option<Value>, render: Option<i32>) -> bool {
        let Some(objective) = self.objectives.get_mut(name) else {
            return false;
        };
        if let Some(display) = display {
            objective.display_name = display;
        }
        if let Some(render) = render {
            objective.render_type = render;
        }
        true
    }

    /// Ставит или сбрасывает формат числа цели.
    pub fn set_format(
        &mut self,
        name: &str,
        format: Option<chunkwake_protocol::play::NumberFormat>,
    ) -> bool {
        let Some(objective) = self.objectives.get_mut(name) else {
            return false;
        };
        objective.number_format = format;
        true
    }

    /// `set_score` со своим именем и форматом числа, если они заданы.
    pub fn value_packet(&self, id: i32, holder: &str, objective: &str, value: i32) -> Vec<u8> {
        let key = (holder.to_owned(), objective.to_owned());
        chunkwake_protocol::play::set_score(
            id,
            holder,
            objective,
            value,
            self.custom_names.get(&key),
            self.score_formats.get(&key),
        )
    }

    /// Формат одного держателя. Цели нет — `false`.
    pub fn set_score_format(
        &mut self,
        holder: &str,
        objective: &str,
        format: Option<chunkwake_protocol::play::NumberFormat>,
    ) -> bool {
        if !self.objectives.contains_key(objective) {
            return false;
        }
        let key = (holder.to_owned(), objective.to_owned());
        match format {
            Some(format) => {
                self.score_formats.insert(key, format);
            }
            None => {
                self.score_formats.remove(&key);
            }
        }
        true
    }

    /// Подпись одного счёта. `None` сбрасывает её. Цели нет — `false`.
    ///
    /// Счёта ещё нет — ваниль заводит его нулём, иначе подпись некуда показать.
    pub fn set_score_name(&mut self, holder: &str, objective: &str, name: Option<Value>) -> bool {
        if !self.objectives.contains_key(objective) {
            return false;
        }
        let key = (holder.to_owned(), objective.to_owned());
        match name {
            Some(name) => {
                self.custom_names.insert(key, name);
            }
            None => {
                self.custom_names.remove(&key);
            }
        }
        if self.get(holder, objective).is_none() {
            self.set(holder, objective, Some(0));
        }
        true
    }

    /// Копирует имя держателя, если у цели включено `displayAutoUpdate`.
    pub fn apply_auto_name(&mut self, holder: &str, objective: &str, name: &Value) -> bool {
        if !self
            .objectives
            .get(objective)
            .is_some_and(|objective| objective.display_auto_update)
        {
            return false;
        }
        let key = (holder.to_owned(), objective.to_owned());
        if self.custom_names.get(&key) == Some(name) {
            return false;
        }
        self.custom_names.insert(key, name.clone());
        true
    }

    /// Ставит `displayAutoUpdate`. `None` — цели нет, `Some(false)` — уже так.
    pub fn set_display_auto_update(&mut self, name: &str, value: bool) -> Option<bool> {
        let objective = self.objectives.get_mut(name)?;
        if objective.display_auto_update == value {
            return Some(false);
        }
        objective.display_auto_update = value;
        Some(true)
    }

    /// Убирает цель вместе со значениями; `false` — такой не было.
    pub fn remove_objective(&mut self, name: &str) -> bool {
        self.scores.remove(name);
        self.display.retain(|_, value| value != name);
        self.score_formats
            .retain(|(_, objective), _| objective != name);
        self.custom_names
            .retain(|(_, objective), _| objective != name);
        self.primed.retain(|(_, objective)| objective != name);
        self.objectives.remove(name).is_some()
    }

    /// Список значений цели по убыванию (как сайдбар).
    pub fn sorted(&self, objective: &str) -> Vec<(String, i32)> {
        let mut out: Vec<(String, i32)> = self
            .scores
            .get(objective)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), *v)).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }
}

fn format_json(format: &chunkwake_protocol::play::NumberFormat) -> Value {
    match format {
        chunkwake_protocol::play::NumberFormat::Blank => json!({"kind": "blank"}),
        chunkwake_protocol::play::NumberFormat::Styled(value) => {
            json!({"kind": "styled", "value": value})
        }
        chunkwake_protocol::play::NumberFormat::Fixed(value) => {
            json!({"kind": "fixed", "value": value})
        }
    }
}

fn format_from(value: &Value) -> Option<chunkwake_protocol::play::NumberFormat> {
    match value.get("kind").and_then(Value::as_str)? {
        "blank" => Some(chunkwake_protocol::play::NumberFormat::Blank),
        "styled" => Some(chunkwake_protocol::play::NumberFormat::Styled(
            value.get("value")?.clone(),
        )),
        "fixed" => Some(chunkwake_protocol::play::NumberFormat::Fixed(
            value.get("value")?.clone(),
        )),
        _ => None,
    }
}

/// `/scoreboard objectives …`: подкоманда приходит из [`Call::path`].
pub(super) fn objectives(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(sub) = call
        .path
        .get(1)
        .map(String::as_str)
        .or_else(|| input.word())
    else {
        return usage("/scoreboard objectives <add|remove|list|setdisplay>");
    };
    match sub {
        "add" => {
            let (Some(name), Some(criterion)) = (input.word(), input.word()) else {
                return usage("/scoreboard objectives add <objective> <criterion> [displayName]");
            };
            let Some(parsed) = Criterion::parse(criterion) else {
                return call.syntax(
                    "scoreboard",
                    criterion,
                    true,
                    "argument.criteria.invalid",
                    vec![json!(criterion)],
                );
            };
            let display = match input.word() {
                Some(raw) => serde_json::from_str(raw).unwrap_or_else(|_| json!({"text": raw})),
                None => json!({"text": name}),
            };
            let criteria = criterion
                .strip_prefix("minecraft:")
                .unwrap_or(criterion)
                .to_owned();
            let objective = Objective {
                name: name.to_owned(),
                display_name: display,
                criterion: parsed,
                criteria,
                render_type: 0,
                number_format: None,
                display_auto_update: false,
            };
            let shown = objective_hover(name, &objective.display_name);
            if ctx.plan.add_objective(objective) {
                success(
                    "commands.scoreboard.objectives.add.success",
                    vec![shown],
                    ctx.plan.objective_names().len() as i32,
                )
            } else {
                failed("commands.scoreboard.objectives.add.duplicate", Vec::new())
            }
        }
        "remove" => {
            let Some(name) = input.word() else {
                return usage("/scoreboard objectives remove <objective>");
            };
            let Some(display) = ctx.plan.objective_display_name(name) else {
                return objective_not_found(name);
            };
            ctx.plan.remove_objective(name);
            success(
                "commands.scoreboard.objectives.remove.success",
                vec![objective_hover(name, &display)],
                ctx.plan.objective_names().len() as i32,
            )
        }
        "list" => {
            let names = ctx.plan.objective_names();
            if names.is_empty() {
                return report("commands.scoreboard.objectives.list.empty", Vec::new(), 0);
            }
            let shown: Vec<Value> = names
                .iter()
                .map(|name| {
                    let display = ctx
                        .plan
                        .objective_display_name(name)
                        .unwrap_or_else(|| json!({"text": name}));
                    objective_hover(name, &display)
                })
                .collect();
            report(
                "commands.scoreboard.objectives.list.success",
                vec![Value::from(names.len()), comma_list(shown)],
                names.len() as i32,
            )
        }
        "setdisplay" => {
            let Some(slot) = input.word() else {
                return usage("/scoreboard objectives setdisplay <slot> [objective]");
            };
            if !is_display_slot(slot) {
                return call.syntax(
                    "scoreboard",
                    slot,
                    true,
                    "argument.scoreboardDisplaySlot.invalid",
                    vec![json!(slot)],
                );
            }
            let shown = ctx.plan.displayed_objective(slot);
            match input.word() {
                None => {
                    if !ctx.plan.clear_objective_display(slot) {
                        return failed(
                            "commands.scoreboard.objectives.display.alreadyEmpty",
                            Vec::new(),
                        );
                    }
                    success(
                        "commands.scoreboard.objectives.display.cleared",
                        vec![json!(slot)],
                        0,
                    )
                }
                Some(name) if shown.as_deref() == Some(name) => failed(
                    "commands.scoreboard.objectives.display.alreadySet",
                    Vec::new(),
                ),
                Some(name) => {
                    if !ctx.plan.set_objective_display(slot, name) {
                        return objective_not_found(name);
                    }
                    let display = ctx
                        .plan
                        .objective_display_name(name)
                        .unwrap_or_else(|| json!({"text": name}));
                    success(
                        "commands.scoreboard.objectives.display.set",
                        vec![json!(slot), objective_hover(name, &display)],
                        0,
                    )
                }
            }
        }
        "modify" => {
            let Some(name) = input.word() else {
                return usage(
                    "/scoreboard objectives modify <objective> <displayname|rendertype> …",
                );
            };
            let Some(field) = input.word() else {
                return usage(
                    "/scoreboard objectives modify <objective> <displayname|rendertype> …",
                );
            };
            let (display, render) = match field {
                "displayname" => {
                    let raw = input.rest().trim();
                    if raw.is_empty() {
                        return usage(
                            "/scoreboard objectives modify <objective> displayname <name>",
                        );
                    }
                    let display =
                        serde_json::from_str(raw).unwrap_or_else(|_| json!({"text": raw}));
                    (Some(display), None)
                }
                "rendertype" => {
                    let Some(kind) = input.word() else {
                        return usage(
                            "/scoreboard objectives modify <objective> rendertype <integer|hearts>",
                        );
                    };
                    let render = match kind {
                        "integer" => 0,
                        "hearts" => 1,
                        _ => {
                            return usage(
                                "/scoreboard objectives modify <objective> rendertype <integer|hearts>",
                            );
                        }
                    };
                    (None, Some(render))
                }
                "numberformat" => {
                    let format = match read_number_format(&mut input) {
                        Ok(format) => format,
                        Err(outcome) => return outcome,
                    };
                    let key = if format.is_some() {
                        "commands.scoreboard.objectives.modify.objectiveFormat.set"
                    } else {
                        "commands.scoreboard.objectives.modify.objectiveFormat.clear"
                    };
                    if ctx.plan.set_objective_format(name, format) {
                        return success(key, vec![json!({"text": name})], 0);
                    }
                    return objective_not_found(name);
                }
                "displayautoupdate" => {
                    let Some(word) = input.word() else {
                        return usage(
                            "/scoreboard objectives modify <objective> displayautoupdate <true|false>",
                        );
                    };
                    let Some(value) = (match word {
                        "true" => Some(true),
                        "false" => Some(false),
                        _ => None,
                    }) else {
                        return usage(
                            "/scoreboard objectives modify <objective> displayautoupdate <true|false>",
                        );
                    };
                    let display = ctx
                        .plan
                        .objective_display_name(name)
                        .unwrap_or_else(|| json!({"text": name}));
                    return match ctx.plan.set_display_auto_update(name, value) {
                        None => Outcome::Feedback(translate(
                            "arguments.objective.notFound",
                            vec![json!({"text": name})],
                        )),
                        Some(false) => Outcome::Silent,
                        Some(true) => {
                            let key = if value {
                                "commands.scoreboard.objectives.modify.displayAutoUpdate.enable"
                            } else {
                                "commands.scoreboard.objectives.modify.displayAutoUpdate.disable"
                            };
                            Outcome::Feedback(translate(
                                key,
                                vec![json!({"text": name}), objective_hover(name, &display)],
                            ))
                        }
                    };
                }
                _ => {
                    return usage(
                        "/scoreboard objectives modify <objective> <displayname|rendertype> …",
                    );
                }
            };
            let renamed = display.clone();
            if !ctx.plan.modify_objective(name, display, render) {
                return objective_not_found(name);
            }
            let shown = ctx
                .plan
                .objective_display_name(name)
                .unwrap_or_else(|| json!({"text": name}));
            match renamed {
                Some(display) => success(
                    "commands.scoreboard.objectives.modify.displayname",
                    vec![json!({"text": name}), objective_hover(name, &display)],
                    0,
                ),
                None => success(
                    "commands.scoreboard.objectives.modify.rendertype",
                    vec![objective_hover(name, &shown)],
                    0,
                ),
            }
        }
        _ => usage("/scoreboard objectives <add|remove|list|setdisplay>"),
    }
}

/// `/scoreboard players …`.
pub(super) fn players(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    if call.path.get(1).map(String::as_str) == Some("display") {
        return display_score(ctx, call);
    }
    let mut input = call.t();
    let Some(sub) = call
        .path
        .get(1)
        .map(String::as_str)
        .or_else(|| input.word())
    else {
        return usage("/scoreboard players <set|add|remove|reset|list>");
    };
    if sub == "list" {
        return players_list(ctx, &mut input);
    }
    if sub == "reset" {
        let Some(holder) = input.word() else {
            return usage("/scoreboard players reset <targets> [<objective>]");
        };
        let holders = ctx.plan.score_holders(holder);
        let objective = input.word().map(str::to_owned);
        return reset_scores(ctx, &holders, objective.as_deref());
    }
    let (Some(holder), Some(objective)) = (input.word(), input.word()) else {
        return usage("/scoreboard players <set|add|remove|reset|list> <targets> <objective>");
    };
    let holders = ctx.plan.score_holders(holder);
    match sub {
        "set" | "add" | "remove" => {
            let Some(value) = input.word().and_then(|t| t.parse::<i32>().ok()) else {
                return usage("/scoreboard players set <targets> <objective> <score>");
            };
            let Some(display) = ctx.plan.objective_display_name(objective) else {
                return objective_not_found(objective);
            };
            if holders.is_empty() {
                return score_error("argument.scoreHolder.empty", Vec::new());
            }
            // `CommandResponseTracker`: результат — сумма новых счётов.
            let (mut total, mut last) = (0i32, 0);
            for holder in &holders {
                let current = ctx.plan.score(holder, objective).unwrap_or(0);
                last = match sub {
                    "set" => value,
                    "add" => current.saturating_add(value),
                    _ => current.saturating_sub(value),
                };
                ctx.plan.set_score(holder, objective, Some(last));
                total = total.wrapping_add(last);
            }
            let shown = objective_hover(objective, &display);
            let single = holders.len() == 1;
            let who = if single {
                json!({"text": &holders[0]})
            } else {
                Value::from(holders.len())
            };
            let key = format!(
                "commands.scoreboard.players.{sub}.success.{}",
                if single { "single" } else { "multiple" }
            );
            let with = match (sub, single) {
                ("set", _) => vec![shown, who, Value::from(value)],
                (_, true) => vec![Value::from(value), shown, who, Value::from(last)],
                _ => vec![Value::from(value), shown, who],
            };
            success(&key, with, total)
        }
        "enable" => enable_scores(ctx, &holders, objective),
        "get" => {
            // `ScoreboardCommand.getScore`: одна цель, значение и цель в
            // ответе; отсутствие счёта — `commands.scoreboard.players.get.null`.
            let Some(display) = ctx.plan.objective_display_name(objective) else {
                return objective_not_found(objective);
            };
            let Some(holder) = holders.first() else {
                return score_error("argument.entity.notfound.entity", Vec::new());
            };
            let Some(value) = ctx.plan.score(holder, objective) else {
                return score_error(
                    "commands.scoreboard.players.get.null",
                    vec![json!({"text": objective}), json!({"text": holder})],
                );
            };
            Outcome::Feedback(translate(
                "commands.scoreboard.players.get.success",
                vec![json!({"text": holder}), Value::from(value), display],
            ))
        }
        "operation" => {
            let target_objective = objective.to_owned();
            players_operation(ctx, &holders, &target_objective, &mut input)
        }
        _ => usage("/scoreboard players <set|add|remove|reset|enable|list>"),
    }
}

/// `/scoreboard players reset <targets> [<objective>]`: без цели снимает все
/// счета держателей, с целью — один счёт. Как `resetScore`/`resetScores`,
/// сообщение об успехе уходит даже без существовавшего счёта.
fn reset_scores(ctx: &Context<'_>, holders: &[String], objective: Option<&str>) -> Outcome {
    if holders.is_empty() {
        return score_error("argument.entity.notfound.entity", Vec::new());
    }
    let count = holders.len() as i32;
    let multiple = holders.len() != 1;
    if let Some(objective) = objective {
        let Some(display) = ctx.plan.objective_display_name(objective) else {
            return objective_not_found(objective);
        };
        for holder in holders {
            ctx.plan.set_score(holder, objective, None);
        }
        let (key, with) = if multiple {
            (
                "commands.scoreboard.players.reset.specific.multiple",
                vec![display, Value::from(count)],
            )
        } else {
            (
                "commands.scoreboard.players.reset.specific.single",
                vec![display, json!({"text": &holders[0]})],
            )
        };
        Outcome::Feedback(translate(key, with))
    } else {
        for holder in holders {
            ctx.plan.reset_holder_scores(holder);
        }
        let (key, with) = if multiple {
            (
                "commands.scoreboard.players.reset.all.multiple",
                vec![Value::from(count)],
            )
        } else {
            (
                "commands.scoreboard.players.reset.all.single",
                vec![json!({"text": &holders[0]})],
            )
        };
        Outcome::Feedback(translate(key, with))
    }
}

/// `/scoreboard players list [target]`: без цели — все отслеживаемые
/// держатели счёта, с целью — её счета по целям. Заголовок и строки
/// отдаются одним составным компонентом (в ванили — несколько сообщений).
fn players_list(ctx: &Context<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    match input.word() {
        None => {
            let holders = ctx.plan.objective_holders();
            if holders.is_empty() {
                return Outcome::Feedback(translate(
                    "commands.scoreboard.players.list.empty",
                    Vec::new(),
                ));
            }
            let count = holders.len();
            let list = holders.join(", ");
            Outcome::Feedback(translate(
                "commands.scoreboard.players.list.success",
                vec![Value::from(count as i32), json!({"text": list})],
            ))
        }
        Some(token) => {
            let holders = ctx.plan.score_holders(token);
            let Some(holder) = holders.first() else {
                return score_error("argument.entity.notfound.entity", Vec::new());
            };
            let scores = ctx.plan.score_list(holder);
            if scores.is_empty() {
                return Outcome::Feedback(translate(
                    "commands.scoreboard.players.list.entity.empty",
                    vec![json!({"text": holder})],
                ));
            }
            let count = scores.len();
            let mut entries = Vec::new();
            for (index, (objective, value)) in scores.iter().enumerate() {
                if index > 0 {
                    entries.push(json!({"text": "\n"}));
                }
                let display = ctx
                    .plan
                    .objective_display_name(objective)
                    .unwrap_or_else(|| json!({"text": objective}));
                entries.push(translate(
                    "commands.scoreboard.players.list.entity.entry",
                    vec![display, Value::from(*value)],
                ));
            }
            let mut header = translate(
                "commands.scoreboard.players.list.entity.success",
                vec![json!({"text": holder}), Value::from(count as i32)],
            );
            if let Some(object) = header.as_object_mut() {
                object.insert("extra".into(), Value::Array(entries));
            }
            Outcome::Feedback(header)
        }
    }
}

/// Красная ошибка команды счёта.
fn score_error(key: &str, with: Vec<Value>) -> Outcome {
    let mut component = json!({"translate": key});
    if !with.is_empty() {
        component["with"] = Value::Array(with);
    }
    component["color"] = Value::String("red".into());
    Outcome::Feedback(component)
}

fn objective_not_found(name: &str) -> Outcome {
    score_error("arguments.objective.notFound", vec![json!({"text": name})])
}

/// `OperationArgument$SimpleOperation` и обмен `><`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScoreOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Min,
    Max,
    Swap,
}

#[chunkwake_units::own_unit]
impl ScoreOp {
    fn parse(token: &str) -> Option<Self> {
        Some(match token {
            "=" => Self::Assign,
            "+=" => Self::Add,
            "-=" => Self::Sub,
            "*=" => Self::Mul,
            "/=" => Self::Div,
            "%=" => Self::Mod,
            "<" => Self::Min,
            ">" => Self::Max,
            "><" => Self::Swap,
            _ => return None,
        })
    }
}

/// `Math.floorDiv` для `int`: округление к минус бесконечности.
fn floor_div(a: i32, b: i32) -> i32 {
    let q = a.wrapping_div(b);
    let r = a.wrapping_rem(b);
    if r != 0 && ((r < 0) != (b < 0)) {
        q.wrapping_sub(1)
    } else {
        q
    }
}

/// `Mth.positiveModulo` (`Math.floorMod`): остаток знака делителя.
fn floor_mod(a: i32, b: i32) -> i32 {
    let r = a.wrapping_rem(b);
    if r != 0 && ((r < 0) != (b < 0)) {
        r.wrapping_add(b)
    } else {
        r
    }
}

/// `/scoreboard players operation <targets> <targetObjective> <op> <source>
/// <sourceObjective>`: операции по байткоду `OperationArgument`, включая
/// `><` (обмен) и `arguments.operation.div0` при нулевом источнике.
fn players_operation(
    ctx: &Context<'_>,
    targets: &[String],
    target_objective: &str,
    input: &mut super::args::Input<'_>,
) -> Outcome {
    const USAGE: &str = "/scoreboard players operation <targets> <targetObjective> <operation> <source> <sourceObjective>";
    let Some(op_token) = input.word() else {
        return usage(USAGE);
    };
    let Some(op) = ScoreOp::parse(op_token) else {
        return score_error("arguments.operation.invalid", Vec::new());
    };
    let (Some(source), Some(source_objective)) = (input.word(), input.word()) else {
        return usage(USAGE);
    };
    let Some(target_display) = ctx.plan.objective_display_name(target_objective) else {
        return objective_not_found(target_objective);
    };
    if ctx.plan.objective_display_name(source_objective).is_none() {
        return objective_not_found(source_objective);
    }
    let sources = ctx.plan.score_holders(source);
    if targets.is_empty() || sources.is_empty() {
        return score_error("argument.entity.notfound.entity", Vec::new());
    }
    let mut last_value = 0;
    for target in targets {
        let mut current = ctx.plan.score(target, target_objective).unwrap_or(0);
        for source_holder in &sources {
            let source_value = ctx.plan.score(source_holder, source_objective).unwrap_or(0);
            match op {
                ScoreOp::Assign => current = source_value,
                ScoreOp::Add => current = current.wrapping_add(source_value),
                ScoreOp::Sub => current = current.wrapping_sub(source_value),
                ScoreOp::Mul => current = current.wrapping_mul(source_value),
                ScoreOp::Div => {
                    if source_value == 0 {
                        return score_error("arguments.operation.div0", Vec::new());
                    }
                    current = floor_div(current, source_value);
                }
                ScoreOp::Mod => {
                    if source_value == 0 {
                        return score_error("arguments.operation.div0", Vec::new());
                    }
                    current = floor_mod(current, source_value);
                }
                ScoreOp::Min => current = current.min(source_value),
                ScoreOp::Max => current = current.max(source_value),
                ScoreOp::Swap => {
                    // `OperationArgument.lambda$getOperation$0`: обменять
                    // значения цели и источника.
                    ctx.plan
                        .set_score(source_holder, source_objective, Some(current));
                    current = source_value;
                }
            }
        }
        ctx.plan.set_score(target, target_objective, Some(current));
        last_value = current;
    }
    if let [only] = targets {
        Outcome::Feedback(translate(
            "commands.scoreboard.players.operation.success.single",
            vec![
                target_display,
                json!({"text": only}),
                Value::from(last_value),
            ],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.scoreboard.players.operation.success.multiple",
            vec![target_display, Value::from(targets.len() as i32)],
        ))
    }
}

/// `/scoreboard players enable <targets> <objective>`: открывает trigger.
fn enable_scores(ctx: &Context<'_>, holders: &[String], objective: &str) -> Outcome {
    let mut changed = 0;
    let mut missing = false;
    let mut invalid = false;
    for holder in holders {
        match ctx.plan.enable_trigger(holder, objective) {
            Ok(true) => changed += 1,
            Ok(false) => {}
            Err(true) => missing = true,
            Err(false) => invalid = true,
        }
    }
    if missing {
        return Outcome::Feedback(translate(
            "arguments.objective.notFound",
            vec![json!({"text": objective})],
        ));
    }
    if invalid {
        return Outcome::Feedback(translate(
            "commands.scoreboard.players.enable.invalid",
            Vec::new(),
        ));
    }
    if changed == 0 {
        return Outcome::Feedback(translate(
            "commands.scoreboard.players.enable.failed",
            Vec::new(),
        ));
    }
    let key = if changed == 1 {
        "commands.scoreboard.players.enable.success.single"
    } else {
        "commands.scoreboard.players.enable.success.multiple"
    };
    Outcome::Feedback(translate(
        key,
        vec![
            json!({"text": holders.join(", ")}),
            json!({"text": objective}),
            Value::from(changed),
        ],
    ))
}

/// `/scoreboard players display <name|numberformat> …`.
fn display_score(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.get(2).map(String::as_str) {
        Some("numberformat") => display_number_format(ctx, call),
        Some("name") => display_name(ctx, call),
        _ => usage("/scoreboard players display <name|numberformat> <targets> <objective>"),
    }
}

/// `/scoreboard players display name <targets> <objective> [<name>]`.
fn display_name(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let (Some(holder), Some(objective)) = (input.word(), input.word()) else {
        return usage("/scoreboard players display name <targets> <objective> [<name>]");
    };
    let raw = input.rest().trim();
    let name = if raw.is_empty() {
        None
    } else {
        Some(component_value(raw))
    };
    let holders = ctx.plan.score_holders(holder);
    let mut changed = 0;
    for holder in &holders {
        if ctx.plan.set_score_name(holder, objective, name.clone()) {
            changed += 1;
        }
    }
    if changed == 0 {
        return Outcome::Feedback(translate(
            "arguments.objective.notFound",
            vec![json!({"text": objective})],
        ));
    }
    let single = holders.len() == 1;
    let (key, with) = match &name {
        Some(name) if single => (
            "commands.scoreboard.players.display.name.set.success.single",
            vec![
                name.clone(),
                json!({"text": &holders[0]}),
                json!({"text": objective}),
            ],
        ),
        Some(name) => (
            "commands.scoreboard.players.display.name.set.success.multiple",
            vec![
                name.clone(),
                Value::from(changed),
                json!({"text": objective}),
            ],
        ),
        None if single => (
            "commands.scoreboard.players.display.name.clear.success.single",
            vec![json!({"text": &holders[0]}), json!({"text": objective})],
        ),
        None => (
            "commands.scoreboard.players.display.name.clear.success.multiple",
            vec![Value::from(changed), json!({"text": objective})],
        ),
    };
    Outcome::Feedback(translate(key, with))
}

/// `/scoreboard players display numberformat <targets> <objective> […]`.
fn display_number_format(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let (Some(holder), Some(objective)) = (input.word(), input.word()) else {
        return usage("/scoreboard players display numberformat <targets> <objective>");
    };
    let format = match read_number_format(&mut input) {
        Ok(format) => format,
        Err(outcome) => return outcome,
    };
    if ctx.plan.objective_display_name(objective).is_none() {
        return objective_not_found(objective);
    }
    let holders = ctx.plan.score_holders(holder);
    if holders.is_empty() {
        return score_error("argument.scoreHolder.empty", Vec::new());
    }
    for holder in &holders {
        ctx.plan.set_score_format(holder, objective, format.clone());
    }
    let single = holders.len() == 1;
    let key = format!(
        "commands.scoreboard.players.display.numberFormat.{}.success.{}",
        if format.is_some() { "set" } else { "clear" },
        if single { "single" } else { "multiple" }
    );
    let who = if single {
        json!({"text": &holders[0]})
    } else {
        Value::from(holders.len())
    };
    success(
        &key,
        vec![who, json!({"text": objective})],
        holders.len() as i32,
    )
}

/// Голый `numberformat` сбрасывает формат. Дальше — `blank`, `fixed`, `styled`.
fn read_number_format(
    input: &mut super::args::Input<'_>,
) -> Result<Option<chunkwake_protocol::play::NumberFormat>, Outcome> {
    Ok(match input.word() {
        None => None,
        Some("blank") => Some(chunkwake_protocol::play::NumberFormat::Blank),
        Some("fixed") => {
            let raw = input.rest().trim();
            if raw.is_empty() {
                return Err(usage("/scoreboard … numberformat fixed <component>"));
            }
            Some(chunkwake_protocol::play::NumberFormat::Fixed(
                component_value(raw),
            ))
        }
        Some("styled") => {
            let raw = input.rest().trim();
            let Ok(style) = serde_json::from_str::<Value>(raw) else {
                return Err(Outcome::Feedback(translate(
                    "argument.component.invalid",
                    vec![Value::String(raw.to_owned())],
                )));
            };
            Some(chunkwake_protocol::play::NumberFormat::Styled(style))
        }
        Some(_) => {
            return Err(usage(
                "/scoreboard … numberformat [blank|fixed <component>|styled <style>]",
            ));
        }
    })
}

/// `Objective.getFormattedDisplayName`: имя в квадратных скобках и подсказка с id.
fn objective_hover(name: &str, display: &Value) -> Value {
    let mut shown = display.clone();
    let hover = json!({
        "action": "show_text",
        "value": {"text": name}
    });
    if let Some(obj) = shown.as_object_mut() {
        obj.insert("hover_event".into(), hover);
    } else {
        shown = json!({"text": "", "extra": [display], "hover_event": hover});
    }
    json!({"translate": "chat.square_brackets", "with": [shown]})
}

/// `ComponentUtils.formatList`: элементы через серую запятую.
fn comma_list(items: Vec<Value>) -> Value {
    let mut extra = Vec::with_capacity(items.len() * 2);
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            extra.push(json!({"text": ", ", "color": "gray"}));
        }
        extra.push(item);
    }
    json!({"text": "", "extra": extra})
}

/// Имена `ScoreboardSlotArgument`.
fn is_display_slot(slot: &str) -> bool {
    matches!(slot, "list" | "sidebar" | "below_name")
        || slot.strip_prefix("sidebar.team.").is_some_and(|color| {
            matches!(
                color,
                "black"
                    | "dark_blue"
                    | "dark_green"
                    | "dark_aqua"
                    | "dark_red"
                    | "dark_purple"
                    | "gold"
                    | "gray"
                    | "dark_gray"
                    | "blue"
                    | "green"
                    | "aqua"
                    | "red"
                    | "light_purple"
                    | "yellow"
                    | "white"
            )
        })
}

fn component_value(raw: &str) -> Value {
    let raw = raw.trim();
    if (raw.starts_with('{') || raw.starts_with('[') || raw.starts_with('"'))
        && let Ok(value) = serde_json::from_str(raw)
    {
        return value;
    }
    json!({"text": raw})
}

/// `/scoreboard <objectives|players> …`: форма узлов сверена с ванильным
/// `commands.json` 26.3.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{
        GAMEMASTERS, int, objective, objective_criteria, score_holder, scoreboard_slot, word,
    };

    fn format_choices(handler: super::dispatch::Handler) -> Vec<Spec> {
        vec![
            Spec::literal_leaf("blank", GAMEMASTERS, handler),
            Spec::group(
                "fixed",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "contents",
                    GAMEMASTERS,
                    super::registry::component_parser(),
                    handler,
                )],
            ),
            Spec::group(
                "styled",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "style",
                    GAMEMASTERS,
                    chunkwake_protocol::text::Parser::Style,
                    handler,
                )],
            ),
        ]
    }
    fn number_format(handler: super::dispatch::Handler) -> Spec {
        Spec::exec(
            "numberformat",
            GAMEMASTERS,
            handler,
            format_choices(handler),
        )
    }

    // `<targets> <objective> [score]` — общий хвост `/scoreboard players`.
    let scored = |value: Option<chunkwake_protocol::text::Parser>| match value {
        Some(parser) => Spec::arg_group("objective", GAMEMASTERS, objective(), players)
            .with_children(vec![Spec::arg_leaf("score", GAMEMASTERS, parser, players)]),
        None => Spec::arg_leaf("objective", GAMEMASTERS, objective(), players),
    };
    let players_branch = |name: &str, value: Option<chunkwake_protocol::text::Parser>| {
        Spec::group(
            name,
            GAMEMASTERS,
            vec![
                Spec::arg_group("targets", GAMEMASTERS, score_holder(true), players)
                    .with_children(vec![scored(value)]),
            ],
        )
        .with_handler(players)
    };
    vec![
        Spec::group(
            "scoreboard",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "objectives",
                    GAMEMASTERS,
                    vec![
                        Spec::group(
                            "add",
                            GAMEMASTERS,
                            vec![
                                Spec::arg_group("objective", GAMEMASTERS, word(), objectives)
                                    .with_children(vec![
                                        Spec::arg_leaf(
                                            "criteria",
                                            GAMEMASTERS,
                                            objective_criteria(),
                                            objectives,
                                        )
                                        .with_children(
                                            vec![Spec::arg_leaf(
                                                "displayName",
                                                GAMEMASTERS,
                                                super::registry::component_parser(),
                                                objectives,
                                            )],
                                        ),
                                    ]),
                            ],
                        ),
                        Spec::exec("list", GAMEMASTERS, objectives, Vec::new()),
                        Spec::group(
                            "remove",
                            GAMEMASTERS,
                            vec![Spec::arg_leaf(
                                "objective",
                                GAMEMASTERS,
                                objective(),
                                objectives,
                            )],
                        ),
                        Spec::group(
                            "modify",
                            GAMEMASTERS,
                            vec![
                                super::dispatch::Spec::arg_group(
                                    "objective",
                                    GAMEMASTERS,
                                    objective(),
                                    objectives,
                                )
                                .with_children(vec![
                                    Spec::group(
                                        "displayname",
                                        GAMEMASTERS,
                                        vec![Spec::arg_leaf(
                                            "displayName",
                                            GAMEMASTERS,
                                            super::registry::component_parser(),
                                            objectives,
                                        )],
                                    ),
                                    Spec::group(
                                        "rendertype",
                                        GAMEMASTERS,
                                        vec![
                                            Spec::literal_leaf("integer", GAMEMASTERS, objectives),
                                            Spec::literal_leaf("hearts", GAMEMASTERS, objectives),
                                        ],
                                    ),
                                    number_format(objectives),
                                    Spec::group(
                                        "displayautoupdate",
                                        GAMEMASTERS,
                                        vec![Spec::arg_leaf(
                                            "value",
                                            GAMEMASTERS,
                                            super::registry::boolean(),
                                            objectives,
                                        )],
                                    ),
                                ]),
                            ],
                        ),
                        Spec::group(
                            "setdisplay",
                            GAMEMASTERS,
                            vec![
                                Spec::arg_leaf("slot", GAMEMASTERS, scoreboard_slot(), objectives)
                                    .with_children(vec![Spec::arg_leaf(
                                        "objective",
                                        GAMEMASTERS,
                                        objective(),
                                        objectives,
                                    )]),
                            ],
                        ),
                    ],
                ),
                Spec::group(
                    "players",
                    GAMEMASTERS,
                    vec![
                        players_branch("add", Some(int(0, i32::MAX))),
                        players_branch("remove", Some(int(0, i32::MAX))),
                        players_branch("set", Some(int(i32::MIN, i32::MAX))),
                        Spec::group(
                            "reset",
                            GAMEMASTERS,
                            vec![
                                Spec::arg_leaf("targets", GAMEMASTERS, score_holder(true), players)
                                    .with_children(vec![Spec::arg_leaf(
                                        "objective",
                                        GAMEMASTERS,
                                        objective(),
                                        players,
                                    )]),
                            ],
                        )
                        .with_handler(players),
                        Spec::group(
                            "get",
                            GAMEMASTERS,
                            vec![
                                Spec::arg_group(
                                    "target",
                                    GAMEMASTERS,
                                    score_holder(false),
                                    players,
                                )
                                .with_children(vec![
                                    Spec::arg_leaf("objective", GAMEMASTERS, objective(), players),
                                ]),
                            ],
                        )
                        .with_handler(players),
                        Spec::group(
                            "operation",
                            GAMEMASTERS,
                            vec![Spec::arg(
                                "targets",
                                GAMEMASTERS,
                                score_holder(true),
                                vec![Spec::arg(
                                    "targetObjective",
                                    GAMEMASTERS,
                                    objective(),
                                    vec![Spec::arg(
                                        "operation",
                                        GAMEMASTERS,
                                        chunkwake_protocol::text::Parser::Operation,
                                        vec![Spec::arg(
                                            "source",
                                            GAMEMASTERS,
                                            score_holder(true),
                                            vec![Spec::arg_leaf(
                                                "sourceObjective",
                                                GAMEMASTERS,
                                                objective(),
                                                players,
                                            )],
                                        )],
                                    )],
                                )],
                            )],
                        )
                        .with_handler(players),
                        Spec::group(
                            "enable",
                            GAMEMASTERS,
                            vec![Spec::arg(
                                "targets",
                                GAMEMASTERS,
                                score_holder(true),
                                vec![Spec::arg_leaf(
                                    "objective",
                                    GAMEMASTERS,
                                    objective(),
                                    players,
                                )],
                            )],
                        )
                        .with_handler(players),
                        // `list` исполняется и без цели; цель — один держатель.
                        Spec::exec(
                            "list",
                            GAMEMASTERS,
                            players,
                            vec![Spec::arg_leaf(
                                "target",
                                GAMEMASTERS,
                                score_holder(false),
                                players,
                            )],
                        ),
                        Spec::group(
                            "display",
                            GAMEMASTERS,
                            vec![
                                Spec::group(
                                    "name",
                                    GAMEMASTERS,
                                    vec![Spec::arg(
                                        "targets",
                                        GAMEMASTERS,
                                        score_holder(true),
                                        vec![
                                            Spec::arg_leaf(
                                                "objective",
                                                GAMEMASTERS,
                                                objective(),
                                                players,
                                            )
                                            .with_children(vec![Spec::arg_leaf(
                                                "name",
                                                GAMEMASTERS,
                                                super::registry::component_parser(),
                                                players,
                                            )]),
                                        ],
                                    )],
                                ),
                                Spec::group(
                                    "numberformat",
                                    GAMEMASTERS,
                                    vec![Spec::arg(
                                        "targets",
                                        GAMEMASTERS,
                                        score_holder(true),
                                        vec![
                                            Spec::arg_leaf(
                                                "objective",
                                                GAMEMASTERS,
                                                objective(),
                                                players,
                                            )
                                            .with_children(format_choices(players)),
                                        ],
                                    )],
                                )
                                .with_handler(players),
                            ],
                        ),
                    ],
                ),
            ],
        )
        .with_handler(dispatch),
    ]
}

/// `/scoreboard <objectives|players> …`.
pub(super) fn dispatch(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.first().map(String::as_str) {
        Some("objectives") => objectives(ctx, call),
        Some("players") => players(ctx, call),
        _ => usage("/scoreboard <objectives|players> …"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Scoreboard {
        let mut board = Scoreboard::default();
        board.add_objective(Objective {
            name: "kills".into(),
            display_name: json!({"text": "Kills"}),
            criterion: Criterion::Dummy,
            criteria: "dummy".into(),
            render_type: 0,
            number_format: None,
            display_auto_update: false,
        });
        board
    }

    #[test]
    fn json_roundtrip_keeps_objectives_scores_display_and_formats() {
        let mut board = board();
        board.set("Alice", "kills", Some(7));
        board.display.insert("sidebar".into(), "kills".into());
        board.score_formats.insert(
            ("Alice".into(), "kills".into()),
            chunkwake_protocol::play::NumberFormat::Fixed(json!({"text": "7"})),
        );
        board.primed.insert(("Alice".into(), "kills".into()));
        board.objectives.get_mut("kills").unwrap().number_format =
            Some(chunkwake_protocol::play::NumberFormat::Blank);
        let back = Scoreboard::from_json(&board.to_json()).unwrap();
        assert_eq!(
            back.objectives["kills"].display_name,
            json!({"text": "Kills"})
        );
        assert_eq!(back.get("Alice", "kills"), Some(7));
        assert_eq!(back.display["sidebar"], "kills");
        assert_eq!(
            back.score_formats[&("Alice".into(), "kills".into())],
            chunkwake_protocol::play::NumberFormat::Fixed(json!({"text": "7"}))
        );
        assert!(back.primed.contains(&("Alice".into(), "kills".into())));
        assert_eq!(
            back.objectives["kills"].number_format,
            Some(chunkwake_protocol::play::NumberFormat::Blank)
        );
    }

    #[test]
    fn value_packet_includes_the_score_format() {
        let mut board = board();
        board.set("Ada", "kills", Some(3));
        let plain = board.value_packet(7, "Ada", "kills", 3);
        let mut reader = chunkwake_protocol::Reader::new(&plain);
        assert_eq!(reader.var_int().unwrap(), 7);
        assert_eq!(reader.string(64).unwrap(), "Ada");
        assert_eq!(reader.string(64).unwrap(), "kills");
        assert_eq!(reader.var_int().unwrap(), 3);
        assert!(!reader.bool().unwrap());
        assert!(!reader.bool().unwrap());
        assert!(reader.remaining().is_empty());

        board.score_formats.insert(
            ("Ada".into(), "kills".into()),
            chunkwake_protocol::play::NumberFormat::Blank,
        );
        let formatted = board.value_packet(7, "Ada", "kills", 3);
        let mut reader = chunkwake_protocol::Reader::new(&formatted);
        assert_eq!(reader.var_int().unwrap(), 7);
        assert_eq!(reader.string(64).unwrap(), "Ada");
        assert_eq!(reader.string(64).unwrap(), "kills");
        assert_eq!(reader.var_int().unwrap(), 3);
        assert!(!reader.bool().unwrap());
        assert!(reader.bool().unwrap());
        assert_eq!(reader.var_int().unwrap(), 0);
        assert!(reader.remaining().is_empty());
    }

    #[test]
    fn value_packet_includes_the_display_name() {
        let mut board = board();
        board.set("Ada", "kills", Some(3));
        assert!(board.set_score_name("Ada", "kills", Some(json!({"text": "Miner"}))));
        let packet = board.value_packet(7, "Ada", "kills", 3);
        let mut reader = chunkwake_protocol::Reader::new(&packet);
        assert_eq!(reader.var_int().unwrap(), 7);
        assert_eq!(reader.string(64).unwrap(), "Ada");
        assert_eq!(reader.string(64).unwrap(), "kills");
        assert_eq!(reader.var_int().unwrap(), 3);
        assert!(reader.bool().unwrap());
        let name = chunkwake_protocol::text::read_component(&mut reader).unwrap();
        assert_eq!(name, json!({"text": "Miner"}));
        assert!(board.set("Ada", "kills", None));
        assert!(board.custom_names.is_empty());
        assert!(!board.set_score_name("Ada", "missing", Some(json!({"text": "x"}))));
    }

    #[test]
    fn set_get_and_sorted() {
        let mut board = board();
        assert!(board.set("Alice", "kills", Some(3)));
        assert!(board.set("Bob", "kills", Some(7)));
        assert_eq!(board.get("Alice", "kills"), Some(3));
        assert_eq!(
            board.sorted("kills"),
            vec![("Bob".into(), 7), ("Alice".into(), 3)]
        );
        assert!(board.set("Alice", "kills", None));
        assert_eq!(board.get("Alice", "kills"), None);
    }

    #[test]
    fn unknown_objective_is_rejected() {
        let mut board = board();
        assert!(!board.set("Alice", "nope", Some(1)));
        assert!(!board.add_objective(Objective {
            name: "kills".into(),
            display_name: json!({"text": "Kills"}),
            criterion: Criterion::Dummy,
            criteria: "dummy".into(),
            render_type: 0,
            number_format: None,
            display_auto_update: false,
        }));
    }

    #[test]
    fn removing_clears_display_and_scores() {
        let mut board = board();
        board.set("Alice", "kills", Some(1));
        board.display.insert("sidebar".into(), "kills".into());
        assert!(board.remove_objective("kills"));
        assert!(board.display.is_empty());
        assert!(!board.scores.contains_key("kills"));
        assert!(!board.remove_objective("kills"));
    }

    #[test]
    fn criteria_parse() {
        assert_eq!(Criterion::parse("dummy"), Some(Criterion::Dummy));
        assert_eq!(
            Criterion::parse("minecraft:trigger"),
            Some(Criterion::Trigger)
        );
        assert_eq!(Criterion::parse("minecraft:health"), Some(Criterion::Other));
        assert_eq!(Criterion::parse("Not Valid!"), None);
    }

    #[test]
    fn trigger_stays_closed_until_enabled() {
        let mut board = Scoreboard::default();
        board.add_objective(Objective {
            name: "trig".into(),
            display_name: json!({"text": "trig"}),
            criterion: Criterion::Trigger,
            criteria: "trigger".into(),
            render_type: 0,
            number_format: None,
            display_auto_update: false,
        });
        assert_eq!(board.pull_trigger("Ada", "trig", 1, true), Err(false));
        assert_eq!(board.enable_trigger("Ada", "trig"), Ok(true));
        assert_eq!(board.enable_trigger("Ada", "trig"), Ok(false));
        assert_eq!(board.pull_trigger("Ada", "trig", 1, true), Ok(1));
        assert_eq!(board.get("Ada", "trig"), Some(1));
        assert_eq!(board.pull_trigger("Ada", "trig", 1, true), Err(false));
        assert_eq!(board.enable_trigger("Ada", "kills"), Err(true));
    }
}
