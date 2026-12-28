//! `/item replace|fill|override|modify <block|entity> …`.
//!
//! Слот игрока берётся из зеркала сессии, новая вещь уходит тем же
//! `Control::Slot`, что и `/give`. `replace` копирует стопки по порядку и
//! останавливается, когда источник кончился. `fill` повторяет их, пока не
//! заполнит цель. `override` копирует и очищает хвост. `modify` применяет
//! функцию лута к предмету, который уже лежит в слоте. У моба слоты — его
//! снаряжение (`weapon.*`, `armor.*`).

use super::Context;
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::item::parse_item;
use crate::live::Control;
use crate::survival::OFFHAND;
use chunkwake_protocol::inventory::{Slot, Stack};
use serde_json::{Value, json};
use uuid::Uuid;

const ENTITY_USAGE: &str =
    "/item replace entity <targets> <slots> with <item> [count] | from <block|entity> <slots>";
const BLOCK_USAGE: &str =
    "/item replace block <pos> <slots> with <item> [count] | from <block|entity> <slots>";
const FROM_USAGE: &str =
    "/item <replace|fill|override> <target> <slots> from <block <pos>|entity <targets>> <slots>";
const MODIFY_USAGE: &str = "/item modify <block <pos>|entity <targets>> <slots> <modifier>";

/// Как разложить стопки источника по слотам цели.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spread {
    /// Хвост цели не трогать.
    Replace,
    /// Повторять источник, пока цель не кончится.
    Fill,
    /// Хвост цели очистить.
    Override,
}

/// `minecraft:air` очищает слот, а не кладёт в него предмет.
fn filled(stack: Stack) -> Option<Stack> {
    (stack.item != 0 && stack.count > 0).then_some(stack)
}

/// Номера слотов по имени (`SlotRanges.SLOTS`); `None` — имени в ваниле нет.
pub(super) fn slot_ids(name: &str) -> Option<Vec<i32>> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let one = |id| Some(vec![id]);
    match name {
        "contents" => return one(0),
        "weapon" | "weapon.mainhand" => return one(98),
        "weapon.offhand" => return one(99),
        "weapon.*" => return Some(vec![98, 99]),
        "armor.feet" => return one(100),
        "armor.legs" => return one(101),
        "armor.chest" => return one(102),
        "armor.head" => return one(103),
        "armor.body" => return one(105),
        "armor.*" => return Some(vec![103, 102, 101, 100, 105]),
        "saddle" => return one(106),
        "horse.chest" | "player.cursor" => return one(499),
        _ => {}
    }
    let (group, index) = name.rsplit_once('.')?;
    let (first, size) = match group {
        "container" => (0, 54),
        "hotbar" => (0, 9),
        "inventory" => (9, 27),
        "enderchest" => (200, 27),
        "mob.inventory" => (300, 8),
        "horse" => (500, 15),
        "player.crafting" => (500, 4),
        _ => return None,
    };
    if index == "*" {
        return Some((first..first + size).collect());
    }
    let index = index
        .parse::<i32>()
        .ok()
        .filter(|i| (0..size).contains(i))?;
    one(first + index)
}

/// Слот окна игрока по номеру ванили. `None` — такого слота у игрока нет или
/// сервер его через окно не пишет (эндер-сундук, курсор, сетка крафта).
pub(super) fn player_window(selected: usize, id: i32) -> Option<usize> {
    match id {
        0..=35 => Some(container_slot(id as usize)),
        98 => Some(36 + selected.min(8)),
        99 => Some(OFFHAND),
        // Ступни, ноги, грудь, голова.
        100..=103 => Some(108 - id as usize),
        _ => None,
    }
}

/// Слоты окна игрока для имени. `None` — имени в ваниле нет; пустой список —
/// имя есть, но у игрока такого слота нет.
fn window_slots(selected: usize, slot: &str) -> Option<Vec<usize>> {
    Some(
        slot_ids(slot)?
            .into_iter()
            .filter_map(|id| player_window(selected, id))
            .collect(),
    )
}

/// Есть ли такое имя слота у ванили (голое или `{slots:…}`).
pub(super) fn known_slots(token: &str) -> bool {
    slot_name(token).is_ok_and(|name| slot_ids(&name).is_some())
}

/// Стопки блока в слотах `token` (`BlockItemAccessor.getSlots`).
pub(super) fn block_stacks(
    plan: &crate::play::PlayPlan,
    pos: [i32; 3],
    token: &str,
) -> Result<Vec<Slot>, Outcome> {
    let Some(all) = plan.container_slots(pos) else {
        return Err(not_container("commands.item.source.not_a_container", pos));
    };
    let name = slot_name(token).unwrap_or_default();
    if name.trim_start_matches("minecraft:") == "contents" {
        return Ok(all);
    }
    let ids = slot_ids(&name).unwrap_or_default();
    Ok(ids
        .into_iter()
        .filter_map(|id| all.get(usize::try_from(id).ok()?).copied())
        .collect())
}

