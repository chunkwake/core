//! `/data`: чтение и запись NBT блок-сущностей, сущностей и хранилищ.
//!
//! [`Place`] и [`Access`] — «откуда взять данные»: ими же пользуются
//! `/execute if data`, `/execute store` и `/function … with`.

use super::args::{self, Input};
use super::dispatch::{Call, Outcome, Source, failed, report, success};
use super::entity::usage;
use super::nbt_path::{self, NbtPath, PathError};
use super::selector::Target;
use super::snbt;
use super::{Context, dispatch::Spec};
use crate::play::PlayPlan;
use crate::play::command_storage::{command_storage_get, command_storage_set};
use chunkwake_world::nbt::Tag;
use serde_json::Value;

const NAME: &str = "data";

/// `/data get|merge|modify|remove <block|entity|storage> …`.
pub(super) fn specs() -> Vec<Spec> {
    use super::registry::{GAMEMASTERS, ent, nbt_path};

    let source = |name: &str, parser: chunkwake_protocol::text::Parser| {
        Spec::arg_leaf(name, GAMEMASTERS, parser, data).with_children(vec![
            Spec::arg_leaf("path", GAMEMASTERS, nbt_path(), data).with_children(vec![
                Spec::arg_leaf(
                    "scale",
                    GAMEMASTERS,
                    super::registry::double(f64::MIN, f64::MAX),
                    data,
                ),
            ]),
        ])
    };
    let any_int = || super::registry::int(i32::MIN, i32::MAX);
    let block_pos = super::registry::block_pos();
    let entity = ent(false, true);
    let nbt = || Spec::arg_leaf("nbt", GAMEMASTERS, super::registry::nbt_compound(), data);
    // `sourcePath` необязателен (`from block <pos>`); у `string` за ним
    // границы подстроки.
    let from_source = |parser, text: bool| {
        let mut path = Spec::arg_leaf("sourcePath", GAMEMASTERS, nbt_path(), data);
        if text {
            let index = |name| Spec::arg_leaf(name, GAMEMASTERS, any_int(), data);
            path = path.with_children(vec![index("start").with_children(vec![index("end")])]);
        }
        Spec::arg_leaf("source", GAMEMASTERS, parser, data).with_children(vec![path])
    };
    let places = |text: bool| {
        [
            ("block", block_pos.clone()),
            ("entity", entity.clone()),
            ("storage", super::registry::resource_location()),
        ]
        .into_iter()
        .map(|(kind, parser)| Spec::group(kind, GAMEMASTERS, vec![from_source(parser, text)]))
        .collect::<Vec<_>>()
    };
    let sources = || {
        vec![
            Spec::group("from", GAMEMASTERS, places(false)),
            Spec::group("string", GAMEMASTERS, places(true)),
            Spec::group("compute", GAMEMASTERS, super::compute::source_specs(data)),
            Spec::group(
                "value",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "value",
                    GAMEMASTERS,
                    chunkwake_protocol::text::Parser::NbtTag,
                    data,
                )],
            ),
        ]
    };
    let modify_tail = || {
        let mut modes = vec!["set", "merge", "append", "prepend"]
            .into_iter()
            .map(|name| Spec::group(name, GAMEMASTERS, sources()))
            .collect::<Vec<_>>();
        modes.push(Spec::group(
            "insert",
            GAMEMASTERS,
            vec![Spec::arg("index", GAMEMASTERS, any_int(), sources())],
        ));
        modes
    };
    let modify_target = |name: &str, parser: chunkwake_protocol::text::Parser| {
        Spec::arg(
            name,
            GAMEMASTERS,
            parser,
            vec![Spec::arg(
                "targetPath",
                GAMEMASTERS,
                nbt_path(),
                modify_tail(),
            )],
        )
    };
    vec![
        Spec::group(
            "data",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "get",
                    GAMEMASTERS,
                    vec![
                        Spec::group(
                            "block",
                            GAMEMASTERS,
                            vec![source("target", block_pos.clone())],
                        ),
                        Spec::group(
                            "entity",
                            GAMEMASTERS,
                            vec![source("target", entity.clone())],
                        ),
                        Spec::group(
                            "storage",
                            GAMEMASTERS,
                            vec![source("target", super::registry::resource_location())],
                        ),
                    ],
                ),
                Spec::group(
                    "merge",
                    GAMEMASTERS,
                    vec![
                        Spec::group(
                            "block",
                            GAMEMASTERS,
                            vec![Spec::arg(
                                "target",
                                GAMEMASTERS,
                                block_pos.clone(),
                                vec![nbt()],
                            )],
                        ),
                        Spec::group(
                            "entity",
                            GAMEMASTERS,
                            vec![Spec::arg(
                                "target",
                                GAMEMASTERS,
                                entity.clone(),
                                vec![nbt()],
                            )],
                        ),
                        Spec::group(
                            "storage",
                            GAMEMASTERS,
                            vec![Spec::arg(
                                "target",
                                GAMEMASTERS,
                                super::registry::resource_location(),
                                vec![nbt()],
                            )],
                        ),
                    ],
                ),
                Spec::group(
                    "modify",
                    GAMEMASTERS,
                    vec![
                        Spec::group(
                            "block",
                            GAMEMASTERS,
                            vec![modify_target("target", block_pos.clone())],
                        ),
                        Spec::group(
                            "entity",
                            GAMEMASTERS,
                            vec![modify_target("target", entity.clone())],
                        ),
                        Spec::group(
                            "storage",
                            GAMEMASTERS,
                            vec![modify_target(
                                "target",
                                super::registry::resource_location(),
                            )],
                        ),
                    ],
                ),
                Spec::group(
                    "remove",
                    GAMEMASTERS,
                    [
                        ("block", block_pos.clone()),
                        ("entity", entity.clone()),
                        ("storage", super::registry::resource_location()),
                    ]
                    .into_iter()
                    .map(|(kind, parser)| {
                        let path = Spec::arg_leaf("path", GAMEMASTERS, nbt_path(), data);
                        let target = Spec::arg("target", GAMEMASTERS, parser, vec![path]);
                        Spec::group(kind, GAMEMASTERS, vec![target])
                    })
                    .collect(),
                ),
            ],
        )
        .with_handler(data),
    ]
}

