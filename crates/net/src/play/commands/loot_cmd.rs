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
use super::dispatch::{Call, Outcome, Source, translate};
use super::entity::usage;
use super::item::parse_item;
use super::loot_eval::Scene;
use crate::live::Control;
use crate::loot::Ctx;
use crate::play::PlayPlan;
use crate::survival::OFFHAND;
use chunkwake_protocol::components;
use chunkwake_protocol::inventory::{Slot, Stack};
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

impl PlayPlan {
    /// Максимум в стопке для предмета (`item_stack` компонента).
    pub(crate) fn stack_limit(&self, item: i32) -> i32 {
        self.max_stack(item).max(1)
    }
}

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

/// Куда положить лут из `/loot insert` и `/loot replace block`.
fn container_source(
    ctx: &Context<'_>,
    source: &Source,
    input: &mut args::Input<'_>,
    usage_text: &str,
) -> Result<Vec<Stack>, Outcome> {
    read_source(ctx, source, input, usage_text).map(|rolled| rolled.stacks)
}

/// `/loot insert <pos> loot <table>`: положить лут в контейнер.
fn insert(ctx: &Context<'_>, source: &Source, input: &mut args::Input<'_>) -> Outcome {
    const USAGE: &str = "/loot insert <pos> loot <table>";
    let Some(pos) = read_block_pos(ctx, source, input, USAGE) else {
        return usage(USAGE);
    };
    let rolled = match container_source(ctx, source, input, USAGE) {
        Ok(list) => list,
        Err(outcome) => return outcome,
    };
    if ctx.plan.container_slots(pos).is_none() {
        return failed(
            "commands.loot.replace.block.notAContainer",
            vec![json!(pos[0]), json!(pos[1]), json!(pos[2])],
        );
    }
    if rolled.is_empty() {
        return failed("commands.loot.failed", Vec::new());
    }
    let mut placed = 0;
    for stack in rolled {
        if ctx.plan.container_add(pos, stack) {
            placed += 1;
        }
    }
    if placed == 0 {
        return failed("commands.loot.failed", Vec::new());
    }
    Outcome::Feedback(translate(
        "commands.loot.insert.success",
        vec![json!(placed), json!(pos[0]), json!(pos[1]), json!(pos[2])],
    ))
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
    if let Err(error) = player_span(0, slot_token) {
        return slot_error(slot_token, error);
    }
    let count = match input.peek_word() {
        Some(word) if word.parse::<i32>().is_ok() => {
            input.word();
            match word.parse::<i32>() {
                Ok(count) if count >= 0 => Some(count),
                _ => {
                    return failed(
                        "argument.integer.range",
                        vec![json!(0), json!(i32::MAX), json!({"text": word})],
                    );
                }
            }
        }
        _ => None,
    };
    let rolled = match container_source(ctx, source, input, USAGE) {
        Ok(list) => list,
        Err(outcome) => return outcome,
    };
    if rolled.is_empty() && count != Some(0) {
        return failed("commands.loot.failed", Vec::new());
    }
    let mut changed_targets = 0i32;
    let mut changed_slots = 0i32;
    let mut last_name = String::new();
    let mut last_error = None;
    for target in &targets {
        if target.game_mode.is_none() {
            last_error = Some(no_such_entity_slot(slot_token));
            continue;
        }
        let windows = match player_span(selected_slot(ctx, target.uuid), slot_token) {
            Ok(windows) => windows,
            Err(error) => return slot_error(slot_token, error),
        };
        let writes = match planned_writes(&windows, &rolled, count) {
            Ok(writes) => writes,
            Err(()) => {
                last_error = Some(no_such_entity_slot(slot_token));
                continue;
            }
        };
        for (window, stack) in &writes {
            ctx.plan
                .push_control(target.uuid, Control::Slot(*window, *stack));
        }
        changed_slots = writes.len() as i32;
        changed_targets += 1;
        last_name.clone_from(&target.name);
    }
    if changed_targets == 0 {
        return last_error.unwrap_or_else(|| no_such_entity_slot(slot_token));
    }
    if targets.len() == 1 {
        Outcome::Feedback(translate(
            "commands.loot.replace.entity.success.single",
            vec![json!(changed_slots), json!({"text": last_name})],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.loot.replace.entity.success.multiple",
            vec![json!(changed_targets)],
        ))
    }
}