/// Стопки сущности в слотах `token`. Слот, которого у неё нет, не считается.
pub(super) fn entity_stacks(
    ctx: &Context<'_>,
    target: &super::selector::Target,
    token: &str,
) -> Vec<Slot> {
    let _there = ctx.plan.enter(target);
    let name = slot_name(token).unwrap_or_default();
    let name = name.trim_start_matches("minecraft:");
    if target.game_mode.is_some() && !name.starts_with("enderchest.") {
        let windows = match name.strip_prefix("player.crafting.") {
            Some("*") => Some(vec![1, 2, 3, 4]),
            Some(index) => index.parse::<usize>().ok().map(|index| vec![index + 1]),
            None => player_range(selected_slot(ctx, target.uuid), name),
        };
        return player_stacks(ctx, target.uuid, &windows.unwrap_or_default());
    }
    if let Some(slots) = mob_slots(name) {
        return ctx
            .plan
            .mob_worn(target.entity_id, &slots)
            .unwrap_or_default();
    }
    // Остальное хранится списками NBT: `Slot` — номер от начала группы.
    let nbt = ctx.plan.entity_nbt(target);
    let read = |item: &chunkwake_world::nbt::Tag| {
        crate::stack_nbt::from_nbt(item.as_compound()?, |name| {
            ctx.plan.survival.item_ids.get(name).copied()
        })
    };
    let (group, index) = name.rsplit_once('.').unwrap_or((name, "0"));
    let (key, size) = match group {
        "contents" => return nbt.get("Item").map(read).into_iter().collect(),
        "container" if target.name.ends_with("hopper_minecart") => ("Items", 5),
        "container" => ("Items", 27),
        "enderchest" => ("EnderItems", 27),
        "horse" => ("Items", 15),
        "mob.inventory" => ("Inventory", 8),
        _ => return Vec::new(),
    };
    let Some(items) = nbt.get(key).and_then(chunkwake_world::nbt::Tag::as_list) else {
        return Vec::new();
    };
    let wanted = match index.parse::<usize>() {
        Ok(index) => index..index + 1,
        Err(_) => 0..size,
    };
    wanted
        .map(|slot| {
            items
                .iter()
                .enumerate()
                .find(|(order, item)| {
                    let own = item.as_compound().and_then(|item| item.get("Slot"));
                    let own = own.and_then(crate::snbt::number);
                    own.map_or(*order, |own| own as usize) == slot
                })
                .and_then(|(_, item)| read(item))
        })
        .collect()
}

pub(super) fn unknown_slot(slot: &str) -> Outcome {
    failed("slot.unknown", vec![json!({"text": slot})])
}

/// Номера сразу за `mobs::EQUIPMENT_SLOTS`; у клиента такие же.
pub(crate) const BODY: usize = 6;
pub(crate) const SADDLE: usize = 7;

/// Слоты снаряжения моба (`Mob.getSlot` → `EquipmentSlot`) в порядке
/// `mobs::EQUIPMENT_SLOTS`, за ними тело и седло; `None` — у моба такого нет.
pub(super) fn mob_slots(slot: &str) -> Option<Vec<usize>> {
    Some(match slot {
        "weapon" | "weapon.mainhand" => vec![0],
        "weapon.offhand" => vec![1],
        "weapon.*" => vec![0, 1],
        "armor.feet" => vec![2],
        "armor.legs" => vec![3],
        "armor.chest" => vec![4],
        "armor.head" => vec![5],
        "armor.body" => vec![BODY],
        "armor.*" => vec![5, 4, 3, 2, BODY],
        "saddle" => vec![SADDLE],
        _ => return None,
    })
}

/// Раскладывает стопки по снаряжению моба; число изменённых слотов.
fn dress_mob(
    ctx: &Context<'_>,
    id: i32,
    slot: &str,
    sources: &[Slot],
    spread: Spread,
) -> Option<i32> {
    let writes = paired(&mob_slots(slot)?, sources, spread);
    let mut changed = 0;
    for (index, stack) in writes {
        changed += i32::from(ctx.plan.dress_mob(id, index, stack.and_then(filled)));
    }
    (changed > 0).then_some(changed)
}

/// Слот `container.N` (`Player.getSlot`): хотбар и основной; броня и рука — под своими именами.
fn container_slot(index: usize) -> usize {
    match index {
        0..=8 => 36 + index,
        9..=35 => index,
        _ => index,
    }
}

/// `/item …`
pub(super) fn item(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let path: Vec<&str> = call.path.iter().map(String::as_str).collect();
    if path.first().copied() == Some("modify") {
        return modify(ctx, call);
    }
    let spread = match path.first().copied() {
        Some("fill") => Spread::Fill,
        Some("override") => Spread::Override,
        Some("replace") => Spread::Replace,
        _ => return usage(ENTITY_USAGE),
    };
    match path.get(1).copied() {
        Some("entity") => replace(ctx, call, spread),
        Some("block") => replace_block(ctx, call, spread),
        _ => usage(ENTITY_USAGE),
    }
}

