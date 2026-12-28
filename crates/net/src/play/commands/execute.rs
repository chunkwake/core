//! `/execute`: цепочка стадий и запуск вложенной команды.
//!
//! Порядок ванильный (`BuildContexts`): сначала разбирается вся строка, потом
//! список источников целиком проходит стадию за стадией, и только затем каждый
//! оставшийся источник выполняет команду после `run` или последнее условие.
//! Стадия, которая может размножить источники (`as`, `at`, `if`, …), делает
//! цепочку ветвистой: с этого места отказы отдельных источников молчат.

use std::rc::Rc;

use super::Context;
use super::args::{self, Coord, Input};
use super::conditions::{Answer, Test};
use super::data::{self, Access, Place};
use super::dispatch::{Call, Outcome, Source, failed};
use super::nbt_path::NbtPath;
use super::selector::{Selector, Target};
use super::snbt;
use crate::play::{Dimension, PlayPlan};
use serde_json::{Value, json};
use uuid::Uuid;

/// Связи `execute on`. Пустые поля — связи нет, команда отвечает «сущность не найдена».
#[derive(Clone, Debug, Default)]
pub struct Links {
    pub vehicle: Option<Uuid>,
    pub passengers: Vec<Uuid>,
    pub owner: Option<Uuid>,
    pub leasher: Option<Uuid>,
    pub attacker: Option<Uuid>,
    pub controller: Option<Uuid>,
    pub origin: Option<Uuid>,
    pub target: Option<Uuid>,
}

/// Источник команды (`CommandSourceStack`): от чьего имени, где и куда смотрим.
#[derive(Clone)]
pub(super) struct Exec {
    pub(super) source: Source,
    pub(super) pos: [f64; 3],
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) dim: Dimension,
    /// `anchored eyes`: `^` и `facing` считаются от глаз сущности.
    eyes: bool,
    /// Куда писать результат (`CommandResultCallback.chain`).
    stores: Vec<Rc<Store>>,
}

#[chunkwake_units::own_unit]
impl Exec {
    fn of(ctx: &Context<'_>, source: &Source) -> Self {
        let (pos, yaw, pitch) = ctx.look(source);
        Self {
            source: source.clone(),
            pos,
            yaw,
            pitch,
            dim: ctx.plan.active_dimension(),
            eyes: ctx.anchor != 0.0,
            stores: Vec::new(),
        }
    }

    /// Высота точки привязки над источником (`EntityAnchorArgument.Anchor`).
    fn anchor(&self, plan: &PlayPlan) -> f64 {
        match self.source.uuid {
            Some(uuid) if self.eyes => plan
                .command_target(uuid)
                .map_or(0.0, |target| plan.eye_height(&target)),
            _ => 0.0,
        }
    }

    /// Мир глазами этого источника. Активное измерение ставит вызывающий.
    pub(super) fn context<'a>(&self, plan: &'a PlayPlan) -> Context<'a> {
        Context::at(plan, self.pos, self.yaw, self.pitch).anchored(self.anchor(plan))
    }

    /// `withEntity`: место, поворот и мир остаются прежними.
    fn with_entity(&self, ctx: &Context<'_>, target: &Target) -> Self {
        let mut next = self.clone();
        next.source.uuid = Some(target.uuid);
        next.source.name = ctx.plain_name(target);
        next
    }

    /// `facing`: поворот из точки привязки на `point`.
    fn facing(&self, plan: &PlayPlan, point: [f64; 3]) -> Self {
        let from = [self.pos[0], self.pos[1] + self.anchor(plan), self.pos[2]];
        let (yaw, pitch) = look_at(from, point);
        Self {
            yaw,
            pitch,
            ..self.clone()
        }
    }

    /// `storeResult`/`storeSuccess`: команда закончилась.
    fn finish(&self, plan: &PlayPlan, success: bool, result: i32) {
        for store in &self.stores {
            store.write(plan, success, result);
        }
    }
}

/// `store <result|success> …` с уже найденной целью.
struct Store {
    /// `result` пишет число команды, `success` — 0 или 1.
    result: bool,
    dim: Dimension,
    sink: Sink,
}

