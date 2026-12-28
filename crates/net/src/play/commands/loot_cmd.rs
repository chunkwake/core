//! `/loot`: `give`, `spawn`, `insert` и `replace` из четырёх источников.
//!
//! `loot` — таблица в командном контексте (без подставленного убийства и без
//! руки). `kill` — таблица вида, как при смерти от руки исполнителя, но моб
//! остаётся жив. `mine` — таблица блока выбранным инструментом, блок не
//! ломается; шалкер и знамя одеваются так же, как при поломке. `fish` —
//! названная таблица и удочка. Ролл — `crate::loot::roll_with`: карты
//! по-прежнему рисует `loot_extra`, а функции, которых движок не знает
//! (`set_damage`, чары, зелья), считает `item_modifier`.

use super::Context;
use super::args::{self, Basis};
use super::dispatch::{Call, Outcome, Source, failed, report};
use super::entity::usage;
use super::item::parse_item;
use super::loot_eval::Scene;
use crate::live::Control;
use crate::loot::Ctx;
use crate::play::PlayPlan;
use chunkwake_protocol::components;
use chunkwake_protocol::inventory::{Slot, Stack};
use chunkwake_units::own_unit;
use serde_json::{Value, json};
use uuid::Uuid;

/// Цвета овцы в том же порядке, что у дропа при смерти.
const SHEEP_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

#[own_unit]
impl PlayPlan {}

/// `/loot …`: разбор пути и хвоста.
pub(super) fn loot(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let path: Vec<&str> = call.path.iter().map(String::as_str).collect();
    let mut input = call.t();
    match path.first().copied() {
        Some("give") => give(ctx, call.source, &path, &mut input),
        Some("spawn") => spawn(ctx, call.source, &mut input),
        Some("insert") => insert(ctx, call.source, &mut input),
        Some("replace") if path.get(1) == Some(&"entity") => {
            replace_entity(ctx, call.source, &mut input)
        }
        Some("replace") => replace_block(ctx, call.source, &mut input),
        _ => usage("/loot give players <targets> loot <table>"),
    }
}

/// Ответ `/loot` (`CommandResponseTracker`): один сброшенный стак называется
/// по имени, несколько — общим числом предметов. Админам не сообщается,
/// результат команды — число предметов.
fn dropped(ctx: &Context<'_>, tracked: &[Stack], table: Option<&str>) -> Outcome {
    let total: i32 = tracked.iter().map(|stack| stack.count).sum();
    let (mut key, mut with) = match tracked {
        [one] => (
            "commands.drop.success.single",
            vec![json!(one.count), ctx.plan.item_description(one.item)],
        ),
        _ => ("commands.drop.success.multiple", vec![json!(total)]),
    };
    if let Some(table) = table {
        key = if tracked.len() == 1 {
            "commands.drop.success.single_with_table"
        } else {
            "commands.drop.success.multiple_with_table"
        };
        with.push(json!({"text": table}));
    }
    report(key, with, total)
}

fn not_container(pos: [i32; 3]) -> Outcome {
    failed(
        "commands.item.target.not_a_container",
        vec![json!(pos[0]), json!(pos[1]), json!(pos[2])],
    )
}

fn no_such_slot(slot: &str) -> Outcome {
    failed(
        "commands.item.target.no_such_slot",
        vec![json!({"text": slot})],
    )
}

/// `/loot insert <pos> loot <table>`: положить лут в контейнер.
fn insert(ctx: &Context<'_>, source: &Source, input: &mut args::Input<'_>) -> Outcome {
    const USAGE: &str = "/loot insert <pos> loot <table>";
    let Some(pos) = read_block_pos(ctx, source, input, USAGE) else {
        return usage(USAGE);
    };
    let rolled = match read_source(ctx, source, input, USAGE) {
        Ok(rolled) => rolled,
        Err(outcome) => return outcome,
    };
    if ctx.plan.container_slots(pos).is_none() {
        return not_container(pos);
    }
    let mut tracked = Vec::new();
    for stack in &rolled.stacks {
        if ctx.plan.container_add(pos, *stack) {
            tracked.push(*stack);
        }
    }
    dropped(ctx, &tracked, rolled.table.as_deref())
}