fn replace(ctx: &Context<'_>, call: &Call<'_>, spread: Spread) -> Outcome {
    let mut input = call.t();
    let Some(targets_token) = input.word() else {
        return usage(ENTITY_USAGE);
    };
    let targets = match ctx.select(call.source, targets_token, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(slot_token) = input.balanced() else {
        return usage(ENTITY_USAGE);
    };
    let Some(mode) = input.word() else {
        return usage(ENTITY_USAGE);
    };
    match mode {
        "with" => {}
        "from" => {
            return replace_entity_from(ctx, call, &targets, slot_token, &mut input, spread);
        }
        _ => {
            return Outcome::Feedback(json!({
                "text": format!(
                    "item replace entity ... {mode} is not supported yet; this server supports \"with <item> [count]\" and \"from <block|entity> <slots>\""
                ),
                "color": "red",
            }));
        }
    }
    let Some(stack_token) = input.balanced() else {
        return usage("/item replace entity <targets> <slots> with <item> [count]");
    };
    let Some(parsed) = parse_item(stack_token, &ctx.plan.survival.item_ids) else {
        return failed(
            "argument.item.id.invalid",
            vec![json!({"text": stack_token})],
        );
    };
    let count = match input.word() {
        Some(token) => match token.parse::<i32>() {
            Ok(count) if (1..=99).contains(&count) => count,
            _ => {
                let e = super::args::int_error(token, 1, 99);
                return failed(e.key, e.with);
            }
        },
        None => 1,
    };
    let extra = parsed.extra_for_potion(|p| ctx.plan.with_potion(parsed.extra, p));
    let stack = Stack {
        item: parsed.id,
        count,
        damage: parsed.damage.unwrap_or(0),
        extra,
    };
    let shown = ctx.plan.item_shown(stack);
    if spread != Spread::Replace {
        return spread_with_entity(ctx, &targets, slot_token, stack, shown, spread);
    }
    let mut changed_targets = 0i32;
    let mut changed_slots = 0i32;
    let mut last_error = None;
    for target in &targets {
        let _there = ctx.plan.enter(target);
        if target.game_mode.is_none() {
            if let Some(n) = dress_mob(ctx, target.entity_id, slot_token, &[Some(stack)], spread) {
                changed_slots += n;
                changed_targets += 1;
                continue;
            }
            last_error = Some(failed(
                "commands.item.target.no_such_slot",
                vec![json!({"text": slot_token})],
            ));
            continue;
        }
        // Окно игрока: голова, грудь, ноги, ступни и вторая рука.
        const WORN: [usize; 5] = [5, 6, 7, 8, 45];
        let (selected, worn) = {
            let live = ctx.plan.live.lock().unwrap();
            let live = live.get(&target.uuid);
            (
                live.map_or(0, |live| live.selected),
                WORN.map(|window| live.and_then(|live| live.slots[window])),
            )
        };
        let slots = match window_slots(selected, slot_token) {
            Some(slots) => slots,
            None => return unknown_slot(slot_token),
        };
        // `LivingEntity.setItemSlot` → `onEquipItem`: звук надетого.
        let mut now = worn;
        for (place, window) in now.iter_mut().zip(WORN) {
            if slots.contains(&window) {
                *place = filled(stack);
            }
        }
        ctx.plan.worn_sounds(target.uuid, &worn, &now);
        for window in &slots {
            ctx.plan
                .push_control(target.uuid, Control::Slot(*window, filled(stack)));
            changed_slots += 1;
        }
        changed_targets += i32::from(!slots.is_empty());
    }
    if changed_targets == 0 {
        return last_error.unwrap_or_else(|| {
            failed(
                "commands.item.target.failed.known_item",
                vec![shown.clone()],
            )
        });
    }
    if targets.len() == 1 {
        Outcome::Feedback(translate(
            "commands.item.entity.replace.success.single.known_item",
            vec![json!(changed_slots), targets[0].shown(), shown],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.item.entity.replace.success.multiple.known_item",
            vec![json!(changed_targets), shown],
        ))
    }
}

/// `/item replace block <pos> container.N with <item> [count]`.
fn replace_block(ctx: &Context<'_>, call: &Call<'_>, spread: Spread) -> Outcome {
    let mut input = call.t();
    let pos = match read_block_pos(ctx, call, &mut input, BLOCK_USAGE) {
        Ok(pos) => pos,
        Err(outcome) => return outcome,
    };
    let Some(slot_token) = input.balanced() else {
        return usage(BLOCK_USAGE);
    };
    let Some(mode) = input.word() else {
        return usage(BLOCK_USAGE);
    };
    match mode {
        "from" => return replace_block_from(ctx, call, pos, slot_token, &mut input, spread),
        "with" if spread != Spread::Replace => {
            return spread_with_block(ctx, pos, slot_token, &mut input, spread);
        }
        "with" => {}
        _ => {
            return red(format!(
                "item replace block ... {mode} is not supported yet; use \"with <item> [count]\" or \"from <block|entity> <slots>\""
            ));
        }
    }
    let Some((name, index)) = slot_token.split_once('.') else {
        return red(format!("unknown slot \"{slot_token}\": use container.N"));
    };
    let Some(index) = index.parse::<usize>().ok().filter(|_| name == "container") else {
        return red(format!("unknown slot \"{slot_token}\": use container.N"));
    };
    let Some(stack_token) = input.balanced() else {
        return usage(BLOCK_USAGE);
    };
    let Some(parsed) = parse_item(stack_token, &ctx.plan.survival.item_ids) else {
        return failed(
            "argument.item.id.invalid",
            vec![json!({"text": stack_token})],
        );
    };
    let count = match input.word() {
        Some(token) => match token.parse::<i32>() {
            Ok(count) if (1..=99).contains(&count) => count,
            _ => {
                let e = super::args::int_error(token, 1, 99);
                return failed(e.key, e.with);
            }
        },
        None => 1,
    };
    let extra = parsed.extra_for_potion(|p| ctx.plan.with_potion(parsed.extra, p));
    let stack = Stack {
        item: parsed.id,
        count,
        damage: parsed.damage.unwrap_or(0),
        extra,
    };
    let Some(mut slots) = ctx.plan.container_slots(pos) else {
        return failed(
            "commands.item.target.not_a_container",
            vec![json!(pos[0]), json!(pos[1]), json!(pos[2])],
        );
    };
    if index >= slots.len() {
        return failed(
            "commands.item.target.no_such_slot",
            vec![json!({"text": slot_token})],
        );
    }
    slots[index] = filled(stack);
    ctx.plan.set_container_slots(pos, &slots);
    let shown = ctx.plan.item_shown(stack);
    Outcome::Feedback(translate(
        "commands.item.block.set.success",
        vec![json!(pos[0]), json!(pos[1]), json!(pos[2]), shown],
    ))
}

/// `from` берёт снимок источника до записи.
///
/// `replace` останавливается, когда стопки кончились. `fill` повторяет их.
/// `override` дописывает пустые стопки до конца цели.
fn replace_entity_from(
    ctx: &Context<'_>,
    call: &Call<'_>,
    targets: &[super::selector::Target],
    slot_token: &str,
    input: &mut super::args::Input<'_>,
    spread: Spread,
) -> Outcome {
    let sources = match source_stacks(ctx, call, input) {
        Ok(sources) => sources,
        Err(outcome) => return outcome,
    };
    if sources.is_empty() {
        return no_slot("commands.item.source.no_such_slot", slot_token);
    }
    let mut changed_targets = 0i32;
    let mut changed_slots = 0i32;
    let mut last_error = None;
    for target in targets {
        let _there = ctx.plan.enter(target);
        if target.game_mode.is_none() {
            if let Some(n) = dress_mob(ctx, target.entity_id, slot_token, &sources, spread) {
                changed_slots += n;
                changed_targets += 1;
                continue;
            }
            last_error = Some(no_slot("commands.item.target.no_such_slot", slot_token));
            continue;
        }
        let windows = match player_range(selected_slot(ctx, target.uuid), slot_token) {
            Some(windows) => windows,
            None => return unknown_slot(slot_token),
        };
        let writes = paired(&windows, &sources, spread);
        if writes.is_empty() {
            last_error = Some(no_slot("commands.item.target.no_such_slot", slot_token));
            continue;
        }
        for (window, stack) in writes {
            ctx.plan
                .push_control(target.uuid, Control::Slot(window, stack));
            changed_slots += 1;
        }
        changed_targets += 1;
    }
    if changed_targets == 0 {
        return last_error
            .unwrap_or_else(|| no_slot("commands.item.target.no_such_slot", slot_token));
    }
    if targets.len() == 1 {
        Outcome::Feedback(translate(
            "commands.item.entity.replace.success.single",
            vec![json!(changed_slots), targets[0].shown()],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.item.entity.replace.success.multiple",
            vec![json!(changed_targets)],
        ))
    }
}

fn replace_block_from(
    ctx: &Context<'_>,
    call: &Call<'_>,
    pos: [i32; 3],
    slot_token: &str,
    input: &mut super::args::Input<'_>,
    spread: Spread,
) -> Outcome {
    let sources = match source_stacks(ctx, call, input) {
        Ok(sources) => sources,
        Err(outcome) => return outcome,
    };
    if sources.is_empty() {
        return no_slot("commands.item.source.no_such_slot", slot_token);
    }
    let Some(mut slots) = ctx.plan.container_slots(pos) else {
        return not_container("commands.item.target.not_a_container", pos);
    };
    let indexes = match block_range(slots.len(), slot_token) {
        Ok(indexes) => indexes,
        Err(RangeError::Missing) => {
            return no_slot("commands.item.target.no_such_slot", slot_token);
        }
        Err(RangeError::Text(message)) => return red(message),
    };
    let writes = paired(&indexes, &sources, spread);
    if writes.is_empty() {
        return no_slot("commands.item.target.no_such_slot", slot_token);
    }
    let count = writes.len() as i32;
    for (index, stack) in writes {
        slots[index] = stack;
    }
    ctx.plan.set_container_slots(pos, &slots);
    Outcome::Feedback(translate(
        "commands.item.block.replace.success",
        vec![json!(count), json!(pos[0]), json!(pos[1]), json!(pos[2])],
    ))
}

/// Одна стопка `with` на всю цель: `fill` повторяет её, `override` очищает хвост.
fn spread_with_entity(
    ctx: &Context<'_>,
    targets: &[super::selector::Target],
    slot_token: &str,
    stack: Stack,
    shown: Value,
    spread: Spread,
) -> Outcome {
    let sources = [Some(stack)];
    let mut changed_targets = 0i32;
    let mut changed_slots = 0i32;
    let mut last_error = None;
    for target in targets {
        let _there = ctx.plan.enter(target);
        if target.game_mode.is_none() {
            if let Some(n) = dress_mob(ctx, target.entity_id, slot_token, &sources, spread) {
                changed_slots += n;
                changed_targets += 1;
                continue;
            }
            last_error = Some(no_slot("commands.item.target.no_such_slot", slot_token));
            continue;
        }
        let windows = match player_range(selected_slot(ctx, target.uuid), slot_token) {
            Some(windows) => windows,
            None => return unknown_slot(slot_token),
        };
        let writes = paired(&windows, &sources, spread);
        if writes.is_empty() {
            last_error = Some(no_slot("commands.item.target.no_such_slot", slot_token));
            continue;
        }
        for (window, item) in writes {
            ctx.plan
                .push_control(target.uuid, Control::Slot(window, item));
            changed_slots += 1;
        }
        changed_targets += 1;
    }
    if changed_targets == 0 {
        return last_error.unwrap_or_else(|| {
            failed(
                "commands.item.target.failed.known_item",
                vec![shown.clone()],
            )
        });
    }
    if targets.len() == 1 {
        Outcome::Feedback(translate(
            "commands.item.entity.replace.success.single.known_item",
            vec![json!(changed_slots), targets[0].shown(), shown],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.item.entity.replace.success.multiple.known_item",
            vec![json!(changed_targets), shown],
        ))
    }
}

fn spread_with_block(
    ctx: &Context<'_>,
    pos: [i32; 3],
    slot_token: &str,
    input: &mut super::args::Input<'_>,
    spread: Spread,
) -> Outcome {
    let (stack, shown) = match read_stack(ctx, input) {
        Ok(parsed) => parsed,
        Err(outcome) => return outcome,
    };
    let Some(mut slots) = ctx.plan.container_slots(pos) else {
        return not_container("commands.item.target.not_a_container", pos);
    };
    let indexes = match block_range(slots.len(), slot_token) {
        Ok(indexes) => indexes,
        Err(RangeError::Missing) => {
            return no_slot("commands.item.target.no_such_slot", slot_token);
        }
        Err(RangeError::Text(message)) => return red(message),
    };
    let sources = [Some(stack)];
    let writes = paired(&indexes, &sources, spread);
    if writes.is_empty() {
        return no_slot("commands.item.target.no_such_slot", slot_token);
    }
    for (index, item) in &writes {
        slots[*index] = *item;
    }
    ctx.plan.set_container_slots(pos, &slots);
    Outcome::Feedback(translate(
        "commands.item.block.replace.success.known_item",
        vec![
            json!(writes.len() as i32),
            json!(pos[0]),
            json!(pos[1]),
            json!(pos[2]),
            shown,
        ],
    ))
}

fn read_stack(
    ctx: &Context<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<(Stack, Value), Outcome> {
    let Some(stack_token) = input.balanced() else {
        return Err(usage(BLOCK_USAGE));
    };
    let Some(parsed) = parse_item(stack_token, &ctx.plan.survival.item_ids) else {
        return Err(failed(
            "argument.item.id.invalid",
            vec![json!({"text": stack_token})],
        ));
    };
    let count = match input.word() {
        Some(token) => match token.parse::<i32>() {
            Ok(count) if (1..=99).contains(&count) => count,
            _ => {
                let e = super::args::int_error(token, 1, 99);
                return Err(failed(e.key, e.with));
            }
        },
        None => 1,
    };
    let extra = parsed.extra_for_potion(|potion| ctx.plan.with_potion(parsed.extra, potion));
    let stack = Stack {
        item: parsed.id,
        count,
        damage: parsed.damage.unwrap_or(0),
        extra,
    };
    let shown = ctx.plan.item_shown(stack);
    Ok((stack, shown))
}

/// Стопки, которые реально пишутся: индекс слота и новое содержимое.
fn paired(dest: &[usize], sources: &[Slot], spread: Spread) -> Vec<(usize, Slot)> {
    let count = match spread {
        Spread::Replace => dest.len().min(sources.len()),
        Spread::Fill | Spread::Override => dest.len(),
    };
    (0..count)
        .map(|index| {
            let stack = match spread {
                Spread::Fill => sources[index % sources.len()],
                Spread::Replace | Spread::Override => sources.get(index).copied().unwrap_or(None),
            };
            (dest[index], stack)
        })
        .collect()
}

fn source_stacks(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<Vec<Slot>, Outcome> {
    match input.word() {
        Some("block") => source_block(ctx, call, input),
        Some("entity") => source_entity(ctx, call, input),
        _ => Err(usage(FROM_USAGE)),
    }
}

/// Снимок до любой записи: тот же сундук или слот читается в прежнем виде.
fn source_block(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<Vec<Slot>, Outcome> {
    let pos = read_block_pos(ctx, call, input, FROM_USAGE)?;
    let Some(slot_token) = input.balanced() else {
        return Err(usage(FROM_USAGE));
    };
    let Some(slots) = ctx.plan.container_slots(pos) else {
        return Err(not_container("commands.item.source.not_a_container", pos));
    };
    let indexes = match block_range(slots.len(), slot_token) {
        Ok(indexes) => indexes,
        Err(RangeError::Missing) => {
            return Err(no_slot("commands.item.source.no_such_slot", slot_token));
        }
        Err(RangeError::Text(message)) => return Err(red(message)),
    };
    apply_source_modifier(
        ctx,
        call,
        input,
        indexes.into_iter().map(|index| slots[index]).collect(),
    )
}

fn source_entity(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Result<Vec<Slot>, Outcome> {
    let Some(token) = input.balanced() else {
        return Err(usage(FROM_USAGE));
    };
    let list = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    let Some(slot_token) = input.balanced() else {
        return Err(usage(FROM_USAGE));
    };
    if list.is_empty() {
        return Err(no_slot("commands.item.source.no_such_slot", slot_token));
    }
    let mut out = Vec::new();
    for target in &list {
        let _there = ctx.plan.enter(target);
        if target.game_mode.is_none() {
            let worn =
                mob_slots(slot_token).and_then(|slots| ctx.plan.mob_worn(target.entity_id, &slots));
            let Some(worn) = worn else {
                return Err(no_slot("commands.item.source.no_such_slot", slot_token));
            };
            out.extend(worn);
            continue;
        }
        let indexes = match player_range(selected_slot(ctx, target.uuid), slot_token) {
            Some(indexes) => indexes,
            None => return Err(unknown_slot(slot_token)),
        };
        out.extend(player_stacks(ctx, target.uuid, &indexes));
    }
    let out = apply_source_modifier(ctx, call, input, out)?;
    if out.is_empty() {
        return Err(no_slot("commands.item.source.no_such_slot", slot_token));
    }
    Ok(out)
}

/// Необязательный модификатор на копиях источника. Источник сам не пишется.
///
/// Одна сцена на команду: случайные функции идут подряд по стопкам.
/// Ошибка отменяет команду до записи в цель.
fn apply_source_modifier(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
    stacks: Vec<Slot>,
) -> Result<Vec<Slot>, Outcome> {
    if input.is_empty() {
        return Ok(stacks);
    }
    let Some(prepared) = read_modifier(ctx, input) else {
        return Err(usage(FROM_USAGE));
    };
    let modifier = match prepared {
        Ok(modifier) => modifier,
        Err(error) => return Err(modifier_error(error)),
    };
    let mut scene = super::loot_eval::Scene::command(ctx, call.source);
    let mut out = Vec::with_capacity(stacks.len());
    for slot in stacks {
        match super::item_modifier::apply(
            slot,
            &modifier,
            &ctx.plan.survival.item_ids,
            &|id| ctx.plan.item_name_of(id).to_owned(),
            &super::item_modifier::roots(ctx.plan),
            &mut scene,
        ) {
            Ok(next) => out.push(next),
            Err(error) => return Err(modifier_error(error)),
        }
    }
    Ok(out)
}

fn read_block_pos(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
    usage_text: &str,
) -> Result<[i32; 3], Outcome> {
    let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
        return Err(usage(usage_text));
    };
    let Some(coords) = super::args::coords3(x, y, z) else {
        let e = super::args::pos_error(&[x, y, z], 3, true);
        return Err(failed(e.key, e.with));
    };
    Ok(super::args::block_pos(
        coords,
        call.position(ctx),
        ctx.basis(call.source),
    ))
}

enum RangeError {
    Text(String),
    Missing,
}

/// Имя диапазона: голое `hotbar.0` или `{slots:"hotbar.0"}`.
fn slot_name(token: &str) -> Result<String, String> {
    if !token.starts_with('{') {
        return Ok(token.to_owned());
    }
    let unknown = || format!("unknown slot \"{token}\"");
    let Some(tag) = super::snbt::parse_value(token) else {
        return Err(unknown());
    };
    let Some(slots) = tag
        .as_compound()
        .and_then(|compound| compound.get("slots"))
        .and_then(|value| value.as_str())
    else {
        return Err(unknown());
    };
    Ok(slots.to_owned())
}

fn player_range(selected: usize, token: &str) -> Option<Vec<usize>> {
    let name = slot_name(token).ok()?;
    match name.strip_prefix("minecraft:").unwrap_or(&name) {
        "contents" => Some(
            (9..36)
                .chain(36..45)
                .chain(5..9)
                .chain(std::iter::once(OFFHAND))
                .collect(),
        ),
        other => window_slots(selected, other),
    }
}

fn block_range(len: usize, token: &str) -> Result<Vec<usize>, RangeError> {
    let name = slot_name(token).map_err(RangeError::Text)?;
    let bare = name.strip_prefix("minecraft:").unwrap_or(&name);
    if bare == "contents" || bare == "container.*" {
        return Ok((0..len).collect());
    }
    let Some((kind, index)) = bare.split_once('.') else {
        return Err(RangeError::Text(format!(
            "unknown slot \"{bare}\": use container.N"
        )));
    };
    if kind != "container" {
        return Err(RangeError::Text(format!(
            "unknown slot \"{bare}\": use container.N"
        )));
    }
    if index == "*" {
        return Ok((0..len).collect());
    }
    let Ok(index) = index.parse::<usize>() else {
        return Err(RangeError::Text(format!(
            "unknown slot \"{bare}\": use container.N"
        )));
    };
    if index >= len {
        return Err(RangeError::Missing);
    }
    Ok(vec![index])
}

fn player_stacks(ctx: &Context<'_>, uuid: Uuid, windows: &[usize]) -> Vec<Slot> {
    let live = ctx.plan.live.lock().unwrap();
    let Some(live) = live.get(&uuid) else {
        return vec![None; windows.len()];
    };
    windows
        .iter()
        .map(|window| live.slots.get(*window).copied().unwrap_or(None))
        .collect()
}

fn selected_slot(ctx: &Context<'_>, uuid: Uuid) -> usize {
    ctx.plan
        .live
        .lock()
        .unwrap()
        .get(&uuid)
        .map_or(0, |live| live.selected)
}

fn red(text: String) -> Outcome {
    Outcome::Feedback(json!({"text": text, "color": "red"}))
}

fn no_slot(key: &str, slot: &str) -> Outcome {
    failed(key, vec![json!({"text": slot})])
}

fn not_container(key: &str, pos: [i32; 3]) -> Outcome {
    failed(key, vec![json!(pos[0]), json!(pos[1]), json!(pos[2])])
}

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), json!("red"));
    }
    Outcome::Feedback(value)
}