pub(super) fn data(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    run(ctx, call).unwrap_or_else(|error| error)
}

fn run(ctx: &Context<'_>, call: &Call<'_>) -> Result<Outcome, Outcome> {
    let mut input = call.t();
    let (Some(sub), Some(kind)) = (call.path.first(), call.path.get(1)) else {
        return Err(incomplete());
    };
    let place = Place::parse(call, NAME, kind, &mut input)?;
    match sub.as_str() {
        "get" => get(ctx, call, &place, &mut input),
        "merge" => merge(ctx, call, &place, &mut input),
        "modify" => modify(ctx, call, &place, &mut input),
        "remove" => {
            let path = read_path(call, NAME, &mut input)?;
            end(call, &input)?;
            let target = place.open(ctx, call.source)?;
            let mut root = target.nbt(ctx.plan)?;
            let count = path.remove(&mut root);
            store(ctx, &target, root, count)
        }
        _ => Err(incomplete()),
    }
}

/// `getData` и `getNumeric`.
fn get(
    ctx: &Context<'_>,
    call: &Call<'_>,
    place: &Place<'_>,
    input: &mut Input<'_>,
) -> Result<Outcome, Outcome> {
    if input.is_empty() {
        let source = place.open(ctx, call.source)?;
        return Ok(source.query(&source.nbt(ctx.plan)?, 1));
    }
    let path = read_path(call, NAME, input)?;
    let scale = match input.word() {
        None => None,
        Some(word) => Some(word.parse::<f64>().map_err(|_| {
            call.syntax(
                NAME,
                word,
                false,
                "parsing.double.invalid",
                vec![word.into()],
            )
        })?),
    };
    end(call, input)?;
    let source = place.open(ctx, call.source)?;
    let tag = single(&source.nbt(ctx.plan)?, &path)?;
    let Some(scale) = scale else {
        let result = match &tag {
            Tag::String(text) => text.encode_utf16().count() as i32,
            tag => match snbt::number(tag) {
                Some(number) => number.floor() as i32,
                None => nbt_path::len(tag).unwrap_or(0) as i32,
            },
        };
        return Ok(source.query(&tag, result));
    };
    let Some(number) = snbt::number(&tag) else {
        return Err(failed(
            "commands.data.get.invalid",
            vec![path.as_str().into()],
        ));
    };
    let result = (number * scale).floor() as i32;
    let mut with = vec![Value::from(path.as_str())];
    with.extend(source.labels());
    with.extend([format!("{scale:.2}").into(), result.into()]);
    Ok(report(&source.key("get"), with, result))
}