/// `/loot replace entity <targets> <slot> [count] loot <table>`.
///
/// Без `count` стопки ложатся подряд, начиная со слота. С `count` эти слоты
/// сначала очищаются, лишние стопки отбрасываются, нехватка стопок оставляет
/// пустоту. Если подряд идущих слотов меньше, чем `count`, инвентарь не меняется.
fn replace_entity(ctx: &Context<'_>, source: &Source, input: &mut args::Input<'_>) -> Outcome {
    const USAGE: &str = "/loot replace entity <targets> <slot> [count] loot <table>";
    let Some(targets_token) = input.balanced() else {
        return usage(USAGE);
    };
    let targets = match ctx.select(source, targets_token, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(slot_token) = input.balanced() else {
        return usage(USAGE);
    };
    let Some(first) = single_slot(slot_token) else {
        return super::item_cmd::unknown_slot(slot_token);
    };
    let count = match read_slot_count(input) {
        Ok(count) => count,
        Err(outcome) => return outcome,
    };
    let rolled = match read_source(ctx, source, input, USAGE) {
        Ok(rolled) => rolled,
        Err(outcome) => return outcome,
    };
    let mut tracked = Vec::new();
    for target in &targets {
        if target.game_mode.is_none() {
            continue;
        }
        let windows = player_span(selected_slot(ctx, target.uuid), first);
        for (window, stack) in planned_writes(windows, &rolled.stacks, count) {
            ctx.plan
                .push_control(target.uuid, Control::Slot(window, stack));
            tracked.extend(stack);
        }
    }
    dropped(ctx, &tracked, rolled.table.as_deref())
}

/// Необязательное число слотов перед источником добычи.
fn read_slot_count(input: &mut args::Input<'_>) -> Result<Option<i32>, Outcome> {
    match input.peek_word() {
        Some(word) if word.parse::<i64>().is_ok() => {
            input.word();
            match word.parse::<i32>() {
                Ok(count) if count >= 0 => Ok(Some(count)),
                _ => Err(int_error(word, 0, i32::MAX)),
            }
        }
        _ => Ok(None),
    }
}

fn int_error(token: &str, min: i32, max: i32) -> Outcome {
    let error = super::args::int_error(token, min, max);
    Outcome::Feedback(error.component())
}

/// Запись в подряд идущие слоты: `count` слотов (без него — по числу стопок),
/// нехватка стопок оставляет пустоту, слоты, которых у цели нет, пропускаются
/// вместе со своей стопкой.
fn planned_writes(
    windows: impl Iterator<Item = Option<usize>>,
    rolled: &[Stack],
    count: Option<i32>,
) -> Vec<(usize, Slot)> {
    let count = count.map_or(rolled.len(), |count| count as usize);
    windows
        .take(count)
        .enumerate()
        .filter_map(|(index, window)| Some((window?, rolled.get(index).copied())))
        .collect()
}

/// Номер слота по имени одиночного диапазона (`SlotArgument`).
fn single_slot(token: &str) -> Option<i32> {
    match super::item_cmd::slot_ids(token)?.as_slice() {
        [id] => Some(*id),
        _ => None,
    }
}

/// Слоты игрока подряд от номера `first`, как их перебирает `setSlots`.
fn player_span(selected: usize, first: i32) -> impl Iterator<Item = Option<usize>> {
    (first..=106).map(move |id| super::item_cmd::player_window(selected, id))
}

fn selected_slot(ctx: &Context<'_>, uuid: Uuid) -> usize {
    ctx.plan
        .live
        .lock()
        .unwrap()
        .get(&uuid)
        .map_or(0, |live| live.selected)
}

/// `/loot replace block <pos> <slot> [count] loot <table>`.
fn replace_block(ctx: &Context<'_>, source: &Source, input: &mut args::Input<'_>) -> Outcome {
    const USAGE: &str = "/loot replace block <pos> <slot> [count] loot <table>";
    let Some(pos) = read_block_pos(ctx, source, input, USAGE) else {
        return usage(USAGE);
    };
    let Some(slot_token) = input.balanced() else {
        return usage(USAGE);
    };
    let Some(slot) = single_slot(slot_token) else {
        return super::item_cmd::unknown_slot(slot_token);
    };
    let count = match read_slot_count(input) {
        Ok(count) => count,
        Err(outcome) => return outcome,
    };
    let rolled = match read_source(ctx, source, input, USAGE) {
        Ok(rolled) => rolled,
        Err(outcome) => return outcome,
    };
    let Some(mut slots) = ctx.plan.container_slots(pos) else {
        return not_container(pos);
    };
    let Some(slot) = usize::try_from(slot).ok().filter(|s| *s < slots.len()) else {
        return no_such_slot(slot_token);
    };
    let limit = count.map_or(rolled.stacks.len(), |count| count as usize);
    let mut tracked = Vec::new();
    for offset in 0..limit.min(slots.len() - slot) {
        let stack = rolled.stacks.get(offset).copied();
        slots[slot + offset] = stack;
        tracked.extend(stack);
    }
    ctx.plan.set_container_slots(pos, &slots);
    dropped(ctx, &tracked, rolled.table.as_deref())
}

/// Позиция блока из трёх слов (`~` считается от исполнителя).
fn read_block_pos(
    ctx: &Context<'_>,
    source: &Source,
    input: &mut args::Input<'_>,
    _usage: &str,
) -> Option<[i32; 3]> {
    let (x, y, z) = (input.word()?, input.word()?, input.word()?);
    let coords = args::coords3(x, y, z)?;
    Some(args::block_pos(
        coords,
        call_base(ctx, source),
        basis_of(ctx, source),
    ))
}

fn give(ctx: &Context<'_>, source: &Source, path: &[&str], input: &mut args::Input<'_>) -> Outcome {
    // Путь — только `give`: `players` это аргумент, хвост начинается с целей.
    let _ = path;
    let Some(targets_token) = input.word() else {
        return usage("/loot give players <targets> loot <table>");
    };
    let targets = match ctx.select(source, targets_token, false) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let targets: Vec<_> = targets
        .into_iter()
        .filter(|target| target.game_mode.is_some())
        .collect();
    if targets.is_empty() {
        return failed("argument.entity.notfound.player", Vec::new());
    }
    let rolled = match read_source(
        ctx,
        source,
        input,
        "/loot give <targets> <loot|kill|mine|fish>",
    ) {
        Ok(rolled) => rolled,
        Err(outcome) => return outcome,
    };
    let mut tracked = Vec::new();
    for target in &targets {
        for stack in &rolled.stacks {
            if ctx.plan.give_item(
                target.uuid,
                stack.item,
                stack.count,
                stack.extra,
                stack.damage,
            ) {
                tracked.push(*stack);
            }
        }
    }
    dropped(ctx, &tracked, rolled.table.as_deref())
}

fn spawn(ctx: &Context<'_>, source: &Source, input: &mut args::Input<'_>) -> Outcome {
    let Some(x) = input.word() else {
        return usage("/loot spawn <pos> loot <table>");
    };
    let Some(y) = input.word() else {
        return usage("/loot spawn <pos> loot <table>");
    };
    let Some(z) = input.word() else {
        return usage("/loot spawn <pos> loot <table>");
    };
    let Some(coords) = args::vec3(x, y, z) else {
        return Outcome::Feedback(json!({
            "text": format!("cannot read the position \"{x} {y} {z}\": use numbers or ~"),
            "color": "red",
        }));
    };
    let at = basis_of(ctx, source).resolve(coords, call_base(ctx, source));
    let rolled = match read_source(
        ctx,
        source,
        input,
        "/loot spawn <pos> <loot|kill|mine|fish>",
    ) {
        Ok(rolled) => rolled,
        Err(outcome) => return outcome,
    };
    for stack in &rolled.stacks {
        ctx.plan.drop_in_world(at, *stack);
    }
    dropped(ctx, &rolled.stacks, rolled.table.as_deref())
}

/// Стопки одного ролла и таблица, которую называет ответ (`kill` и `mine`).
struct Rolled {
    stacks: Vec<Stack>,
    table: Option<String>,
}

/// Инструмент `mine` и `fish`. Пустой — чар нет, даже если в руке исполнителя что-то лежит.
enum ToolPick {
    Empty,
    Main,
    Off,
    Given(Stack),
}

/// Свойства моба, которые читает таблица вида.
struct MobBits {
    table: String,
    color: String,
    sheared: String,
    on_fire: String,
    size: String,
}

/// `loot` / `kill` / `mine` / `fish` после приёмника.
fn read_source(
    ctx: &Context<'_>,
    source: &Source,
    input: &mut args::Input<'_>,
    usage_text: &str,
) -> Result<Rolled, Outcome> {
    let Some(word) = input.word() else {
        return Err(usage(usage_text));
    };
    match word {
        "loot" => {
            let Some(table) = input.word() else {
                return Err(usage(usage_text));
            };
            let name = known_table(ctx, table)?;
            let origin = pose(ctx, source).0.map(|v| v.floor() as i32);
            roll(
                ctx,
                source,
                &name,
                "",
                ToolPick::Empty,
                false,
                None,
                origin,
                false,
                None,
            )
        }
        "kill" => {
            let Some(token) = input.word() else {
                return Err(usage(usage_text));
            };
            roll_kill(ctx, source, token)
        }
        "mine" => {
            let Some(pos) = read_block_pos(ctx, source, input, usage_text) else {
                return Err(usage(usage_text));
            };
            let tool = read_tool(ctx, input)?;
            roll_mine(ctx, source, pos, tool)
        }
        "fish" => {
            let Some(table) = input.word() else {
                return Err(usage(usage_text));
            };
            let name = known_table(ctx, table)?;
            let Some(pos) = read_block_pos(ctx, source, input, usage_text) else {
                return Err(usage(usage_text));
            };
            let tool = read_tool(ctx, input)?;
            roll(ctx, source, &name, "", tool, false, None, pos, false, None)
        }
        other => Err(Outcome::Feedback(json!({
            "text": format!(
                "expected loot, kill, mine or fish, got \"{other}\""
            ),
            "color": "red",
        }))),
    }
}

fn known_table(ctx: &Context<'_>, table: &str) -> Result<String, Outcome> {
    let name = args::resource_name(table);
    if ctx.plan.survival.loot.table(&name).is_none() {
        return Err(failed(
            "argument.resource.not_found",
            vec![
                Value::String(name),
                Value::String("minecraft:loot_table".into()),
            ],
        ));
    }
    Ok(name)
}

fn read_tool(ctx: &Context<'_>, input: &mut args::Input<'_>) -> Result<ToolPick, Outcome> {
    let Some(token) = input.peek_word() else {
        return Ok(ToolPick::Empty);
    };
    match token {
        "mainhand" => {
            input.word();
            Ok(ToolPick::Main)
        }
        "offhand" => {
            input.word();
            Ok(ToolPick::Off)
        }
        _ => {
            let Some(token) = input.balanced() else {
                return Ok(ToolPick::Empty);
            };
            let Some(parsed) = parse_item(token, &ctx.plan.survival.item_ids) else {
                return Err(failed(
                    "argument.item.id.invalid",
                    vec![json!({"text": token})],
                ));
            };
            let mut stack = Stack::new(parsed.id, 1);
            stack.extra = parsed.extra;
            stack.damage = parsed.damage.unwrap_or(0);
            Ok(ToolPick::Given(stack))
        }
    }
}

fn roll_kill(ctx: &Context<'_>, source: &Source, token: &str) -> Result<Rolled, Outcome> {
    let targets = match ctx.select_any(source, token, true) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    if targets.is_empty() {
        return Err(failed("argument.entity.notfound.entity", Vec::new()));
    }
    if targets.len() != 1 {
        return Err(failed("argument.entity.toomany", Vec::new()));
    }
    let target = &targets[0];
    if target.game_mode.is_some() {
        return Ok(Rolled {
            stacks: Vec::new(),
            table: Some("minecraft:entities/player".into()),
        });
    }
    let _there = ctx.plan.enter(target);
    let bits = mob_bits(ctx.plan, target.entity_id);
    let table = if let Some(bits) = &bits {
        bits.table.clone()
    } else {
        let path = target
            .name
            .strip_prefix("minecraft:")
            .unwrap_or(target.name.as_str());
        format!("minecraft:entities/{path}")
    };
    if ctx.plan.survival.loot.table(&table).is_none() {
        return Err(failed("commands.drop.no_loot_table", vec![target.shown()]));
    }
    let origin = target.pos.map(|v| v.floor() as i32);
    roll(
        ctx,
        source,
        &table,
        "",
        ToolPick::Main,
        // `LAST_DAMAGE_PLAYER` есть, только если команду выполняет игрок.
        source.uuid.is_some(),
        bits,
        origin,
        true,
        None,
    )
    .map(|rolled| Rolled {
        table: Some(table.clone()),
        ..rolled
    })
}

fn mob_bits(plan: &PlayPlan, entity_id: i32) -> Option<MobBits> {
    let mobs = plan.sim().mobs.lock().unwrap();
    let mob = &mobs.get(&entity_id)?.mob;
    Some(MobBits {
        table: mob.species.loot().to_owned(),
        color: SHEEP_COLORS[mob.color as usize % 16].to_owned(),
        sheared: mob.sheared.to_string(),
        on_fire: mob.on_fire.to_string(),
        size: mob.cube_size.to_string(),
    })
}

fn roll_mine(
    ctx: &Context<'_>,
    source: &Source,
    pos: [i32; 3],
    tool: ToolPick,
) -> Result<Rolled, Outcome> {
    let block = ctx
        .plan
        .block_name_at(pos)
        .unwrap_or_else(|| "minecraft:air".into());
    let path = block.strip_prefix("minecraft:").unwrap_or(block.as_str());
    let table = format!("minecraft:blocks/{path}");
    if ctx.plan.survival.loot.table(&table).is_none() {
        return Err(failed(
            "commands.drop.no_loot_table.block",
            vec![json!({"translate": format!("block.minecraft.{path}")})],
        ));
    }
    let state = ctx.plan.block_state_at(pos);
    roll(
        ctx,
        source,
        &table,
        &block,
        tool,
        true,
        None,
        pos,
        false,
        Some((pos, state)),
    )
    .map(|rolled| Rolled {
        table: Some(table.clone()),
        ..rolled
    })
}

#[allow(clippy::too_many_arguments)]
fn roll(
    ctx: &Context<'_>,
    source: &Source,
    table: &str,
    block: &str,
    tool: ToolPick,
    killed_by_player: bool,
    bits: Option<MobBits>,
    origin: [i32; 3],
    smelt_drops: bool,
    dress: Option<([i32; 3], Option<u32>)>,
) -> Result<Rolled, Outcome> {
    let tables = &*ctx.plan.survival.loot;
    let mut scene = Scene::command(ctx, source);
    if let Some((pos, state)) = dress {
        scene.block_entity_param = true;
        scene.block_nbt = ctx.plan.block_entity(pos).map(|be| be.nbt);
        scene.block_state_param = true;
        scene.block_state = state;
    }
    match &tool {
        ToolPick::Empty => {
            scene.tool = None;
            scene.offhand = None;
        }
        ToolPick::Main => {}
        ToolPick::Off => scene.tool = scene.offhand,
        ToolPick::Given(stack) => scene.tool = Some(*stack),
    }
    let tool_name = scene
        .tool
        .map(|stack| ctx.plan.item_name(stack.item).to_owned());
    let tool_item = scene.tool.map(|stack| stack.item);
    let tool_extra = scene.tool.map(|stack| stack.extra).unwrap_or(0);
    let level = |name: &str| components::stack_level(tool_extra, name);
    let prop = |key: &str| {
        dress.and_then(|(_, state)| state).and_then(|state| {
            ctx.plan
                .survival
                .placement
                .prop(state, key)
                .map(str::to_owned)
        })
    };
    let smelt = |name: &str| {
        if !smelt_drops {
            return None;
        }
        let item = ctx.plan.item_id(name)?;
        let cooked = ctx.plan.survival.recipes.cooking(0, item)?;
        Some(ctx.plan.item_name(cooked.result.0).to_owned())
    };
    let entity = |key: &str| {
        let bits = bits.as_ref()?;
        match key {
            "color" => Some(bits.color.clone()),
            "sheared" => Some(bits.sheared.clone()),
            "on_fire" => Some(bits.on_fire.clone()),
            "size" => Some(bits.size.clone()),
            _ => None,
        }
    };
    let loot_ctx = Ctx {
        prop: &prop,
        table,
        block,
        tool: tool_name.as_deref(),
        level: &level,
        entity: bits.as_ref().map(|_| &entity as &crate::loot::Props),
        killed_by_player,
        smelt: &smelt,
        tagged: &|tag| tool_item.is_some_and(|id| ctx.plan.item_tagged(id, tag)),
        location: &|c| super::loot_eval::location_holds(ctx.plan, origin, c),
    };
    if block == "minecraft:decorated_pot" && prop("cracked").as_deref() == Some("true") {
        let nbt = dress.and_then(|(pos, _)| ctx.plan.block_entity(pos).map(|be| be.nbt));
        return Ok(Rolled {
            stacks: ctx.plan.pot_sherd_drops(nbt.as_ref()),
            table: None,
        });
    }
    let mut rng = rand::thread_rng();
    let drops = crate::loot::roll_with(
        tables,
        &loot_ctx,
        &mut rng,
        &mut |function, name, count, damage, extra| {
            apply_unknown(ctx, &mut scene, function, name, count, damage, extra)
        },
    );
    let mut stacks = stacks_of(ctx, drops, origin);
    if let Some((pos, _)) = dress {
        let be = ctx.plan.block_entity(pos);
        let name = ctx.plan.block_name_at(pos).unwrap_or_default();
        stacks = ctx.plan.dress_container_loot(be.as_ref(), &name, stacks);
        stacks = ctx.plan.dress_banner_loot(be.as_ref(), stacks);
    }
    Ok(Rolled {
        stacks,
        table: None,
    })
}

/// Слом блока: та же неизвестная функция, что у `/loot mine`, но контекст — сам блок.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_block_drop(
    plan: &PlayPlan,
    function: &Value,
    name: &str,
    count: i32,
    damage: i32,
    extra: u32,
    state: Option<u32>,
    nbt: Option<&chunkwake_world::nbt::Compound>,
) -> (String, i32, i32, u32) {
    let keep = (name.to_owned(), count, damage, extra);
    let Some(id) = plan.item_id_named(name) else {
        return keep;
    };
    let mut stack = Stack::new(id, count.max(0));
    stack.damage = damage;
    stack.extra = extra;
    let mut function = function.clone();
    if let Some(object) = function.as_object_mut() {
        object.remove("condition");
        object.remove("conditions");
    }
    let mut scene = Scene::for_block(plan, state, nbt.cloned());
    let roots = super::item_modifier::roots(plan);
    let item_name = |id: i32| plan.item_name(id).to_owned();
    match super::item_modifier::apply(
        Some(stack),
        &function,
        &plan.survival.item_ids,
        &item_name,
        &roots,
        &mut scene,
    ) {
        Ok(Some(stack)) => (
            plan.item_name(stack.item).to_owned(),
            stack.count,
            stack.damage,
            stack.extra,
        ),
        Ok(None) => (name.to_owned(), 0, damage, extra),
        Err(_) => keep,
    }
}