fn from_node() -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos, ent};
    let source_slots = || {
        Spec::arg_leaf(
            "sourceSlots",
            GAMEMASTERS,
            crate::play::commands::registry::slot_source(),
            item,
        )
        .with_children(vec![Spec::arg_leaf(
            "modifier",
            GAMEMASTERS,
            crate::play::commands::registry::loot_modifier(),
            item,
        )])
    };
    Spec::group(
        "from",
        GAMEMASTERS,
        vec![
            Spec::group(
                "block",
                GAMEMASTERS,
                vec![Spec::arg(
                    "source",
                    GAMEMASTERS,
                    block_pos(),
                    vec![source_slots()],
                )],
            ),
            Spec::group(
                "entity",
                GAMEMASTERS,
                vec![Spec::arg(
                    "source",
                    GAMEMASTERS,
                    ent(false, false),
                    vec![source_slots()],
                )],
            ),
        ],
    )
}

/// `/item modify <block|entity> <slots> <modifier>`.
fn modify(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let target = call.path.get(1).map(String::as_str);
    let mut input = call.t();
    match target {
        Some("entity") => modify_entity(ctx, call, &mut input),
        Some("block") => modify_block(ctx, call, &mut input),
        _ => usage(MODIFY_USAGE),
    }
}

fn modify_entity(
    ctx: &Context<'_>,
    call: &Call<'_>,
    input: &mut super::args::Input<'_>,
) -> Outcome {
    let Some(targets_token) = input.word() else {
        return usage(MODIFY_USAGE);
    };
    let targets = match ctx.select(call.source, targets_token, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(slot_token) = input.balanced() else {
        return usage(MODIFY_USAGE);
    };
    let Some(modifier) = read_modifier(ctx, input) else {
        return usage(MODIFY_USAGE);
    };
    let modifier = match modifier {
        Ok(modifier) => modifier,
        Err(error) => return modifier_error(error),
    };
    let mut planned = Vec::new();
    let mut mob_writes = Vec::new();
    let mut changed_targets = 0i32;
    let mut changed_slots = 0i32;
    let mut last_error = None;
    for target in &targets {
        let _there = ctx.plan.enter(target);
        if target.game_mode.is_none() {
            let slots = mob_slots(slot_token);
            let worn = slots
                .as_ref()
                .and_then(|s| ctx.plan.mob_worn(target.entity_id, s));
            let (Some(slots), Some(worn)) = (slots, worn) else {
                last_error = Some(no_slot("commands.item.target.no_such_slot", slot_token));
                continue;
            };
            let mut changed = 0i32;
            for (index, slot) in slots.into_iter().zip(worn) {
                let next = match apply_modifier(ctx, call.source, slot, &modifier) {
                    Ok(next) => next,
                    Err(error) => return modifier_error(error),
                };
                if next != slot {
                    changed += 1;
                    mob_writes.push((target.away, target.entity_id, index, next));
                }
            }
            if changed == 0 {
                last_error = Some(no_slot("commands.item.target.no_changes", slot_token));
                continue;
            }
            changed_slots += changed;
            changed_targets += 1;
            continue;
        }
        let windows = match player_range(selected_slot(ctx, target.uuid), slot_token) {
            Some(windows) => windows,
            None => return unknown_slot(slot_token),
        };
        if windows.is_empty() {
            last_error = Some(no_slot("commands.item.target.no_such_slot", slot_token));
            continue;
        }
        let current = player_stacks(ctx, target.uuid, &windows);
        let mut writes = Vec::new();
        let mut changed = 0i32;
        for (window, slot) in windows.iter().zip(current) {
            let next = match apply_modifier(ctx, call.source, slot, &modifier) {
                Ok(next) => next,
                Err(error) => return modifier_error(error),
            };
            if next != slot {
                changed += 1;
                writes.push((*window, next));
            }
        }
        if changed == 0 {
            last_error = Some(no_slot("commands.item.target.no_changes", slot_token));
            continue;
        }
        planned.push((target.uuid, writes));
        changed_slots += changed;
        changed_targets += 1;
    }
    if changed_targets == 0 {
        return last_error
            .unwrap_or_else(|| no_slot("commands.item.target.no_changes", slot_token));
    }
    for (away, id, index, stack) in mob_writes {
        let _there = crate::play::enter_dim(away.unwrap_or_else(|| ctx.plan.active_dim()));
        ctx.plan.dress_mob(id, index, stack);
    }
    for (uuid, writes) in planned {
        for (window, slot) in writes {
            ctx.plan.push_control(uuid, Control::Slot(window, slot));
        }
    }
    if targets.len() == 1 {
        Outcome::Feedback(translate(
            "commands.item.entity.modify.success.single",
            vec![json!(changed_slots), targets[0].shown()],
        ))
    } else {
        Outcome::Feedback(translate(
            "commands.item.entity.modify.success.multiple",
            vec![json!(changed_targets)],
        ))
    }
}

fn modify_block(ctx: &Context<'_>, call: &Call<'_>, input: &mut super::args::Input<'_>) -> Outcome {
    let pos = match read_block_pos(ctx, call, input, MODIFY_USAGE) {
        Ok(pos) => pos,
        Err(outcome) => return outcome,
    };
    let Some(slot_token) = input.balanced() else {
        return usage(MODIFY_USAGE);
    };
    let Some(modifier) = read_modifier(ctx, input) else {
        return usage(MODIFY_USAGE);
    };
    let modifier = match modifier {
        Ok(modifier) => modifier,
        Err(error) => return modifier_error(error),
    };
    let Some(mut slots) = ctx.plan.container_slots(pos) else {
        return not_container("commands.item.target.not_a_container", pos);
    };
    let indexes = match block_range(slots.len(), slot_token) {
        Ok(indexes) => indexes,
        Err(RangeError::Missing) => {
            return no_slot("commands.item.target.no_such_slot", slot_token);
        }
        Err(RangeError::Text(message)) => return red(message),
    };
    let mut changed = 0i32;
    for index in indexes {
        let current = slots[index];
        let next = match apply_modifier(ctx, call.source, current, &modifier) {
            Ok(next) => next,
            Err(error) => return modifier_error(error),
        };
        if next != current {
            slots[index] = next;
            changed += 1;
        }
    }
    if changed == 0 {
        return no_slot("commands.item.target.no_changes", slot_token);
    }
    ctx.plan.set_container_slots(pos, &slots);
    Outcome::Feedback(translate(
        "commands.item.block.modify.success",
        vec![json!(changed), json!(pos[0]), json!(pos[1]), json!(pos[2])],
    ))
}

fn read_modifier(
    ctx: &Context<'_>,
    input: &mut super::args::Input<'_>,
) -> Option<Result<serde_json::Value, super::item_modifier::ModifierError>> {
    let token = input.balanced()?;
    if !input.is_empty() {
        return None;
    }
    Some(super::item_modifier::prepare(
        token,
        &super::item_modifier::roots(ctx.plan),
        &ctx.plan.survival.item_ids,
    ))
}

fn apply_modifier(
    ctx: &Context<'_>,
    source: &super::dispatch::Source,
    slot: Slot,
    modifier: &serde_json::Value,
) -> Result<Slot, super::item_modifier::ModifierError> {
    let mut scene = super::loot_eval::Scene::command(ctx, source);
    super::item_modifier::apply(
        slot,
        modifier,
        &ctx.plan.survival.item_ids,
        &|id| ctx.plan.item_name_of(id).to_owned(),
        &super::item_modifier::roots(ctx.plan),
        &mut scene,
    )
}

fn modifier_error(error: super::item_modifier::ModifierError) -> Outcome {
    use super::item_modifier::ModifierError;
    match error {
        ModifierError::Unknown(id) => failed("item_modifier.unknown", vec![json!({"text": id})]),
        ModifierError::Syntax => failed("argument.nbt.expected.value", Vec::new()),
        ModifierError::Message(text) => red(text),
    }
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::GAMEMASTERS;
    vec![
        Spec::group(
            "item",
            GAMEMASTERS,
            vec![
                Spec::group("fill", GAMEMASTERS, operation()),
                Spec::group("modify", GAMEMASTERS, modify_tree()),
                Spec::group("override", GAMEMASTERS, operation()),
                Spec::group("replace", GAMEMASTERS, operation()),
            ],
        )
        .with_handler(item),
    ]
}

fn modify_tree() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos, ent};
    let slots = || {
        Spec::arg(
            "slots",
            GAMEMASTERS,
            crate::play::commands::registry::slot_source(),
            vec![Spec::arg_leaf(
                "modifier",
                GAMEMASTERS,
                crate::play::commands::registry::loot_modifier(),
                item,
            )],
        )
    };
    vec![
        Spec::group(
            "block",
            GAMEMASTERS,
            vec![Spec::arg("target", GAMEMASTERS, block_pos(), vec![slots()])],
        ),
        Spec::group(
            "entity",
            GAMEMASTERS,
            vec![Spec::arg(
                "target",
                GAMEMASTERS,
                ent(false, false),
                vec![slots()],
            )],
        ),
    ]
}