fn merge(
    ctx: &Context<'_>,
    call: &Call<'_>,
    place: &Place<'_>,
    input: &mut Input<'_>,
) -> Result<Outcome, Outcome> {
    let text = input.rest();
    if text.is_empty() {
        return Err(incomplete());
    }
    let Some(Tag::Compound(patch)) = snbt::parse_value(text) else {
        let key = "argument.nbt.expected.compound";
        return Err(call.syntax(NAME, text, false, key, Vec::new()));
    };
    let target = place.open(ctx, call.source)?;
    let mut root = target.nbt(ctx.plan)?;
    let Tag::Compound(map) = &mut root else {
        return Err(unchanged());
    };
    if nbt_path::too_deep(&Tag::Compound(patch.clone()), 0) {
        return Err(path_error(PathError::TooDeep));
    }
    let before = map.clone();
    snbt::merge_compounds(map, &patch);
    let changed = usize::from(before != *map);
    store(ctx, &target, root, changed)
}

fn modify(
    ctx: &Context<'_>,
    call: &Call<'_>,
    place: &Place<'_>,
    input: &mut Input<'_>,
) -> Result<Outcome, Outcome> {
    enum Mode {
        Insert(i32),
        Set,
        Merge,
    }
    let path = read_path(call, NAME, input)?;
    let mode = match input.word() {
        Some("insert") => Mode::Insert(integer(call, input)?.ok_or_else(incomplete)?),
        Some("prepend") => Mode::Insert(0),
        Some("append") => Mode::Insert(-1),
        Some("set") => Mode::Set,
        Some("merge") => Mode::Merge,
        _ => return Err(incomplete()),
    };
    // `manipulateData`: сперва источник, потом цель.
    let values = values(ctx, call, input)?;
    let target = place.open(ctx, call.source)?;
    let mut root = target.nbt(ctx.plan)?;
    let changed = match mode {
        Mode::Insert(index) => path.insert(&mut root, index, &values),
        Mode::Set => path.set(&mut root, values.last().ok_or_else(unchanged)?),
        Mode::Merge => path.merge(&mut root, &values),
    }
    .map_err(path_error)?;
    store(ctx, &target, root, changed)
}

/// Источник `modify`: `value`, `from`, `string` или `compute`.
fn values(ctx: &Context<'_>, call: &Call<'_>, input: &mut Input<'_>) -> Result<Vec<Tag>, Outcome> {
    match input.word() {
        Some("value") => {
            let text = input.rest();
            if text.is_empty() {
                return Err(incomplete());
            }
            let value = snbt::parse_value(text).ok_or_else(|| {
                call.syntax(NAME, text, false, "argument.nbt.expected.value", Vec::new())
            })?;
            Ok(vec![value])
        }
        Some("compute") => Ok(vec![super::compute::source(ctx, call, input)?]),
        Some(word @ ("from" | "string")) => {
            let kind = input.word().ok_or_else(incomplete)?;
            let place = Place::parse(call, NAME, kind, input)?;
            let path = match input.is_empty() {
                true => None,
                false => Some(read_path(call, NAME, input)?),
            };
            let (mut start, mut stop) = (None, None);
            if word == "string" && path.is_some() {
                start = integer(call, input)?;
                stop = integer(call, input)?;
            }
            end(call, input)?;
            let root = place.open(ctx, call.source)?.nbt(ctx.plan)?;
            let found = match &path {
                Some(path) => path
                    .get(&root)
                    .map_err(path_error)?
                    .into_iter()
                    .map(|tag| tag.into_owned())
                    .collect(),
                None => vec![root],
            };
            if word == "from" {
                return Ok(found);
            }
            found
                .iter()
                .map(|tag| Ok(Tag::String(substring(&as_text(tag)?, start, stop)?)))
                .collect()
        }
        _ => Err(incomplete()),
    }
}

/// `DataCommands.getAsText`: строка и число; остальное — ошибка.
fn as_text(tag: &Tag) -> Result<String, Outcome> {
    match tag {
        Tag::String(text) => Ok(text.clone()),
        tag if snbt::number(tag).is_some() => Ok(snbt::format_tag(tag)),
        tag => Err(failed(
            "commands.data.modify.expected_value",
            vec![snbt::format_tag(tag).into()],
        )),
    }
}