/// Функция, которую `loot.rs` не знает. Ошибка оставляет стопку: `copy_components`
/// у `loot` / `kill` / `fish` копировать нечего, а у `mine` это делают `dress_*`.
fn apply_unknown(
    ctx: &Context<'_>,
    scene: &mut Scene<'_>,
    function: &Value,
    name: &str,
    count: i32,
    damage: i32,
    extra: u32,
) -> (String, i32, i32, u32) {
    let keep = (name.to_owned(), count, damage, extra);
    let Some(id) = ctx.plan.item_id_named(name) else {
        return keep;
    };
    let mut stack = Stack::new(id, count.max(0));
    stack.damage = damage;
    stack.extra = extra;
    let mut function = function.clone();
    if let Some(object) = function.as_object_mut() {
        object.remove("condition");
        object.remove("conditions");
    }
    let roots = super::item_modifier::roots(ctx.plan);
    let item_name = |id: i32| ctx.plan.item_name(id).to_owned();
    match super::item_modifier::apply(
        Some(stack),
        &function,
        &ctx.plan.survival.item_ids,
        &item_name,
        &roots,
        scene,
    ) {
        Ok(Some(stack)) => (
            ctx.plan.item_name(stack.item).to_owned(),
            stack.count,
            stack.damage,
            stack.extra,
        ),
        Ok(None) => (name.to_owned(), 0, damage, extra),
        Err(_) => keep,
    }
}