enum Sink {
    Score(Vec<String>, String),
    Bar { id: String, max: bool },
    Data(Access, NbtPath, &'static str, f64),
}

#[chunkwake_units::own_unit]
impl Store {
    fn write(&self, plan: &PlayPlan, success: bool, result: i32) {
        let value = if self.result {
            result
        } else {
            i32::from(success)
        };
        let _there = crate::play::enter_dim(self.dim);
        match &self.sink {
            Sink::Score(names, objective) => {
                for name in names {
                    plan.set_score(name, objective, Some(value));
                }
            }
            Sink::Bar { id, max } => super::extra::store_bar(plan, id, *max, value),
            // Цель успела исчезнуть или путь не ложится — ваниль молчит.
            Sink::Data(access, path, kind, scale) => {
                let Some(tag) = snbt::numeric_tag(kind, f64::from(value) * scale) else {
                    return;
                };
                if let Ok(mut root) = access.nbt(plan)
                    && path.set(&mut root, &tag).is_ok()
                {
                    let _ = access.set(plan, root);
                }
            }
        }
    }
}

/// Бюджет одной внешней команды (`ExecutionContext`): правила читаются один
/// раз, вложенные `/function` тратят тот же остаток.
struct CommandLimits {
    quota: i32,
    sequence_limit: i32,
    fork_limit: usize,
    logged: bool,
    /// Вход в команду не состоялся: бюджет кончился до обработчика.
    refused: bool,
}

thread_local! {
    static LIMITS: std::cell::RefCell<Option<CommandLimits>> = const { std::cell::RefCell::new(None) };
}

/// Снимает бюджет, который открыла самая внешняя команда.
pub(super) struct LimitsGuard;

#[chunkwake_units::own_unit]
impl LimitsGuard {
    /// `None`, если бюджет уже открыт: вложенный запуск его не заменяет.
    pub(super) fn open(plan: &crate::play::PlayPlan) -> Option<Self> {
        let open = LIMITS.with(|cell| cell.borrow().is_some());
        if open {
            return None;
        }
        let sequence = plan
            .vars
            .number("max_command_sequence_length")
            .clamp(0, i64::from(i32::MAX)) as i32;
        let forks = plan
            .vars
            .number("max_command_forks")
            .clamp(1, i64::from(i32::MAX)) as usize;
        LIMITS.with(|cell| {
            *cell.borrow_mut() = Some(CommandLimits {
                quota: sequence,
                sequence_limit: sequence,
                fork_limit: forks,
                logged: false,
                refused: false,
            });
        });
        Some(Self)
    }
}

impl Drop for LimitsGuard {
    fn drop(&mut self) {
        LIMITS.with(|cell| *cell.borrow_mut() = None);
    }
}

/// Одна операция цепочки. `false` — квота кончилась, команду выполнять нельзя.
pub(super) fn spend_sequence() -> bool {
    LIMITS.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(limits) = slot.as_mut() else {
            return true;
        };
        if limits.quota <= 0 {
            if !limits.logged {
                limits.logged = true;
                tracing::info!(
                    "Command execution stopped due to limit (executed {} commands)",
                    limits.sequence_limit
                );
            }
            limits.refused = true;
            return false;
        }
        limits.quota -= 1;
        true
    })
}

/// Квота уже отказала хотя бы одному входу. Флаг живёт до конца внешней команды.
pub(super) fn sequence_exhausted() -> bool {
    LIMITS.with(|cell| cell.borrow().as_ref().is_some_and(|limits| limits.logged))
}

/// Забрать отказ входа. Повторный вызов снова `false`.
pub(super) fn take_refused() -> bool {
    LIMITS.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(limits) = slot.as_mut() else {
            return false;
        };
        let refused = limits.refused;
        limits.refused = false;
        refused
    })
}

/// Узлы дерева `/execute`.
///
/// Каждая ветка возвращает разбор в корень `execute` (`redirect`). Обработчик
/// получает строку целиком и разбирает цепочку сам — дерево нужно клиенту,
/// чтобы подсвечивать `as`/`at`/`run` и подсказывать аргументы.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry as types;
    use super::registry::GAMEMASTERS;
    use chunkwake_protocol::text::Parser;

    const EXECUTE: &str = "execute";
    let word = |name: &str, children: Vec<Spec>| Spec::group(name, GAMEMASTERS, children);
    let arg = |name: &str, parser: Parser, children: Vec<Spec>| {
        Spec::arg(name, GAMEMASTERS, parser, children)
    };
    // Последний аргумент стадии.
    let last = |name: &str, parser: Parser| {
        Spec::arg_redirect(name, GAMEMASTERS, parser, EXECUTE, Vec::new())
    };
    // Условием строка может закончиться.
    let test = |name: &str, parser: Parser| {
        let mut node = last(name, parser);
        node.exec = true;
        node
    };
    let back = |name: &str| word(name, Vec::new()).redirect_to(EXECUTE);
    let entities = || types::ent(false, false);
    let entity = || types::ent(false, true);
    let id = types::resource_location;
    // `block`, `entity` и, где он есть, `storage`.
    let places = |name: &str, many: bool, storage: bool, children: &dyn Fn() -> Vec<Spec>| {
        let holder = if many { entities() } else { entity() };
        let mut out = vec![
            word("block", vec![arg(name, types::block_pos(), children())]),
            word("entity", vec![arg(name, holder, children())]),
        ];
        if storage {
            out.push(word("storage", vec![arg(name, id(), children())]));
        }
        out
    };
    let stores = || {
        let scaled = || {
            let kinds = NUMBERS
                .map(|kind| word(kind, vec![last("scale", types::double(f64::MIN, f64::MAX))]));
            vec![arg("path", types::nbt_path(), kinds.into())]
        };
        let mut out = places("target", false, true, &scaled);
        let objective = last("objective", types::objective());
        out.push(word(
            "score",
            vec![arg("targets", types::score_holder(true), vec![objective])],
        ));
        out.push(word(
            "bossbar",
            vec![arg("id", id(), vec![back("value"), back("max")])],
        ));
        out
    };
    let conditions = || {
        let region = |name: &str| Spec::leaf(name, GAMEMASTERS, execute).redirect_to(EXECUTE);
        let pos = types::block_pos;
        let mut score: Vec<Spec> = ["<", "<=", "=", ">=", ">"]
            .map(|sign| {
                let objective = test("sourceObjective", types::objective());
                let source = arg("source", types::score_holder(false), vec![objective]);
                word(sign, vec![source])
            })
            .into();
        score.push(word("matches", vec![test("range", types::int_range())]));
        let destination = arg("destination", pos(), vec![region("all"), region("masked")]);
        let slots = types::slot_source;
        vec![
            word("entity", vec![test("entities", entities())]),
            word(
                "block",
                vec![arg(
                    "pos",
                    pos(),
                    vec![test("block", types::block_predicate())],
                )],
            ),
            word(
                "biome",
                vec![arg(
                    "pos",
                    pos(),
                    vec![test(
                        "biome",
                        Parser::ResourceOrTag("minecraft:worldgen/biome"),
                    )],
                )],
            ),
            word(
                "score",
                vec![arg(
                    "target",
                    types::score_holder(false),
                    vec![arg("targetObjective", types::objective(), score)],
                )],
            ),
            word(
                "blocks",
                vec![arg(
                    "start",
                    pos(),
                    vec![arg("end", pos(), vec![destination])],
                )],
            ),
            word(
                "data",
                places("source", false, true, &|| {
                    vec![test("path", types::nbt_path())]
                }),
            ),
            word("dimension", vec![test("dimension", types::dimension())]),
            word("loaded", vec![test("pos", pos())]),
            word(
                "items",
                places("source", true, false, &|| {
                    let item = test("item_predicate", types::item_predicate());
                    vec![arg("slots", slots(), vec![item])]
                }),
            ),
            word(
                "slots",
                places("source", true, false, &|| vec![test("slots", slots())]),
            ),
            word("function", vec![last("name", Parser::Function)]),
            word(
                "predicate",
                vec![test("predicate", types::loot_predicate())],
            ),
            word(
                "stopwatch",
                vec![arg("id", id(), vec![test("range", types::float_range())])],
            ),
        ]
    };
    let targets = || last("targets", entities());
    let children = vec![
        word("as", vec![targets()]),
        word("at", vec![targets()]),
        word(
            "facing",
            vec![
                word(
                    "entity",
                    vec![arg(
                        "targets",
                        entities(),
                        vec![last("anchor", types::anchor())],
                    )],
                ),
                last("pos", types::vec3()),
            ],
        ),
        word("if", conditions()),
        word("unless", conditions()),
        word("in", vec![last("dimension", types::dimension())]),
        word(
            "positioned",
            vec![
                word("as", vec![targets()]),
                word("over", vec![last("heightmap", types::heightmap())]),
                last("pos", types::vec3()),
            ],
        ),
        word(
            "rotated",
            vec![word("as", vec![targets()]), last("rot", types::rotation())],
        ),
        word("align", vec![last("axes", types::swizzle())]),
        word("anchored", vec![last("anchor", types::anchor())]),
        word("on", RELATIONS.map(back).into()),
        word(
            "store",
            vec![word("result", stores()), word("success", stores())],
        ),
        word(
            "summon",
            vec![last("entity", Parser::Resource("minecraft:entity_type"))],
        ),
        // `run` — литерал без детей: дальше идёт произвольная команда.
        word("run", Vec::new()).with_handler(execute),
    ];
    vec![word("execute", children).with_handler(execute)]
}