fn operation() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, block_pos, ent, int, item_stack};
    vec![
        Spec::group(
            "block",
            GAMEMASTERS,
            vec![Spec::arg(
                "target",
                GAMEMASTERS,
                block_pos(),
                vec![Spec::arg(
                    "slots",
                    GAMEMASTERS,
                    crate::play::commands::registry::slot_source(),
                    vec![
                        from_node(),
                        Spec::group(
                            "with",
                            GAMEMASTERS,
                            vec![
                                Spec::arg_leaf("item", GAMEMASTERS, item_stack(), item)
                                    .with_children(vec![Spec::arg_leaf(
                                        "count",
                                        GAMEMASTERS,
                                        int(1, 99),
                                        item,
                                    )]),
                            ],
                        ),
                    ],
                )],
            )],
        ),
        Spec::group(
            "entity",
            GAMEMASTERS,
            vec![Spec::arg(
                "target",
                GAMEMASTERS,
                ent(false, false),
                vec![Spec::arg(
                    "slots",
                    GAMEMASTERS,
                    crate::play::commands::registry::slot_source(),
                    vec![
                        from_node(),
                        Spec::group(
                            "with",
                            GAMEMASTERS,
                            vec![
                                Spec::arg_leaf("item", GAMEMASTERS, item_stack(), item)
                                    .with_children(vec![Spec::arg_leaf(
                                        "count",
                                        GAMEMASTERS,
                                        int(1, 99),
                                        item,
                                    )]),
                            ],
                        ),
                    ],
                )],
            )],
        ),
    ]
}