/// Запись в подряд идущие слоты. `Err` — `count` не помещается в хвост группы.
fn planned_writes(
    windows: &[usize],
    rolled: &[Stack],
    count: Option<i32>,
) -> Result<Vec<(usize, Slot)>, ()> {
    match count {
        Some(count) => {
            let count = count as usize;
            if count > windows.len() {
                return Err(());
            }
            Ok((0..count)
                .map(|index| (windows[index], rolled.get(index).copied()))
                .collect())
        }
        None => {
            let count = windows.len().min(rolled.len());
            Ok(windows
                .iter()
                .take(count)
                .zip(rolled)
                .map(|(&window, stack)| (window, Some(*stack)))
                .collect())
        }
    }
}

fn no_such_entity_slot(slot: &str) -> Outcome {
    failed(
        "commands.loot.replace.entity.noSuchSlot",
        vec![json!({"text": slot})],
    )
}

fn slot_error(slot: &str, error: SpanError) -> Outcome {
    match error {
        SpanError::Missing => no_such_entity_slot(slot),
        SpanError::Unknown(message) => Outcome::Feedback(json!({"text": message, "color": "red"})),
    }
}

enum SpanError {
    Unknown(String),
    Missing,
}

/// Слоты игрока от названного и дальше в той же группе.
///
/// `hotbar.0` продолжается до `hotbar.8`, `weapon.mainhand` — от выбранной
/// ячейки хотбара. Броня идёт как в инвентаре игрока: ступни, ноги, грудь, голова.
fn player_span(selected: usize, token: &str) -> Result<Vec<usize>, SpanError> {
    let slot = token.strip_prefix("minecraft:").unwrap_or(token);
    let selected = selected.min(8);
    match slot {
        "weapon" | "weapon.mainhand" => Ok(((36 + selected)..45).collect()),
        "weapon.offhand" => Ok(vec![OFFHAND]),
        "armor.feet" => Ok(vec![8, 7, 6, 5]),
        "armor.legs" => Ok(vec![7, 6, 5]),
        "armor.chest" => Ok(vec![6, 5]),
        "armor.head" => Ok(vec![5]),
        _ => numbered_span(slot),
    }
}

fn numbered_span(slot: &str) -> Result<Vec<usize>, SpanError> {
    let unknown = || SpanError::Unknown(format!("unknown slot \"{slot}\""));
    let Some((name, index)) = slot.split_once('.') else {
        return Err(unknown());
    };
    let Ok(index) = index.parse::<usize>() else {
        return Err(unknown());
    };
    match name {
        "hotbar" if index < 9 => Ok(((36 + index)..45).collect()),
        "inventory" if index < 27 => Ok(((9 + index)..36).collect()),
        "container" if index <= 40 => Ok((index..=40).map(container_window).collect()),
        "hotbar" | "inventory" | "container" => Err(SpanError::Missing),
        _ => Err(unknown()),
    }
}