/// `/execute …`.
///
/// Дерево разбирает цепочку по литералам, но `rest` уже содержит строку
/// после имени команды целиком, поэтому стадии читаются только из неё.
pub(super) fn execute(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let (stages, end) = match parse(ctx, call) {
        Ok(chain) => chain,
        Err(outcome) => return outcome,
    };
    // Стадии переключают активное измерение; после цепочки его надо вернуть,
    // иначе следующие команды уйдут не туда.
    let before = ctx.plan.dimension_override();
    let outcomes = run_chain(ctx, call, &stages, &end);
    ctx.plan.restore_dimension_override(before);
    super::replies::keep_last(outcomes)
}

enum Stage<'a> {
    As(&'a str),
    At(&'a str),
    Positioned([Coord; 3]),
    PositionedAs(&'a str),
    Over(&'a str),
    Rotated(&'a str, &'a str),
    RotatedAs(&'a str),
    Facing([Coord; 3]),
    FacingEntity(&'a str, bool),
    Align([bool; 3]),
    Anchored(bool),
    In(&'a str),
    Summon(String),
    On(&'a str),
    Store(bool, StoreTo<'a>),
    Test(bool, Test<'a>),
}

enum StoreTo<'a> {
    Score(&'a str, &'a str),
    Bar(String, bool),
    Data(Place<'a>, NbtPath, &'static str, f64),
}

/// Чем заканчивается цепочка.
enum End<'a> {
    /// `run <команда>`.
    Run(&'a str),
    /// Команда плагина: в Paper она лежит в том же дереве.
    Plugin(&'a str),
    /// Последнее условие само отвечает «Test passed».
    Test(bool, Test<'a>),
}

/// Строка кончилась раньше команды.
pub(super) fn incomplete(call: &Call<'_>) -> Outcome {
    call.syntax("execute", "", false, "command.unknown.command", Vec::new())
}

/// Слово, которого на этом месте нет.
pub(super) fn unexpected(call: &Call<'_>, word: &str) -> Outcome {
    call.syntax(
        "execute",
        word,
        false,
        "command.unknown.argument",
        Vec::new(),
    )
}

pub(super) fn word<'a>(call: &Call<'_>, input: &mut Input<'a>) -> Result<&'a str, Outcome> {
    input.word().ok_or_else(|| incomplete(call))
}

/// Селектор сущностей: форма проверяется сразу, цели ищутся на своей стадии.
pub(super) fn entities<'a>(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut Input<'a>,
) -> Result<&'a str, Outcome> {
    let token = input.balanced().ok_or_else(|| incomplete(call))?;
    let known = |kind: &str| ctx.plan.survival.entity_types.contains_key(kind);
    Selector::parse(token)
        .and_then(|selector| selector.check_types(known))
        .map_err(|error| Outcome::Feedback(error.component()))?;
    Ok(token)
}

/// Три координаты; `block` — целые клетки, иначе `Vec3Argument`.
pub(super) fn coordinates(
    call: &Call<'_>,
    input: &mut Input<'_>,
    block: bool,
) -> Result<[Coord; 3], Outcome> {
    let whole = input.rest();
    let tokens = [
        word(call, input)?,
        input.word().unwrap_or(""),
        input.word().unwrap_or(""),
    ];
    let [x, y, z] = tokens;
    let found = match block {
        true => args::coords3(x, y, z),
        false => args::vec3(x, y, z),
    };
    found.ok_or_else(|| {
        let error = args::pos_error(&tokens, 3, block);
        call.syntax("execute", whole, false, error.key, error.with)
    })
}

/// `feet` или `eyes`.
fn anchor(call: &Call<'_>, input: &mut Input<'_>) -> Result<bool, Outcome> {
    let token = word(call, input)?;
    match token {
        "eyes" => Ok(true),
        "feet" => Ok(false),
        _ => Err(call.syntax(
            "execute",
            token,
            false,
            "argument.anchor.invalid",
            vec![token.into()],
        )),
    }
}

fn parse<'a>(ctx: &Context<'a>, call: &Call<'a>) -> Result<(Vec<Stage<'a>>, End<'a>), Outcome> {
    let mut input = Input::new(call.rest.trim_end());
    let mut stages = Vec::new();
    loop {
        if input.is_empty() {
            // Строка может закончиться условием: оно тогда и есть команда.
            return match stages.pop() {
                Some(Stage::Test(want, test)) if test.answers() => {
                    Ok((stages, End::Test(want, test)))
                }
                _ => Err(incomplete(call)),
            };
        }
        let name = word(call, &mut input)?;
        let stage = match name {
            "run" => {
                let line = input.rest();
                if line.is_empty() {
                    return Err(incomplete(call));
                }
                // `run execute …` продолжает эту же цепочку.
                let bare = line.strip_prefix("minecraft:").unwrap_or(line);
                if let Some(next) = bare.strip_prefix("execute ") {
                    input = Input::new(next);
                    continue;
                }
                return Ok((stages, end(ctx, call, line)?));
            }
            "as" => Stage::As(entities(ctx, call, &mut input)?),
            "at" => Stage::At(entities(ctx, call, &mut input)?),
            "positioned" => match input.peek_word() {
                Some("as") => {
                    input.word();
                    Stage::PositionedAs(entities(ctx, call, &mut input)?)
                }
                Some("over") => {
                    input.word();
                    let map = word(call, &mut input)?;
                    if !super::access::known_heightmap(map) {
                        let with = vec![map.into()];
                        let key = "argument.enum.invalid";
                        return Err(call.syntax("execute", map, true, key, with));
                    }
                    Stage::Over(map)
                }
                _ => Stage::Positioned(coordinates(call, &mut input, false)?),
            },
            "rotated" => {
                let first = word(call, &mut input)?;
                if first == "as" {
                    Stage::RotatedAs(entities(ctx, call, &mut input)?)
                } else {
                    let second = input.word().unwrap_or("");
                    if args::rotation(first, second, (0.0, 0.0)).is_none() {
                        let key = "argument.rotation.incomplete";
                        return Err(call.syntax("execute", first, false, key, Vec::new()));
                    }
                    Stage::Rotated(first, second)
                }
            }
            "facing" => {
                if input.peek_word() == Some("entity") {
                    input.word();
                    let token = entities(ctx, call, &mut input)?;
                    Stage::FacingEntity(token, anchor(call, &mut input)?)
                } else {
                    Stage::Facing(coordinates(call, &mut input, false)?)
                }
            }
            "align" => {
                let token = word(call, &mut input)?;
                let axes = swizzle_axes(token).ok_or_else(|| {
                    let key = "arguments.swizzle.invalid";
                    call.syntax("execute", token, true, key, Vec::new())
                })?;
                Stage::Align(axes)
            }
            "anchored" => Stage::Anchored(anchor(call, &mut input)?),
            "in" => Stage::In(word(call, &mut input)?),
            "summon" => {
                let token = word(call, &mut input)?;
                let kind = args::resource_name(token);
                if !ctx.plan.survival.entity_types.contains_key(&kind) {
                    let with = vec![kind.into(), "minecraft:entity_type".into()];
                    let key = "argument.resource.not_found";
                    return Err(call.syntax("execute", token, true, key, with));
                }
                Stage::Summon(kind)
            }
            "on" => {
                let relation = word(call, &mut input)?;
                if !RELATIONS.contains(&relation) {
                    return Err(unexpected(call, relation));
                }
                Stage::On(relation)
            }
            "store" => {
                let mode = word(call, &mut input)?;
                if !matches!(mode, "result" | "success") {
                    return Err(unexpected(call, mode));
                }
                Stage::Store(mode == "result", store_target(call, &mut input)?)
            }
            "if" | "unless" => Stage::Test(name == "if", Test::parse(ctx, call, &mut input)?),
            _ => return Err(unexpected(call, name)),
        };
        stages.push(stage);
    }
}

/// Команда после `run`: есть ли она и можно ли её этому источнику.
fn end<'a>(ctx: &Context<'_>, call: &Call<'_>, line: &'a str) -> Result<End<'a>, Outcome> {
    let plugins = ctx.plan.plugin_commands();
    let Some(line) = super::vanilla_line(line, &plugins) else {
        return Ok(End::Plugin(line));
    };
    match super::registry::tree().parse(line) {
        Some(found) if found.level <= call.source.level => Ok(End::Run(line)),
        _ => Err(unexpected(call, line)),
    }
}

fn store_target<'a>(call: &Call<'_>, input: &mut Input<'a>) -> Result<StoreTo<'a>, Outcome> {
    let kind = word(call, input)?;
    match kind {
        "score" => {
            let holders = input.balanced().ok_or_else(|| incomplete(call))?;
            Ok(StoreTo::Score(holders, word(call, input)?))
        }
        "bossbar" => {
            let id = args::resource_name(word(call, input)?);
            let field = word(call, input)?;
            match field {
                "value" => Ok(StoreTo::Bar(id, false)),
                "max" => Ok(StoreTo::Bar(id, true)),
                _ => Err(unexpected(call, field)),
            }
        }
        "block" | "entity" | "storage" => {
            let place = Place::parse(call, "execute", kind, input)?;
            let path = data::read_path(call, "execute", input)?;
            let token = word(call, input)?;
            let Some(kind) = NUMBERS.into_iter().find(|kind| *kind == token) else {
                return Err(unexpected(call, token));
            };
            let token = word(call, input)?;
            let scale = token.parse::<f64>().map_err(|_| {
                let key = "parsing.double.invalid";
                call.syntax("execute", token, false, key, vec![token.into()])
            })?;
            Ok(StoreTo::Data(place, path, kind, scale))
        }
        _ => Err(unexpected(call, kind)),
    }
}

/// `BuildContexts.execute`: все источники проходят стадию, потом следующую.
fn run_chain(
    ctx: &Context<'_>,
    call: &Call<'_>,
    stages: &[Stage<'_>],
    end: &End<'_>,
) -> Vec<Outcome> {
    let mut sources = vec![Exec::of(ctx, call.source)];
    let mut forked = false;
    for stage in stages {
        forked |= matches!(
            stage,
            Stage::As(_)
                | Stage::At(_)
                | Stage::PositionedAs(_)
                | Stage::RotatedAs(_)
                | Stage::FacingEntity(..)
                | Stage::On(_)
                | Stage::Test(..)
        );
        // Стадия — одна операция квоты, сколько бы источников в ней ни было.
        if !spend_sequence() {
            return Vec::new();
        }
        if let Stage::Test(want, Test::Function(name)) = stage {
            // Свой путь ванили: нет ни предела ветвей, ни отдельных отказов.
            match run_condition(ctx, &sources, *want, name) {
                Ok(next) => sources = next,
                Err(outcome) if !forked => return vec![outcome],
                Err(_) => return Vec::new(),
            }
            continue;
        }
        let mut next = Vec::new();
        for exec in &sources {
            ctx.plan.set_active_dimension(exec.dim);
            match step(&exec.context(ctx.plan), exec, stage) {
                Ok(found) => {
                    if next.len() + found.len() >= fork_limit() {
                        return if forked {
                            Vec::new()
                        } else {
                            vec![fork_limit_error()]
                        };
                    }
                    next.extend(found);
                }
                Err(_) if forked => {}
                Err(outcome) => return vec![outcome],
            }
        }
        sources = next;
    }
    let mut outcomes = Vec::new();
    for exec in &sources {
        ctx.plan.set_active_dimension(exec.dim);
        let outcome = match end {
            End::Run(line) => match (Context {
                returning: ctx.returning,
                ..exec.context(ctx.plan)
            })
            .run(&exec.source, line)
            {
                Some(outcome) => outcome,
                None => return vec![unexpected(call, line)],
            },
            End::Plugin(line) => run_plugin(ctx.plan, call.source, line),
            End::Test(want, test) => {
                if !spend_sequence() {
                    break;
                }
                match test.check(&exec.context(ctx.plan), exec) {
                    Ok(answer) => verdict(*want, answer),
                    Err(outcome) => outcome,
                }
            }
        };
        if take_refused() {
            break;
        }
        if is_syntax(&outcome) {
            // Ваниль разбирает строку до запуска: ошибка одна на всех.
            return vec![outcome];
        }
        if let Some((success, result)) = finished(&outcome) {
            exec.finish(ctx.plan, success, result);
            if ctx.returning {
                // `/return run`: ответ даёт первый же источник.
                super::function::request_return(result, !success);
                outcomes.push(outcome);
                break;
            }
        }
        if !(forked && command_failed(&outcome)) {
            outcomes.push(outcome);
        }
    }
    if ctx.returning {
        // `FallthroughTask`: никто не дал результата — провал. Уже отданный
        // результат повтор не затирает.
        super::function::request_return(0, true);
    }
    outcomes
}

/// Одна стадия для одного источника: сколько источников из неё вышло.
fn step(ctx: &Context<'_>, exec: &Exec, stage: &Stage<'_>) -> Result<Vec<Exec>, Outcome> {
    let plan = ctx.plan;
    let select = |token: &str| {
        ctx.select_any(&exec.source, token, true)
            .map_err(|error| Outcome::Feedback(error.component()))
    };
    let point = |coords: [Coord; 3]| ctx.basis(&exec.source).resolve(coords, exec.pos);
    let one = |next: Exec| Ok(vec![next]);
    let mut next = exec.clone();
    match stage {
        Stage::As(token) => Ok(select(token)?
            .iter()
            .map(|target| exec.with_entity(ctx, target))
            .collect()),
        Stage::At(token) => Ok(select(token)?
            .iter()
            .map(|target| Exec {
                pos: target.pos,
                yaw: target.yaw,
                pitch: target.pitch,
                dim: plan.target_dim(target),
                ..exec.clone()
            })
            .collect()),
        Stage::PositionedAs(token) => Ok(select(token)?
            .iter()
            .map(|target| Exec {
                pos: target.pos,
                ..exec.clone()
            })
            .collect()),
        Stage::RotatedAs(token) => Ok(select(token)?
            .iter()
            .map(|target| Exec {
                yaw: target.yaw,
                pitch: target.pitch,
                ..exec.clone()
            })
            .collect()),
        Stage::FacingEntity(token, eyes) => Ok(select(token)?
            .iter()
            .map(|target| {
                let mut at = target.pos;
                if *eyes {
                    at[1] += plan.eye_height(target);
                }
                exec.facing(plan, at)
            })
            .collect()),
        Stage::Facing(coords) => one(exec.facing(plan, point(*coords))),
        Stage::Positioned(coords) => {
            next.pos = point(*coords);
            next.eyes = false;
            one(next)
        }
        Stage::Over(map) => match plan.height_over(exec.pos[0], exec.pos[2], map) {
            super::access::ColumnHeight::Y(y) => {
                next.pos[1] = y;
                one(next)
            }
            _ => Err(failed("argument.pos.unloaded", Vec::new())),
        },
        Stage::Rotated(yaw, pitch) => {
            if let Some(look) = args::rotation(yaw, pitch, (exec.yaw, exec.pitch)) {
                (next.yaw, next.pitch) = look;
            }
            one(next)
        }
        Stage::Align(axes) => {
            for (value, aligned) in next.pos.iter_mut().zip(axes) {
                if *aligned {
                    *value = value.floor();
                }
            }
            one(next)
        }
        Stage::Anchored(eyes) => {
            next.eyes = *eyes;
            one(next)
        }
        Stage::In(name) => {
            let to = super::conditions::dimension(plan, name)?;
            let scale = exec.dim.coordinate_scale(to);
            next.pos = [exec.pos[0] * scale, exec.pos[1], exec.pos[2] * scale];
            next.dim = to;
            one(next)
        }
        Stage::Summon(kind) => {
            let id = super::world::create(ctx, kind, exec.pos, None)?;
            let target = plan
                .command_target(crate::play::entity_uuid(id))
                .ok_or_else(|| failed("commands.summon.failed", Vec::new()))?;
            one(exec.with_entity(ctx, &target))
        }
        Stage::On(relation) => {
            let Some(uuid) = exec.source.uuid else {
                return Ok(Vec::new());
            };
            Ok(plan
                .relations(uuid, relation)
                .into_iter()
                .filter_map(|id| plan.command_target(id))
                .map(|target| exec.with_entity(ctx, &target))
                .collect())
        }
        Stage::Store(result, to) => {
            let sink = open_store(ctx, exec, to)?;
            next.stores.push(Rc::new(Store {
                result: *result,
                dim: exec.dim,
                sink,
            }));
            one(next)
        }
        Stage::Test(want, test) => {
            let passed = test.check(ctx, exec)?.passed() == *want;
            Ok(if passed { vec![next] } else { Vec::new() })
        }
    }
}

fn open_store(ctx: &Context<'_>, exec: &Exec, to: &StoreTo<'_>) -> Result<Sink, Outcome> {
    match to {
        StoreTo::Score(holders, objective) => {
            let holders = ctx
                .holders(&exec.source, holders)
                .map_err(|error| Outcome::Feedback(error.component()))?;
            super::conditions::known_objective(ctx.plan, objective)?;
            let names = holders.into_iter().map(|holder| holder.name).collect();
            Ok(Sink::Score(names, (*objective).to_owned()))
        }
        StoreTo::Bar(id, max) => {
            if !ctx.plan.boss_bars.lock().unwrap().contains_key(id) {
                return Err(super::extra::unknown_bar(id));
            }
            let (id, max) = (id.clone(), *max);
            Ok(Sink::Bar { id, max })
        }
        StoreTo::Data(place, path, kind, scale) => {
            let access = place.open(ctx, &exec.source)?;
            Ok(Sink::Data(access, path.clone(), kind, *scale))
        }
    }
}

/// `ExecuteIfFunctionCustomModifier`: функция выполняется от каждого источника,
/// дальше идут те, у кого её `/return` дал нужное.
fn run_condition(
    ctx: &Context<'_>,
    sources: &[Exec],
    want: bool,
    name: &str,
) -> Result<Vec<Exec>, Outcome> {
    let mut next = Vec::new();
    for exec in sources {
        ctx.plan.set_active_dimension(exec.dim);
        let ran = super::function::first_return(&exec.context(ctx.plan), &exec.source, name)
            .map_err(|error| Outcome::Feedback(super::dispatch::error_component(&error)))?;
        if (ran != 0) == want {
            next.push(exec.clone());
        }
    }
    Ok(next)
}

/// Команда плагина от имени того, кто ввёл строку (`getBukkitSender`).
fn run_plugin(plan: &PlayPlan, source: &Source, line: &str) -> Outcome {
    if let Some(hooks) = plan.hooks() {
        drop(hooks.command(source.uuid.unwrap_or(Uuid::nil()), line));
    }
    Outcome::Silent
}

/// Ответ последнего условия.
fn verdict(want: bool, answer: Answer) -> Outcome {
    let pass = || super::dispatch::report("commands.execute.conditional.pass", Vec::new(), 1);
    let fail = || failed("commands.execute.conditional.fail", Vec::new());
    let counted = match answer {
        Answer::Flag(passed) => return if passed == want { pass() } else { fail() },
        Answer::Count(count) => (count != 0).then_some(count),
        Answer::Region(count) => count,
    };
    match (want, counted) {
        (true, Some(count)) => super::dispatch::report(
            "commands.execute.conditional.pass_count",
            vec![json!(count)],
            count,
        ),
        (true, None) => fail(),
        (false, None) => pass(),
        (false, Some(count)) => failed(
            "commands.execute.conditional.fail_count",
            vec![json!(count)],
        ),
    }
}

fn fork_limit() -> usize {
    LIMITS.with(|cell| {
        cell.borrow()
            .as_ref()
            .map_or(65_536, |limits| limits.fork_limit)
    })
}

fn fork_limit_error() -> Outcome {
    let shown = i32::try_from(fork_limit()).unwrap_or(i32::MAX);
    failed("command.forkLimit", vec![json!(shown)])
}

/// Ошибка разбора строки: в ответе есть место `<--[HERE]`.
fn is_syntax(outcome: &Outcome) -> bool {
    let Outcome::Feedback(value) = outcome else {
        return false;
    };
    value
        .pointer("/extra/1/extra")
        .and_then(Value::as_array)
        .and_then(|parts| parts.last())
        .and_then(|part| part.get("translate"))
        .is_some_and(|key| key == "command.context.here")
}

/// Успех и число команды. `None` — команда не назвала результата: функция без
/// `/return` колбэк не зовёт, и `store` ничего не пишет.
pub(super) fn finished(outcome: &Outcome) -> Option<(bool, i32)> {
    if let Outcome::Feedback(value) = outcome
        && value
            .get("translate")
            .and_then(Value::as_str)
            .is_some_and(|key| key.starts_with("commands.function.scheduled."))
    {
        return None;
    }
    let result = command_result(outcome);
    let success = !command_failed(outcome) && (result != 0 || succeeded_with_zero(outcome));
    Some((success, result))
}

const RELATIONS: [&str; 8] = [
    "attacker",
    "controller",
    "leasher",
    "origin",
    "owner",
    "passengers",
    "target",
    "vehicle",
];

const NUMBERS: [&str; 6] = ["byte", "short", "int", "long", "float", "double"];

/// Команда успешна, даже если её число — 0.
///
/// `/function` после `/return 0` и терминальный `execute if|unless`, который
/// прошёл с нулевым счётом. Провал функции и «Test failed» сюда не входят.
fn succeeded_with_zero(outcome: &Outcome) -> bool {
    let value = match outcome {
        Outcome::Feedback(value) | Outcome::Broadcast(value) => value,
        Outcome::Silent => return false,
    };
    // Ответ с явным числом — успех при любом его значении.
    if !is_failure(value) && super::dispatch::reply_result(value).is_some() {
        return true;
    }
    let key = value
        .get("translate")
        .and_then(|key| key.as_str())
        .unwrap_or("");
    matches!(
        key,
        "commands.execute.conditional.pass"
            | "commands.execute.conditional.pass_count"
            | "commands.scoreboard.objectives.modify.displayAutoUpdate.enable"
            | "commands.scoreboard.objectives.modify.displayAutoUpdate.disable"
            | "commands.scoreboard.players.get.success"
            | "commands.scoreboard.players.operation.success.single"
            | "commands.scoreboard.players.operation.success.multiple"
            | "commands.scoreboard.players.list.empty"
            | "commands.scoreboard.players.list.entity.empty"
    ) || compute_success(key)
}

/// `/compute` успешен и с нулём: отказ — это `*.invalid`, не само число.
fn compute_success(key: &str) -> bool {
    key.starts_with("command.compute.result.")
        && (key.ends_with(".exact") || key.ends_with(".rounded"))
}

/// Команда ответила отказом: красный текст или ключ ошибки.
pub(super) fn command_failed(outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Feedback(value) | Outcome::Broadcast(value) => is_failure(value),
        Outcome::Silent => false,
    }
}

/// Число, которое ванильный `store result` записал бы в счёт.
pub(super) fn command_result(outcome: &Outcome) -> i32 {
    let value = match outcome {
        Outcome::Feedback(value) | Outcome::Broadcast(value) => value,
        Outcome::Silent => return 0,
    };
    if is_failure(value) {
        return 0;
    }
    if let Some(result) = super::dispatch::reply_result(value) {
        return result;
    }
    let key = value
        .get("translate")
        .and_then(|k| k.as_str())
        .unwrap_or("");
    if key == "commands.scoreboard.players.get.success" {
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.get(1))
            .and_then(|score| score.as_i64())
            .unwrap_or(0) as i32;
    }
    if key == "commands.scoreboard.players.operation.success.single" {
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.get(2))
            .and_then(|score| score.as_i64())
            .unwrap_or(0) as i32;
    }
    if key == "commands.scoreboard.players.list.success" {
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.first())
            .and_then(|count| count.as_i64())
            .unwrap_or(0) as i32;
    }
    if key == "commands.scoreboard.players.list.entity.success" {
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.get(1))
            .and_then(|count| count.as_i64())
            .unwrap_or(0) as i32;
    }
    if key == "commands.scoreboard.players.list.empty"
        || key == "commands.scoreboard.players.list.entity.empty"
    {
        return 0;
    }
    if key == "commands.scoreboard.players.reset.specific.multiple"
        || key == "commands.scoreboard.players.reset.all.multiple"
    {
        let index = usize::from(key.ends_with("specific.multiple"));
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.get(index))
            .and_then(|count| count.as_i64())
            .unwrap_or(0) as i32;
    }
    if key == "commands.scoreboard.players.operation.success.multiple" {
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.get(1))
            .and_then(|count| count.as_i64())
            .unwrap_or(0) as i32;
    }
    if compute_success(key) {
        return last_stored_number(value);
    }
    if key == "commands.stopwatch.query"
        || key.starts_with("commands.bossbar.get.")
        || (key.starts_with("commands.attribute.") && key.ends_with(".get.success"))
    {
        return last_stored_number(value);
    }
    if key == "commands.scoreboard.objectives.modify.displayAutoUpdate.enable"
        || key == "commands.scoreboard.objectives.modify.displayAutoUpdate.disable"
    {
        return 0;
    }
    if key.starts_with("commands.time.query")
        || matches!(
            key,
            "commands.fill.success"
                | "commands.clone.success"
                | "commands.worldborder.get"
                | "commands.random.roll"
                | "commands.random.sample.success"
                | "commands.trigger.simple.success"
                | "commands.trigger.add.success"
                | "commands.trigger.set.success"
                | "commands.spreadplayers.success.entities"
                | "commands.spreadplayers.success.teams"
                | "commands.fillbiome.success.count"
                | "commands.execute.conditional.pass_count"
                | "commands.execute.conditional.fail_count"
                | "commands.test.clear.success"
                | "commands.test.reset.success"
                | "commands.forceload.added.multiple"
                | "commands.forceload.removed.multiple"
                | "commands.forceload.removed.all"
                | "commands.forceload.list.single"
                | "commands.forceload.list.multiple"
        )
    {
        return value
            .get("with")
            .and_then(|with| with.as_array())
            .and_then(|items| items.first())
            .and_then(|item| {
                item.as_i64()
                    .or_else(|| item.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0) as i32;
    }
    1
}

fn is_failure(value: &serde_json::Value) -> bool {
    if super::dispatch::reply_is_unsuccessful(value) {
        return true;
    }
    if value.get("color").and_then(|c| c.as_str()) == Some("red") {
        return true;
    }
    let key = value
        .get("translate")
        .and_then(|k| k.as_str())
        .unwrap_or("");
    key.contains("failed")
        || key.contains("unknown")
        || key.contains("not_found")
        || key.contains(".invalid")
}

/// Последнее число в `with`: id в сообщении стоит раньше результата.
fn last_stored_number(value: &serde_json::Value) -> i32 {
    value
        .get("with")
        .and_then(|with| with.as_array())
        .and_then(|items| {
            items.iter().rev().find_map(|item| {
                item.as_i64()
                    .or_else(|| item.as_f64().map(|n| n.floor() as i64))
                    .or_else(|| item.as_str().and_then(|s| s.parse().ok()))
            })
        })
        .unwrap_or(0) as i32
}

/// Оси `x`/`y`/`z` без повторов (`minecraft:swizzle`).
fn swizzle_axes(token: &str) -> Option<[bool; 3]> {
    if token.is_empty() || token.len() > 3 {
        return None;
    }
    let mut axes = [false; 3];
    for ch in token.chars() {
        let index = match ch {
            'x' => 0,
            'y' => 1,
            'z' => 2,
            _ => return None,
        };
        if axes[index] {
            return None;
        }
        axes[index] = true;
    }
    Some(axes)
}

/// Углы взгляда из точки на цель (`CommandSourceStack.facing`).
pub(super) fn look_at(from: [f64; 3], to: [f64; 3]) -> (f32, f32) {
    use chunkwake_mechanics::mth::atan2;
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let flat = (dx * dx + dz * dz).sqrt();
    let degrees = |rad: f64| (rad * 180.0 / std::f64::consts::PI) as f32;
    let wrap = |angle: f32| {
        let angle = angle % 360.0;
        match angle {
            a if a >= 180.0 => a - 360.0,
            a if a < -180.0 => a + 360.0,
            a => a,
        }
    };
    (
        wrap(degrees(atan2(dz, dx)) - 90.0),
        wrap(-degrees(atan2(dy, flat))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_at_points_towards_target() {
        let (yaw, pitch) = look_at([0.0, 0.0, 0.0], [0.0, 0.0, 10.0]);
        assert!(yaw.abs() < 1e-3, "на юг — yaw 0: {yaw}");
        assert!(pitch.abs() < 1e-3, "на одном уровне — pitch 0: {pitch}");
        let (yaw, _) = look_at([0.0, 0.0, 0.0], [-10.0, 0.0, 0.0]);
        assert!((yaw - 90.0).abs() < 1e-3, "на запад — yaw 90: {yaw}");
        let (yaw, _) = look_at([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        assert!((yaw + 90.0).abs() < 1e-3, "сам в себя — yaw -90: {yaw}");
    }

    #[test]
    fn last_condition_answers_like_vanilla() {
        let key = |outcome: Outcome| match outcome {
            Outcome::Feedback(value) => {
                let key = value["translate"].as_str().unwrap();
                let key = key.trim_start_matches("commands.execute.conditional.");
                (key.to_owned(), value["with"][0].as_i64())
            }
            _ => panic!("ответ есть всегда"),
        };
        let count = |want, n| key(verdict(want, Answer::Count(n)));
        assert_eq!(count(true, 3), ("pass_count".into(), Some(3)));
        assert_eq!(count(true, 0), ("fail".into(), None));
        assert_eq!(count(false, 0), ("pass".into(), None));
        assert_eq!(count(false, 3), ("fail_count".into(), Some(3)));
        let region = |want, n| key(verdict(want, Answer::Region(n)));
        assert_eq!(region(true, Some(0)), ("pass_count".into(), Some(0)));
        assert_eq!(region(false, Some(8)), ("fail_count".into(), Some(8)));
        assert_eq!(region(true, None), ("fail".into(), None));
        assert_eq!(
            key(verdict(true, Answer::Flag(false))),
            ("fail".into(), None)
        );
        assert_eq!(
            key(verdict(false, Answer::Flag(false))),
            ("pass".into(), None)
        );
    }

    #[test]
    fn syntax_errors_are_recognised() {
        let error = super::super::dispatch::syntax_error("tp x", 3, "k", Vec::new());
        assert!(is_syntax(&error));
        assert!(!is_syntax(&failed("k", Vec::new())));
    }
}