fn stacks_of(ctx: &Context<'_>, drops: Vec<crate::loot::LootDrop>, origin: [i32; 3]) -> Vec<Stack> {
    drops
        .into_iter()
        .flat_map(|drop| ctx.plan.drop_stacks(&drop, Some(origin)))
        .collect()
}

/// Компоненты функции и карта сокровищ на одной стопке.
pub(crate) fn combine_extra(base: u32, map: u32) -> u32 {
    if base == 0 {
        return map;
    }
    if map == 0 {
        return base;
    }
    let mut extra = (*components::get(base)).clone();
    if extra.map_id.is_none() {
        extra.map_id = components::get(map).map_id;
    }
    components::intern(extra)
}

fn basis_of(ctx: &Context<'_>, source: &Source) -> Basis {
    let (_, yaw, pitch) = pose(ctx, source);
    Basis::from_rotation(yaw, pitch)
}

fn call_base(ctx: &Context<'_>, source: &Source) -> [f64; 3] {
    pose(ctx, source).0
}

fn pose(ctx: &Context<'_>, source: &Source) -> ([f64; 3], f32, f32) {
    if let Some(origin) = ctx.execution_origin() {
        return origin;
    }
    if let Some(uuid) = source.uuid
        && let Some(pose) = ctx.pose(uuid)
    {
        return pose;
    }
    (ctx.spawn(), 0.0, 0.0)
}