/// Окно `container.N`, то же соответствие, что у `/item replace`.
fn container_window(index: usize) -> usize {
    match index {
        0..=8 => 36 + index,
        9..=35 => index,
        36..=39 => 39 - index,
        40 => OFFHAND,
        _ => 36,
    }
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
    let Some(slot_token) = input.word() else {
        return usage(USAGE);
    };
    let Ok(slot) = slot_token.parse::<usize>() else {
        return Outcome::Feedback(json!({
            "text": format!("slot must be a number from 0, got \"{slot_token}\""),
            "color": "red",
        }));
    };
    let count = match input.peek_word() {
        Some(word) if word.parse::<usize>().is_ok() => {
            input.word();
            word.parse::<usize>().ok()
        }
        _ => None,
    };
    let rolled = match container_source(ctx, source, input, USAGE) {
        Ok(list) => list,
        Err(outcome) => return outcome,
    };
    let mut rolled = rolled;
    let Some(mut slots) = ctx.plan.container_slots(pos) else {
        return failed(
            "commands.loot.replace.block.notAContainer",
            vec![json!(pos[0]), json!(pos[1]), json!(pos[2])],
        );
    };
    if slot >= slots.len() {
        return failed("commands.loot.replace.block.noSuchSlot", vec![json!(slot)]);
    }
    if rolled.is_empty() {
        return failed("commands.loot.failed", Vec::new());
    }
    let limit = count.unwrap_or(1);
    let mut written = 0;
    for stack in rolled.drain(..).take(limit) {
        let index = slot + written;
        if index >= slots.len() {
            break;
        }
        slots[index] = Some(stack);
        written += 1;
    }
    if written == 0 {
        return failed("commands.loot.failed", Vec::new());
    }
    ctx.plan.set_container_slots(pos, &slots);
    Outcome::Feedback(translate(
        "commands.loot.replace.success",
        vec![json!(written), json!(pos[0]), json!(pos[1]), json!(pos[2])],
    ))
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
        Ok(rolled) => rolled.stacks,
        Err(outcome) => return outcome,
    };
    if rolled.is_empty() {
        return failed("commands.loot.failed", Vec::new());
    }
    let mut items = 0i32;
    for target in &targets {
        for stack in &rolled {
            if ctx.plan.give_item(
                target.uuid,
                stack.item,
                stack.count,
                stack.extra,
                stack.damage,
            ) {
                items += 1;
            }
        }
    }
    if targets.len() == 1 {
        Outcome::Feedback(translate(
            "commands.loot.give.single",
            vec![json!(items), json!({"text": targets[0].name})],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.loot.give.multiple",
            vec![json!(items), json!(targets.len() as i32)],
        ))
    }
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
    let Some(coords) = args::coords3(x, y, z) else {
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
    if rolled.stacks.is_empty() {
        return failed("commands.loot.failed", Vec::new());
    }
    for stack in rolled.stacks {
        ctx.plan.drop_in_world(at, stack);
    }
    Outcome::Feedback(translate(
        "commands.loot.spawn",
        vec![
            json!({"text": rolled.label}),
            json!({"text": format!(
                "{} {} {}",
                at[0].floor() as i32,
                at[1].floor() as i32,
                at[2].floor() as i32
            )}),
        ],
    ))
}

/// Стопки одного ролла и подпись для сообщения (`commands.loot.spawn`).
struct Rolled {
    stacks: Vec<Stack>,
    label: String,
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
            label: "minecraft:player".into(),
        });
    }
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
        return Ok(Rolled {
            stacks: Vec::new(),
            label: table,
        });
    }
    let origin = target.pos.map(|v| v.floor() as i32);
    roll(
        ctx,
        source,
        &table,
        "",
        ToolPick::Main,
        true,
        bits,
        origin,
        true,
        None,
    )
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
        return Ok(Rolled {
            stacks: Vec::new(),
            label: table,
        });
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
    let label = table.to_owned();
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
    };
    if block == "minecraft:decorated_pot" && prop("cracked").as_deref() == Some("true") {
        let nbt = dress.and_then(|(pos, _)| ctx.plan.block_entity(pos).map(|be| be.nbt));
        return Ok(Rolled {
            stacks: ctx.plan.pot_sherd_drops(nbt.as_ref()),
            label,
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
    Ok(Rolled { stacks, label })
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
        .filter_map(|drop| {
            let id = ctx.plan.item_id_named(&drop.name)?;
            let map = ctx.plan.loot_extra(&drop, Some(origin))?;
            let mut stack = Stack::new(id, drop.count.min(ctx.plan.stack_limit(id)));
            stack.extra = combine_extra(drop.extra, map);
            stack.damage = drop.damage;
            Some(stack)
        })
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

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), json!("red"));
    }
    Outcome::Feedback(value)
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
                    loot_table(),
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
                    loot_table(),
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
        slot_children(1, 99),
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