/// `DataCommands.substring`: отрицательные индексы — от конца, счёт в UTF-16.
fn substring(text: &str, start: Option<i32>, end: Option<i32>) -> Result<String, Outcome> {
    let Some(start) = start else {
        return Ok(text.to_owned());
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    let size = units.len() as i32;
    let offset = |index: i32| if index >= 0 { index } else { size + index };
    let (start, end) = (offset(start), end.map_or(size, offset));
    if start < 0 || end > size || start > end {
        return Err(failed(
            "commands.data.modify.invalid_substring",
            vec![start.into(), end.into()],
        ));
    }
    Ok(String::from_utf16_lossy(
        &units[start as usize..end as usize],
    ))
}

/// Записывает правку. `changed` = 0 — «ничего не изменилось».
fn store(
    ctx: &Context<'_>,
    target: &Access,
    root: Tag,
    changed: usize,
) -> Result<Outcome, Outcome> {
    if changed == 0 {
        return Err(unchanged());
    }
    target.set(ctx.plan, root)?;
    Ok(success(
        &target.key("modified"),
        target.labels(),
        changed as i32,
    ))
}

/// `DataCommands.getSingleTag`.
pub(super) fn single(root: &Tag, path: &NbtPath) -> Result<Tag, Outcome> {
    let mut found = path.get(root).map_err(path_error)?;
    if found.len() > 1 {
        return Err(failed("commands.data.get.multiple", Vec::new()));
    }
    Ok(found.remove(0).into_owned())
}

/// Где лежат данные, как это записано в команде.
pub(super) enum Place<'a> {
    Block([args::Coord; 3]),
    Entity(&'a str),
    Storage(String),
}

impl<'a> Place<'a> {
    /// Аргумент после слова `block`, `entity` или `storage` команды `name`.
    pub(super) fn parse(
        call: &Call<'_>,
        name: &str,
        kind: &str,
        input: &mut Input<'a>,
    ) -> Result<Self, Outcome> {
        match kind {
            "block" => {
                let whole = input.rest();
                let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
                    return Err(incomplete());
                };
                args::coords3(x, y, z).map(Self::Block).ok_or_else(|| {
                    let e = args::pos_error(&[x, y, z], 3, true);
                    call.syntax(name, whole, false, e.key, e.with)
                })
            }
            "entity" => {
                let token = input.balanced().ok_or_else(incomplete)?;
                one_entity(call, name, token).map(Self::Entity)
            }
            "storage" => {
                let token = input.word().ok_or_else(incomplete)?;
                crate::play::command_storage::storage_id(token)
                    .map(Self::Storage)
                    .ok_or_else(|| {
                        call.syntax(name, token, false, "argument.id.invalid", Vec::new())
                    })
            }
            _ => Err(incomplete()),
        }
    }

    /// Находит цель (`ArgProvider.access`).
    pub(super) fn open(&self, ctx: &Context<'_>, source: &Source) -> Result<Access, Outcome> {
        match self {
            Self::Block(coords) => {
                let pos = args::block_pos(*coords, ctx.position(source), ctx.basis(source));
                if !ctx.plan.chunk_resident(pos[0], pos[2]) {
                    return Err(failed("argument.pos.unloaded", Vec::new()));
                }
                if !ctx.plan.in_world(pos) {
                    return Err(failed("argument.pos.outofworld", Vec::new()));
                }
                if ctx.plan.block_nbt(pos).is_none() {
                    return Err(failed("commands.data.block.invalid", Vec::new()));
                }
                Ok(Access::Block(pos))
            }
            Self::Entity(token) => {
                let found = ctx
                    .select(source, token, true)
                    .map_err(|e| Outcome::Feedback(e.component()))?;
                let target = found.into_iter().next();
                target
                    .map(|target| Access::Entity(Box::new(target)))
                    .ok_or_else(|| failed("argument.entity.notfound.entity", Vec::new()))
            }
            Self::Storage(id) => Ok(Access::Storage(id.clone())),
        }
    }
}

/// `EntityArgument.entity()`: селектор, который может дать нескольких, — ошибка.
fn one_entity<'a>(call: &Call<'_>, name: &str, token: &'a str) -> Result<&'a str, Outcome> {
    use super::selector::Selector;
    match Selector::parse(token) {
        Ok(found) if found.many() => Err(call.syntax_at_start(name, "argument.entity.toomany")),
        _ => Ok(token),
    }
}

/// `DataAccessor`: найденный блок, сущность или хранилище.
pub(super) enum Access {
    Block([i32; 3]),
    Entity(Box<Target>),
    Storage(String),
}

#[chunkwake_units::own_unit]
impl Access {
    pub(super) fn nbt(&self, plan: &PlayPlan) -> Result<Tag, Outcome> {
        Ok(Tag::Compound(match self {
            Self::Block(pos) => plan
                .block_nbt(*pos)
                .ok_or_else(|| failed("commands.data.block.invalid", Vec::new()))?,
            Self::Entity(target) => plan.entity_nbt(target),
            Self::Storage(id) => command_storage_get(plan, id),
        }))
    }