fn tool_tail() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, item_stack};
    vec![
        Spec::leaf("mainhand", GAMEMASTERS, loot),
        Spec::leaf("offhand", GAMEMASTERS, loot),
        Spec::arg_leaf("tool", GAMEMASTERS, item_stack(), loot),
    ]
}

fn block_tool() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos};
    let mut pos = Spec::arg("pos", GAMEMASTERS, block_pos(), tool_tail());
    pos.exec = true;
    pos.handler = Some(loot);
    pos
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos, ent, int, loot_table, vec3};
    let sources = || {
        let pos = block_tool();
        vec![
            Spec::group(
                "fish",
                GAMEMASTERS,
                vec![Spec::arg(
                    "loot_table",
                    GAMEMASTERS,
                    loot_table("minecraft:fishing"),
                    vec![pos.clone()],
                )],
            ),
            Spec::group(
                "kill",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "target",
                    GAMEMASTERS,
                    ent(false, true),
                    loot,
                )],
            ),
            Spec::group(
                "loot",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "loot_table",
                    GAMEMASTERS,
                    loot_table("minecraft:chest"),
                    loot,
                )],
            ),
            Spec::group("mine", GAMEMASTERS, vec![pos]),
        ]
    };
    let targets = Spec::arg("players", GAMEMASTERS, ent(true, false), sources());
    let spawn = Spec::arg("targetPos", GAMEMASTERS, vec3(), sources());
    let insert = Spec::arg("targetPos", GAMEMASTERS, block_pos(), sources());
    let slot_children = |count_min, count_max| {
        let mut children = vec![Spec::arg(
            "count",
            GAMEMASTERS,
            int(count_min, count_max),
            sources(),
        )];
        children.extend(sources());
        children
    };
    let slot = Spec::arg(
        "slot",
        GAMEMASTERS,
        chunkwake_protocol::text::Parser::ItemSlot,
        slot_children(0, i32::MAX),
    );
    let replace_block = Spec::arg("targetPos", GAMEMASTERS, block_pos(), vec![slot]);
    vec![
        Spec::group(
            "loot",
            GAMEMASTERS,
            vec![
                Spec::group("give", GAMEMASTERS, vec![targets]),
                Spec::group("insert", GAMEMASTERS, vec![insert]),
                Spec::group(
                    "replace",
                    GAMEMASTERS,
                    vec![
                        Spec::group("block", GAMEMASTERS, vec![replace_block]),
                        Spec::group(
                            "entity",
                            GAMEMASTERS,
                            vec![Spec::arg(
                                "entities",
                                GAMEMASTERS,
                                ent(false, false),
                                vec![Spec::arg(
                                    "slot",
                                    GAMEMASTERS,
                                    chunkwake_protocol::text::Parser::ItemSlot,
                                    slot_children(0, i32::MAX),
                                )],
                            )],
                        ),
                    ],
                ),
                Spec::group("spawn", GAMEMASTERS, vec![spawn]),
            ],
        )
        .with_handler(loot),
    ]
}