    pub(super) fn set(&self, plan: &PlayPlan, root: Tag) -> Result<(), Outcome> {
        let Tag::Compound(root) = root else {
            return Ok(());
        };
        match self {
            Self::Block(pos) => {
                plan.store_block_nbt(*pos, root);
                // `BlockDataAccessor.setData` → `sendBlockUpdated`.
                plan.resend_block(*pos);
            }
            // Игрока команда не правит.
            Self::Entity(target) if target.game_mode.is_some() => {
                return Err(failed("commands.data.entity.invalid", Vec::new()));
            }
            Self::Entity(target) => {
                plan.store_entity_nbt(target, root);
            }
            Self::Storage(id) => {
                command_storage_set(plan, id, root);
            }
        }
        Ok(())
    }

    fn key(&self, what: &str) -> String {
        let kind = match self {
            Self::Block(_) => "block",
            Self::Entity(_) => "entity",
            Self::Storage(_) => "storage",
        };
        format!("commands.data.{kind}.{what}")
    }

    /// Чьи данные: у блока три числа, у остальных — одно имя.
    fn labels(&self) -> Vec<Value> {
        match self {
            Self::Block(pos) => pos.map(Value::from).to_vec(),
            Self::Entity(target) => vec![target.shown()],
            Self::Storage(id) => vec![id.as_str().into()],
        }
    }

    fn query(&self, tag: &Tag, result: i32) -> Outcome {
        let mut with = self.labels();
        with.push(super::nbt_text::pretty(tag));
        report(&self.key("query"), with, result)
    }
}

/// Путь NBT; ошибка указывает на место в строке.
pub(super) fn read_path(
    call: &Call<'_>,
    name: &str,
    input: &mut Input<'_>,
) -> Result<NbtPath, Outcome> {
    let text = input.rest();
    if text.is_empty() {
        return Err(incomplete());
    }
    match NbtPath::read(text) {
        Ok((path, used)) => {
            input.skip(used);
            Ok(path)
        }
        Err(e) => {
            let with = e.with.map(Value::from).into_iter().collect();
            Err(call.syntax(name, &text[e.at..], false, e.key, with))
        }
    }
}

pub(super) fn path_error(error: PathError) -> Outcome {
    let shown = |tag: Tag| vec![snbt::format_tag(&tag).into()];
    match error {
        PathError::NothingFound(path) => {
            failed("arguments.nbtpath.nothing_found", vec![path.into()])
        }
        PathError::TooDeep => failed("arguments.nbtpath.too_deep", Vec::new()),
        PathError::ExpectedList(tag) => failed("commands.data.modify.expected_list", shown(tag)),
        PathError::ExpectedObject(tag) => {
            failed("commands.data.modify.expected_object", shown(tag))
        }
        PathError::InvalidIndex(index) => {
            failed("commands.data.modify.invalid_index", vec![index.into()])
        }
    }
}

fn unchanged() -> Outcome {
    failed("commands.data.merge.failed", Vec::new())
}

/// Команда оборвана: диспетчер ответит ошибкой в конце строки.
fn incomplete() -> Outcome {
    usage("/data get|merge|modify|remove <block|entity|storage> …")
}

/// Необязательное целое.
fn integer(call: &Call<'_>, input: &mut Input<'_>) -> Result<Option<i32>, Outcome> {
    let Some(word) = input.word() else {
        return Ok(None);
    };
    word.parse()
        .map(Some)
        .map_err(|_| call.syntax(NAME, word, false, "parsing.int.invalid", vec![word.into()]))
}

/// После последнего аргумента ничего нет.
fn end(call: &Call<'_>, input: &Input<'_>) -> Result<(), Outcome> {
    if input.is_empty() {
        return Ok(());
    }
    let key = "command.unknown.argument";
    Err(call.syntax(NAME, input.rest(), false, key, Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_counts_from_both_ends() {
        let cut = |start, end| substring("привет😀", start, end).ok();
        assert_eq!(cut(None, None).as_deref(), Some("привет😀"));
        assert_eq!(cut(Some(1), Some(3)).as_deref(), Some("ри"));
        assert_eq!(cut(Some(-2), None).as_deref(), Some("😀"));
        assert_eq!(cut(Some(0), Some(-2)).as_deref(), Some("привет"));
        assert_eq!(cut(Some(9), None), None);
        assert_eq!(cut(Some(3), Some(2)), None);
    }

    #[test]
    fn only_strings_and_numbers_become_text() {
        assert_eq!(as_text(&Tag::Byte(3)).ok().as_deref(), Some("3b"));
        assert_eq!(as_text(&Tag::String("a".into())).ok().as_deref(), Some("a"));
        assert!(as_text(&Tag::List(Vec::new())).is_err());
    }
}
