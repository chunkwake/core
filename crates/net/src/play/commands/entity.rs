//! Команды над сущностями: `/tp`, `/give`, `/kill`, `/clear`, `/effect`,
//! `/xp`, `/damage`, `/rotate`, `/spawnpoint`, `/defaultgamemode`.

use super::Context;
use super::args;
use super::dispatch::{Call, Outcome, text_component, translate};
use super::selector::Target;
use crate::live::Control;
use serde_json::{Value, json};
use uuid::Uuid;

/// Ошибка «цель не найдена» ванильными ключами.
fn no_targets() -> Outcome {
    Outcome::Feedback(translate("argument.entity.notfound.player", Vec::new()))
}

/// Успех команды с одной целью или несколькими — ванильные ключи различаются.
///
/// Единственная цель называется по имени: последним аргументом, если вызвавший
/// ещё не подставил её сам.
fn success(single: &str, many: &str, targets: &[Target], mut with: Vec<Value>) -> Outcome {
    if let [target] = targets {
        let name = target.shown();
        if !with.contains(&name) {
            with.push(name);
        }
        Outcome::Feedback(translate(single, with))
    } else {
        with.push(Value::from(targets.len()));
        Outcome::Feedback(translate(many, with))
    }
}

/// `/tp` и `/teleport`.
///
/// Первое слово — либо начало координат (`/tp ^ ^5 ^`), либо цель. Раньше
/// координата читалась дважды и первое слово терялось, поэтому `/tp ^ ^5 ^`
/// не добирало трёх чисел. `^` считается от взгляда исполнителя, а без
/// `facing` и углов поворот цели не сбрасывается в ноль.
pub(super) fn teleport(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let words = call.t().tokens();
    let plan = match read_teleport(&words) {
        Ok(plan) => plan,
        Err(text) => return usage(text),
    };
    let (base, look_yaw, look_pitch) = source_pose(ctx, call);
    let targets = match &plan.who {
        None => {
            let Some(uuid) = call.source.uuid else {
                return usage("/tp <location>|<destination>");
            };
            vec![entity_of(ctx, uuid)]
        }
        Some(token) => match ctx.select(call.source, token, true) {
            Ok(list) => list,
            Err(e) => return Outcome::Feedback(e.component()),
        },
    };
    if targets.is_empty() {
        return no_targets();
    }
    match plan.dest {
        Dest::Entity(token) => {
            let Some(dest) = ctx
                .select(call.source, &token, true)
                .ok()
                .and_then(|list| list.into_iter().next())
            else {
                return no_targets();
            };
            let turn = Some((dest.yaw, dest.pitch));
            // `TeleportCommand.teleportToEntity`: в мир цели, а не того, кто
            // написал команду.
            let (moved, _) = crate::play::with_dim(ctx.plan.target_dim(&dest), || {
                move_all(ctx, &targets, dest.pos, turn, 0, None)
            });
            if moved.is_empty() {
                return no_targets();
            }
            success(
                "commands.teleport.success.entity.single",
                "commands.teleport.success.entity.multiple",
                &moved,
                vec![name_of(&moved), dest.shown()],
            )
        }
        Dest::Location {
            coords,
            facing,
            rotation,
        } => {
            let basis = args::Basis::from_rotation(look_yaw, look_pitch);
            let pos = basis.resolve(coords, base);
            let relatives = relatives(&coords, rotation.as_ref());
            let mut look = None;
            let turn = match facing {
                Facing::None => rotation
                    .and_then(|(yaw, pitch)| args::rotation(&yaw, &pitch, (look_yaw, look_pitch))),
                Facing::Pos(at) => {
                    let point = basis.resolve(at, base);
                    look = Some((point, None));
                    Some(look_at(pos, point))
                }
                Facing::Entity { token, eyes } => {
                    let Some(dest) = ctx
                        .select(call.source, &token, true)
                        .ok()
                        .and_then(|list| list.into_iter().next())
                    else {
                        return no_targets();
                    };
                    let mut point = dest.pos;
                    if eyes {
                        point[1] += 1.62;
                    }
                    look = Some((point, Some((dest.entity_id, eyes))));
                    Some(look_at(pos, point))
                }
            };
            let (moved, _) = move_all(ctx, &targets, pos, turn, relatives, look);
            if moved.is_empty() {
                return no_targets();
            }
            success(
                "commands.teleport.success.location.single",
                "commands.teleport.success.location.multiple",
                &moved,
                vec![
                    name_of(&moved),
                    // `TeleportCommand.formatDouble`: `%f`.
                    Value::from(format!("{:.6}", pos[0])),
                    Value::from(format!("{:.6}", pos[1])),
                    Value::from(format!("{:.6}", pos[2])),
                ],
            )
        }
    }
}

/// Куда смотрит и откуда считается `~` и `^`: цепочка `/execute`, иначе игрок.
fn source_pose(ctx: &Context<'_>, call: &Call<'_>) -> ([f64; 3], f32, f32) {
    if let Some(origin) = ctx.execution_origin() {
        return origin;
    }
    call.source
        .uuid
        .and_then(|uuid| ctx.pose(uuid))
        .unwrap_or((ctx.spawn(), 0.0, 0.0))
}

/// Углы взгляда из точки на цель.
fn look_at(from: [f64; 3], to: [f64; 3]) -> (f32, f32) {
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let horizontal = (dx * dx + dz * dz).sqrt();
    let yaw = (-dx).atan2(dz).to_degrees() as f32;
    let pitch = (-dy).atan2(horizontal).to_degrees() as f32;
    (yaw, pitch)
}

/// Разобранный `/tp`.
struct TeleportPlan {
    /// `None` — телепортируем себя.
    who: Option<String>,
    dest: Dest,
}

enum Dest {
    Entity(String),
    Location {
        coords: [args::Coord; 3],
        facing: Facing,
        /// Явный `<yaw> <pitch>`, если нет `facing`.
        rotation: Option<(String, String)>,
    },
}

enum Facing {
    None,
    Pos([args::Coord; 3]),
    Entity { token: String, eyes: bool },
}

/// Разбор строки `/tp` без мира: координаты не теряют первое слово.
fn read_teleport(words: &[&str]) -> Result<TeleportPlan, &'static str> {
    const USAGE: &str = "/tp <location>|<destination> | /tp <targets> <location>|<destination>";
    if words.is_empty() {
        return Err(USAGE);
    }
    if args::is_coord(words[0]) {
        let (coords, facing, rotation) = read_location(words)?;
        return Ok(TeleportPlan {
            who: None,
            dest: Dest::Location {
                coords,
                facing,
                rotation,
            },
        });
    }
    if words.len() == 1 {
        return Ok(TeleportPlan {
            who: None,
            dest: Dest::Entity(words[0].to_owned()),
        });
    }
    if args::is_coord(words[1]) {
        let (coords, facing, rotation) = read_location(&words[1..])?;
        return Ok(TeleportPlan {
            who: Some(words[0].to_owned()),
            dest: Dest::Location {
                coords,
                facing,
                rotation,
            },
        });
    }
    if words.len() != 2 {
        return Err(USAGE);
    }
    Ok(TeleportPlan {
        who: Some(words[0].to_owned()),
        dest: Dest::Entity(words[1].to_owned()),
    })
}

/// Три координаты и необязательные `facing` или углы.
/// Разобранная цель: координаты, поворот и (для `facing entity`) имя.
type LocationArg = ([args::Coord; 3], Facing, Option<(String, String)>);

fn read_location(words: &[&str]) -> Result<LocationArg, &'static str> {
    const USAGE: &str = "/tp <x> <y> <z> [<yaw> <pitch>|facing <pos>|facing entity <target>]";
    if words.len() < 3 {
        return Err(USAGE);
    }
    let Some(coords) = args::vec3(words[0], words[1], words[2]) else {
        return Err(USAGE);
    };
    let local = coords
        .iter()
        .filter(|c| matches!(c, args::Coord::Local(_)))
        .count();
    if local != 0 && local != 3 {
        return Err("/tp: ^ must be used for all three coordinates");
    }
    let tail = &words[3..];
    if tail.is_empty() {
        return Ok((coords, Facing::None, None));
    }
    if tail[0] == "facing" {
        if tail.get(1) == Some(&"entity") {
            let Some(token) = tail.get(2) else {
                return Err(USAGE);
            };
            let eyes = match tail.get(3) {
                None | Some(&"feet") => false,
                Some(&"eyes") => true,
                Some(_) => return Err(USAGE),
            };
            if tail.len() > 4 {
                return Err(USAGE);
            }
            return Ok((
                coords,
                Facing::Entity {
                    token: (*token).to_owned(),
                    eyes,
                },
                None,
            ));
        }
        if tail.len() != 4 {
            return Err(USAGE);
        }
        let Some(at) = args::vec3(tail[1], tail[2], tail[3]) else {
            return Err(USAGE);
        };
        return Ok((coords, Facing::Pos(at), None));
    }
    if tail.len() != 2 {
        return Err(USAGE);
    }
    Ok((
        coords,
        Facing::None,
        Some((tail[0].to_owned(), tail[1].to_owned())),
    ))
}

/// `TeleportCommand.getRelatives`: `~` и `^` клиент прибавляет к своему.
fn relatives(coords: &[args::Coord; 3], rotation: Option<&(String, String)>) -> i32 {
    use chunkwake_protocol::play::relative as r;
    let mut bits = 0;
    for (axis, coord) in coords.iter().enumerate() {
        if !matches!(coord, args::Coord::Abs(_)) {
            bits |= (r::X | r::DELTA_X) << axis;
        }
    }
    let from_look = |token: Option<&String>| token.is_none_or(|t| t.starts_with('~'));
    if from_look(rotation.map(|(yaw, _)| yaw)) {
        bits |= r::Y_ROT;
    }
    if from_look(rotation.map(|(_, pitch)| pitch)) {
        bits |= r::X_ROT;
    }
    bits
}

/// Перемещает цели, возвращает сдвинутые и пропущенные.
fn move_all(
    ctx: &Context<'_>,
    targets: &[Target],
    pos: [f64; 3],
    turn: Option<(f32, f32)>,
    relatives: i32,
    look: Option<crate::live::Look>,
) -> (Vec<Target>, Vec<Uuid>) {
    let mut moved = Vec::new();
    let mut skipped = Vec::new();
    for target in targets {
        // Без `facing` и углов оставляем текущий поворот, а не смотрим на юг.
        let (yaw, pitch) = turn.unwrap_or((target.yaw, target.pitch));
        let done = if target.game_mode.is_some() {
            let shift = crate::live::Shift {
                pos,
                yaw,
                pitch,
                relatives,
                from: None,
                look,
            };
            ctx.plan.shift_player(target, shift)
        } else {
            ctx.plan.teleport_entity_to(target, pos, yaw, pitch)
        };
        if done {
            moved.push(target.clone());
        } else {
            skipped.push(target.uuid);
        }
    }
    (moved, skipped)
}

/// Имя одной цели или «N entities».
fn name_of(targets: &[Target]) -> Value {
    match targets {
        [one] => one.shown(),
        _ => json!({"text": format!("{} entities", targets.len())}),
    }
}

/// Цель по UUID (для `@s` в консоли — ошибка).
fn entity_of(ctx: &Context<'_>, uuid: Uuid) -> Target {
    ctx.plan.command_target(uuid).unwrap_or(Target {
        uuid,
        name: "Server".into(),
        entity_id: -1,
        pos: ctx.spawn(),
        yaw: 0.0,
        pitch: 0.0,
        game_mode: Some(0),
        tags: Vec::new(),
        label: None,
        away: None,
    })
}

/// `/give <targets> <item> [count]`.
pub(super) fn give(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(first) = input.word() else {
        return usage("/give <targets> <item> [count]");
    };
    let targets = match ctx.select(call.source, first, false) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let Some(item) = input.balanced() else {
        return usage("/give <targets> <item> [count]");
    };
    let count = match input.word() {
        Some(token) => match args::int(token, 1, i32::MAX) {
            Some(n) => n,
            None => return usage("/give <targets> <item> [count]"),
        },
        None => 1,
    };
    let Some(parsed) = super::item::parse_item(item, &ctx.survival().item_ids) else {
        return Outcome::Feedback(translate(
            "argument.item.id.invalid",
            vec![Value::String(item.to_owned())],
        ));
    };
    let extra = parsed.extra_for_potion(|p| ctx.plan.with_potion(parsed.extra, p));
    let shown = ctx.plan.item_shown(chunkwake_protocol::inventory::Stack {
        item: parsed.id,
        count: 1,
        damage: parsed.damage.unwrap_or(0),
        extra,
    });
    // Не больше ста стопок за раз.
    let most = ctx.plan.max_stack(parsed.id).saturating_mul(100);
    if count > most {
        return Outcome::Feedback(translate(
            "commands.give.failed.toomanyitems",
            vec![Value::from(most), shown],
        ));
    }
    let mut given = 0;
    for target in &targets {
        if ctx.plan.give_item(
            target.uuid,
            parsed.id,
            count,
            extra,
            parsed.damage.unwrap_or(0),
        ) {
            given += 1;
        }
    }
    if given == 0 {
        return no_targets();
    }
    success(
        "commands.give.success.single",
        "commands.give.success.multiple",
        &targets[..given.min(targets.len())],
        vec![Value::from(count), shown],
    )
}

/// `/kill [targets]`.
pub(super) fn kill(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let token = input.word().unwrap_or("@s");
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let mut killed = 0;
    for target in &targets {
        if ctx.plan.kill_target(target) {
            killed += 1;
        }
    }
    if killed == 0 {
        return no_targets();
    }
    success(
        "commands.kill.success.single",
        "commands.kill.success.multiple",
        &targets[..killed.min(targets.len())],
        Vec::new(),
    )
}

/// `/clear [targets] [item] [max]`.
pub(super) fn clear(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let token = input.word().unwrap_or("@s");
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    if targets.is_empty() {
        return no_targets();
    }
    let item = match input.balanced() {
        None => None,
        Some(token) if token.starts_with('#') => {
            match super::item::tag_ids(&ctx.survival().item_tags, &ctx.survival().item_ids, token) {
                Some(ids) => Some((ids, 0, None)),
                None => {
                    return Outcome::Feedback(translate(
                        "arguments.item.tag.unknown",
                        vec![Value::String(token.to_owned())],
                    ));
                }
            }
        }
        Some(token) => {
            let Some(parsed) = super::item::parse_item(token, &ctx.survival().item_ids) else {
                return Outcome::Feedback(translate(
                    "argument.item.id.invalid",
                    vec![Value::String(token.to_owned())],
                ));
            };
            Some((vec![parsed.id], parsed.extra, parsed.damage))
        }
    };
    // `maxCount` по умолчанию -1 (без предела), 0 — только посчитать.
    let max = match input.word() {
        None => -1,
        Some(token) => match args::int(token, 0, i32::MAX) {
            Some(n) => n,
            None => return usage("/clear [targets] [item] [maxCount]"),
        },
    };
    let test = max == 0;
    let (ids, extra, damage) = match &item {
        Some((ids, extra, damage)) => (Some(ids.as_slice()), *extra, *damage),
        None => (None, 0, None),
    };
    // Предел — на каждого игрока, как в `ClearInventoryCommands`.
    let counts: Vec<i32> = targets
        .iter()
        .map(|t| {
            ctx.plan
                .clear_matching(t.uuid, ids, extra, damage, max, test)
        })
        .collect();
    clear_feedback(&targets, &counts, test)
}

/// Ответ `/clear` по `CommandResponseTracker`: ошибка — если ни у кого ничего
/// не нашлось, иначе в счёт идут только игроки, у которых что-то было.
fn clear_feedback(targets: &[Target], counts: &[i32], test: bool) -> Outcome {
    let total: i32 = counts.iter().sum();
    if total == 0 {
        return match targets {
            [one] => fail("clear.failed.single", vec![one.shown()]),
            many => fail("clear.failed.multiple", vec![Value::from(many.len())]),
        };
    }
    let hit: Vec<(&Target, i32)> = targets
        .iter()
        .zip(counts.iter().copied())
        .filter(|&(_, n)| n > 0)
        .collect();
    let (single, multiple) = if test {
        ("commands.clear.test.single", "commands.clear.test.multiple")
    } else {
        (
            "commands.clear.success.single",
            "commands.clear.success.multiple",
        )
    };
    match hit.as_slice() {
        [(one, n)] => Outcome::Feedback(translate(single, vec![Value::from(*n), one.shown()])),
        many => Outcome::Feedback(translate(
            multiple,
            vec![Value::from(total), Value::from(many.len())],
        )),
    }
}

fn fail(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), Value::String("red".into()));
    }
    Outcome::Feedback(value)
}

/// `/effect give|clear`: игроки и мобы, один эффект или все из тега.
///
/// Удача считается по эффектам, а не по целям: в ответе — сколько эффектов
/// легло (снялось) и на скольких целях (`CommandResponseTracker`).
pub(super) fn effect(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    const GIVE: &str =
        "/effect give <targets> <effect> [seconds|infinite] [amplifier] [hideParticles]";
    let mut input = call.t();
    let give = match call.path.first().map(String::as_str) {
        Some("give") => true,
        Some("clear") => false,
        _ => return usage(GIVE),
    };
    let token = match input.word() {
        Some(token) => token,
        None if !give => "@s",
        None => return usage(GIVE),
    };
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let Some(effect) = input.word() else {
        if give {
            return usage(GIVE);
        }
        let cleared: Vec<Target> = targets
            .into_iter()
            .filter(|t| {
                let _there = ctx.plan.enter(t);
                ctx.plan.has_effect(t.uuid, None) && ctx.plan.clear_effects(t.uuid, None, true)
            })
            .collect();
        return match cleared.as_slice() {
            [] => Outcome::translate("commands.effect.clear.everything.failed"),
            [one] => Outcome::Feedback(translate(
                "commands.effect.clear.everything.success.single",
                vec![one.shown()],
            )),
            many => Outcome::Feedback(translate(
                "commands.effect.clear.everything.success.multiple",
                vec![Value::from(many.len())],
            )),
        };
    };
    let effects = match resolve_effects(ctx, effect) {
        Ok(ids) => ids,
        Err(e) => return e,
    };
    if !give {
        let all = targets.len();
        let first = targets.first().map(Target::shown);
        let mut total = 0;
        let cleared: Vec<Target> = targets
            .into_iter()
            .filter(|t| {
                let _there = ctx.plan.enter(t);
                let removed = effects
                    .iter()
                    .filter(|&&id| {
                        ctx.plan.has_effect(t.uuid, Some(id))
                            && ctx.plan.clear_effects(t.uuid, Some(id), true)
                    })
                    .count();
                total += removed;
                removed > 0
            })
            .collect();
        return effects_result("clear.specific", total, &cleared, (all, first), Vec::new());
    }
    // `seconds | infinite`: `infinite` — литерал дерева, поэтому приходит в
    // путь, а не в аргументы; бесконечность у нас — отрицательная длительность.
    let ticks = if call.path.get(1).is_some_and(|p| p == "infinite") {
        -1
    } else {
        match input.word() {
            Some("infinite") => -1,
            Some(token) => match args::int(token, 1, 1_000_000) {
                Some(n) => n * 20,
                None => return usage(GIVE),
            },
            None => 30 * 20,
        }
    };
    let amplifier = match input.word() {
        Some(token) => match args::int(token, 0, 255) {
            Some(n) => n,
            None => return usage(GIVE),
        },
        None => 0,
    };
    // `hideParticles`: ванильный флаг прячет частицы, у эффекта поле наоборот.
    let particles = match input.word() {
        None => true,
        Some("true") => false,
        Some("false") => true,
        Some(_) => return usage(GIVE),
    };
    let all = targets.len();
    let first = targets.first().map(Target::shown);
    let mut total = 0;
    let affected: Vec<Target> = targets
        .into_iter()
        .filter(|t| {
            let _there = ctx.plan.enter(t);
            let given = effects
                .iter()
                .filter(|&&id| {
                    ctx.plan
                        .give_effect(t.uuid, id, amplifier as u8, ticks, particles)
                })
                .count();
            total += given;
            given > 0
        })
        .collect();
    let asked = vec![Value::from(effects.len())];
    effects_result("give", total, &affected, (all, first), asked)
}

/// Эффект по имени или все эффекты тега (`#namespace:tag`).
fn resolve_effects(ctx: &Context<'_>, token: &str) -> Result<Vec<i32>, Outcome> {
    let known = &ctx.survival().effects;
    let registry = || Value::String("minecraft:mob_effect".into());
    if let Some(tag) = token.strip_prefix('#') {
        // Своих тегов эффектов у ванили нет, а теги датапаков мы пока не
        // читаем, поэтому любой тег неизвестен.
        return Err(Outcome::Feedback(translate(
            "argument.resource_tag.not_found",
            vec![Value::String(args::resource_name(tag)), registry()],
        )));
    }
    let name = args::resource_name(token);
    match known.get(&name) {
        Some(&id) => Ok(vec![id]),
        None => Err(Outcome::Feedback(translate(
            "argument.resource.not_found",
            vec![Value::String(name), registry()],
        ))),
    }
}

/// Итог `/effect`: `total` эффектов на целях `affected`. Когда не вышло ни
/// одного, ошибка называет единственную из выбранных целей или их число.
fn effects_result(
    action: &str,
    total: usize,
    affected: &[Target],
    (all, first): (usize, Option<Value>),
    mut asked: Vec<Value>,
) -> Outcome {
    let key = |end: &str| format!("commands.effect.{action}.{end}");
    if let [one] = affected {
        return Outcome::Feedback(translate(
            &key("success.single"),
            vec![Value::from(total), one.shown()],
        ));
    }
    if !affected.is_empty() {
        return Outcome::Feedback(translate(
            &key("success.multiple"),
            vec![Value::from(total), Value::from(affected.len())],
        ));
    }
    match first {
        Some(name) if all == 1 => {
            asked.push(name);
            Outcome::Feedback(translate(&key("failed.single"), asked))
        }
        _ => {
            asked.push(Value::from(all));
            Outcome::Feedback(translate(&key("failed.multiple"), asked))
        }
    }
}

/// `/xp add|set|query`: алиас `/experience`, подкоманда идёт в [`Call::path`].
pub(super) fn xp(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    use crate::xp::XpChange;
    let mut input = call.t();
    let Some(sub) = call.path.first().map(String::as_str) else {
        return usage("/xp add|set|query <targets> <amount> [points|levels]");
    };
    let Some(token) = input.word() else {
        return usage("/xp add|set|query <targets> <amount> [points|levels]");
    };
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let Some(first) = targets.first().cloned() else {
        return no_targets();
    };
    if sub == "query" {
        let unit = input.word().unwrap_or("points");
        let Some((level, points)) = ctx.plan.xp_of(first.uuid) else {
            return no_targets();
        };
        let (key, n) = if unit == "levels" {
            ("levels", level)
        } else {
            ("points", points)
        };
        return Outcome::Feedback(translate(
            &format!("commands.experience.query.{key}"),
            vec![first.shown(), Value::from(n)],
        ));
    }
    let Some(amount) = input.word().and_then(|t| t.parse::<i32>().ok()) else {
        return usage("/xp add|set <targets> <amount> [points|levels]");
    };
    let levels = match input.word().unwrap_or("points") {
        "points" => false,
        "levels" => true,
        _ => return usage("/xp add|set <targets> <amount> [points|levels]"),
    };
    let change = match (sub, levels) {
        ("add", false) => XpChange::Points(amount),
        ("add", true) => XpChange::Levels(amount),
        ("set", false) => XpChange::SetPoints(amount),
        ("set", true) if amount >= 0 => XpChange::SetLevel(amount),
        _ => return usage("/xp add|set <targets> <amount> [points|levels]"),
    };
    for target in &targets {
        ctx.plan.push_control(target.uuid, Control::Xp(change));
    }
    let unit = if levels { "levels" } else { "points" };
    let kind = if targets.len() == 1 {
        "single"
    } else {
        "multiple"
    };
    Outcome::Feedback(translate(
        &format!("commands.experience.{sub}.{unit}.success.{kind}"),
        vec![
            Value::from(amount),
            if targets.len() == 1 {
                first.shown()
            } else {
                Value::from(targets.len())
            },
        ],
    ))
}

/// `/damage <target> <amount> [type] [at <pos> | by <entity>]`.
pub(super) fn damage(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage("/damage <target> <amount> [type]");
    };
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let Some(amount) = input.word().and_then(|t| t.parse::<f32>().ok()) else {
        return usage("/damage <target> <amount> [type]");
    };
    let damage_type = input.word().map(args::resource_name);
    let mut cause = match &damage_type {
        Some(name) if name == "minecraft:generic" => crate::survival::Cause::Generic,
        Some(name) => crate::survival::Cause::from_damage_type(name),
        None => crate::survival::Cause::Generic,
    };
    let Some(first) = targets.first().cloned() else {
        return no_targets();
    };
    let mut blame = crate::survival::Blame::NONE;
    // `[at <location> | by <entity>]`: точка источника для щита.
    let origin = match input.word() {
        Some("at") => {
            let (Some(x), Some(y), Some(z)) = (input.word(), input.word(), input.word()) else {
                return usage("/damage <target> <amount> [type] [at <pos> | by <entity>]");
            };
            let Some(coords) = super::args::vec3(x, y, z) else {
                return usage("/damage <target> <amount> [type] [at <pos> | by <entity>]");
            };
            let (base, yaw, pitch) = call.source.uuid.and_then(|u| ctx.pose(u)).unwrap_or((
                call.position(ctx),
                0.0,
                0.0,
            ));
            Some(super::args::Basis::from_rotation(yaw, pitch).resolve(coords, base))
        }
        Some("by") => {
            let Some(token) = input.word() else {
                return usage("/damage <target> <amount> [type] [at <pos> | by <entity>]");
            };
            match ctx.select(call.source, token, true) {
                Ok(list) => {
                    if let Some(attacker) = list.first() {
                        blame = ctx.plan.blame_target(attacker);
                        let kind = damage_type
                            .as_deref()
                            .unwrap_or("")
                            .trim_start_matches("minecraft:");
                        if kind == "mob_attack" || kind == "mob_projectile" {
                            cause = crate::survival::Cause::Mob(crate::survival::intern_name(
                                &attacker.name,
                            ));
                        } else if kind == "player_attack" {
                            cause = crate::survival::Cause::Player(crate::survival::intern_name(
                                &attacker.name,
                            ));
                        }
                    }
                    list.first().map(|t| t.pos)
                }
                Err(e) => return Outcome::Feedback(e.component()),
            }
        }
        _ => None,
    };
    let attacker = match cause {
        crate::survival::Cause::Player(name) => ctx.plan.player_uuid_by_name(name),
        _ => None,
    };
    let blow = crate::play::villagers::Blow {
        amount,
        kind: Some(damage_type.as_deref().unwrap_or("minecraft:generic")),
        from: origin,
        direct: blame.direct,
        ..ctx.plan.blow_by(attacker.map(|a| a.as_u128()).or(blame.by))
    };
    // `LivingEntity.hurtServer` вернёт `false`: творческий режим или прошлый
    // удар был не слабее и ещё не «остыл».
    let shielded = first.game_mode.is_some() && {
        let live = ctx.plan.live.lock().unwrap();
        live.get(&first.uuid).is_some_and(|live| {
            matches!(live.game_mode, 1 | 3)
                || live.extra.no_damage > 10 && amount <= live.extra.last_damage
        })
    };
    if shielded {
        return Outcome::Feedback(json!({
            "translate": "commands.damage.invulnerable", "color": "red"
        }));
    }
    let _there = ctx.plan.enter(&first);
    let hit_player = ctx.plan.push_control(
        first.uuid,
        Control::Hurt(amount, cause, origin, 0.0, 0, blame),
    );
    let hit = hit_player
        || ctx.plan.strike_villager(first.entity_id, blow)
        || ctx.plan.hurt_mob_by(
            first.entity_id,
            amount,
            crate::mobs::Source {
                from: origin,
                attacker: blame.by,
                ..crate::mobs::Source::default()
            }
            .kind(crate::survival::intern_name(
                damage_type.as_deref().unwrap_or("minecraft:generic"),
            ))
            .via(blame.direct),
        )
        || ctx
            .plan
            .hurt_attached(first.entity_id, attacker.map(|a| a.as_u128()).or(blame.by))
            == Some(true);
    if hit {
        success(
            "commands.damage.success",
            "commands.damage.success",
            &targets,
            vec![Value::from(amount), first.shown()],
        )
    } else {
        Outcome::Feedback(json!({"translate": "commands.damage.invulnerable", "color": "red"}))
    }
}

/// `/rotate <target> <rotation>`.
pub(super) fn rotate(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage("/rotate <target> <yaw> <pitch>");
    };
    let targets = match ctx.select(call.source, token, true) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let (Some(yaw), Some(pitch)) = (input.word(), input.word()) else {
        return usage("/rotate <target> <yaw> <pitch>");
    };
    let Some(first) = targets.first().cloned() else {
        return no_targets();
    };
    let base = ctx.pose(first.uuid).map_or((0.0, 0.0), |(_, y, p)| (y, p));
    let Some((yaw, pitch)) = args::rotation(yaw, pitch, base) else {
        return usage("/rotate <target> <yaw> <pitch>");
    };
    let pos = first.pos;
    for target in &targets {
        let _there = ctx.plan.enter(target);
        // `ServerPlayer.forceSetRotation`: игрока не сдвигает и не высаживает.
        if target.game_mode.is_some() {
            ctx.plan.rotate_player(target.uuid, yaw, pitch);
        } else {
            ctx.plan.teleport_to(target.uuid, pos, yaw, pitch);
        }
    }
    success(
        "commands.rotate.success",
        "commands.rotate.success",
        &targets,
        vec![name_of(&targets)],
    )
}

/// `/spawnpoint [targets] [pos] [rotation]` (`SetSpawnCommand`): точка
/// принудительная, в измерении источника; без позиции — блок цели.
pub(super) fn spawnpoint(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let token = input.word().unwrap_or("@s");
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let Some(first) = targets.first().cloned() else {
        return no_targets();
    };
    let base = (first.yaw, first.pitch);
    let pos = match (input.word(), input.word(), input.word()) {
        (Some(x), Some(y), Some(z)) => {
            let Some(c) = args::coords3(x, y, z) else {
                return usage("/spawnpoint [targets] [pos] [rotation]");
            };
            args::block_pos(c, first.pos, args::Basis::from_rotation(base.0, base.1))
        }
        (None, _, _) => first.pos.map(|v| v.floor() as i32),
        _ => return usage("/spawnpoint [targets] [pos] [rotation]"),
    };
    // `Mth.wrapDegrees(yaw)`, `clamp(pitch, -90, 90)`; без угла — ноль.
    let angle = match (input.word(), input.word()) {
        (Some(y), Some(p)) => match args::rotation(y, p, base) {
            Some((y, p)) => [wrap_degrees(y), p.clamp(-90.0, 90.0)],
            None => return usage("/spawnpoint [targets] [pos] [rotation]"),
        },
        (None, _) => [0.0; 2],
        _ => return usage("/spawnpoint [targets] [pos] [rotation]"),
    };
    let dim = ctx.plan.active_dimension();
    for target in &targets {
        ctx.plan
            .set_player_spawn(target.uuid, Some(pos), angle, dim);
    }
    let [x, y, z] = pos;
    let mut args = vec![
        Value::from(x),
        Value::from(y),
        Value::from(z),
        Value::from(angle[0]),
        Value::from(angle[1]),
        Value::from(dim.key()),
    ];
    let key = if let [one] = targets.as_slice() {
        args.push(one.shown());
        "commands.spawnpoint.success.single"
    } else {
        args.push(Value::from(targets.len()));
        "commands.spawnpoint.success.multiple"
    };
    Outcome::Feedback(translate(key, args))
}

/// `Mth.wrapDegrees`: угол в `[-180, 180)`.
fn wrap_degrees(a: f32) -> f32 {
    let w = a % 360.0;
    if w >= 180.0 {
        w - 360.0
    } else if w < -180.0 {
        w + 360.0
    } else {
        w
    }
}

/// `/defaultgamemode <mode>`.
pub(super) fn default_gamemode(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage("/defaultgamemode <mode>");
    };
    let Some(mode) = args::gamemode(token) else {
        return Outcome::Feedback(translate("argument.gamemode.invalid", vec![json!(token)]));
    };
    ctx.plan.set_default_game_mode(mode);
    Outcome::Feedback(translate(
        "commands.defaultgamemode.success",
        vec![translate(
            &format!("gameMode.{}", gamemode_name(mode)),
            Vec::new(),
        )],
    ))
}

/// Имя режима для ключей перевода.
pub(super) fn gamemode_name(mode: u8) -> &'static str {
    match mode {
        0 => "survival",
        1 => "creative",
        2 => "adventure",
        _ => "spectator",
    }
}

/// `/gamemode <mode> [targets]`.
///
/// Режим — аргумент `minecraft:gamemode` (принимает и `creative`, и `1`),
/// поэтому он приходит первым словом, а не литералом пути.
pub(super) fn gamemode(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage("/gamemode <mode> [targets]");
    };
    let Some(mode) = args::gamemode(token) else {
        return Outcome::Feedback(translate("argument.gamemode.invalid", vec![json!(token)]));
    };
    let token = input.word().unwrap_or("@s");
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(e) => return Outcome::Feedback(e.component()),
    };
    let mut changed = 0;
    for target in &targets {
        if ctx.plan.push_control(target.uuid, Control::GameMode(mode)) {
            changed += 1;
        }
    }
    if changed == 0 {
        return no_targets();
    }
    let mode_text = translate(&format!("gameMode.{}", gamemode_name(mode)), Vec::new());
    // Себе — `success.self`, другому — `success.single` с именем.
    if targets.len() == 1 && Some(targets[0].uuid) == call.source.uuid {
        Outcome::Feedback(translate("commands.gamemode.success.self", vec![mode_text]))
    } else {
        success(
            "commands.gamemode.success.other",
            "commands.gamemode.success.other",
            &targets,
            vec![name_of(&targets), mode_text],
        )
    }
}

/// Общее сообщение об использовании команды.
pub(super) fn usage(text: &str) -> Outcome {
    Outcome::Feedback(text_component(text))
}

/// Узел-аргумент, чьи дети подключаются позже (`/give <targets> <item>`).
fn args_group(
    name: &str,
    level: i32,
    parser: chunkwake_protocol::text::Parser,
    handler: super::dispatch::Handler,
) -> super::dispatch::Spec {
    super::dispatch::Spec::arg_group(name, level, parser, handler)
}

/// `/experience add|set|query`: узел повторяется для `xp` (алиас) и самого
/// `experience`, как в ванили.
pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, ent, float, int};
    let players = || ent(true, false);
    let single_entity = || ent(false, true);
    vec![
        // give <targets> <item> [count]
        Spec::group(
            "give",
            GAMEMASTERS,
            vec![
                args_group("targets", GAMEMASTERS, players(), give).with_children(vec![
                    Spec::arg_leaf("item", GAMEMASTERS, super::registry::item_stack(), give)
                        .with_children(vec![Spec::arg_leaf(
                            "count",
                            GAMEMASTERS,
                            int(1, i32::MAX),
                            give,
                        )]),
                ]),
            ],
        )
        .with_handler(give),
        // effect give|clear <targets> <effect> …
        Spec::group(
            "effect",
            GAMEMASTERS,
            vec![
                Spec::group(
                    "give",
                    GAMEMASTERS,
                    vec![
                        args_group("targets", GAMEMASTERS, ent(false, false), effect)
                            .with_children(vec![
                                Spec::arg_leaf(
                                    "effect",
                                    GAMEMASTERS,
                                    super::registry::mob_effect(),
                                    effect,
                                )
                                .with_children(vec![
                                    Spec::arg_leaf(
                                        "seconds",
                                        GAMEMASTERS,
                                        int(1, 1_000_000),
                                        effect,
                                    )
                                    .with_children(vec![
                                        Spec::arg_leaf(
                                            "amplifier",
                                            GAMEMASTERS,
                                            int(0, 255),
                                            effect,
                                        )
                                        .with_children(
                                            vec![Spec::arg_leaf(
                                                "hideParticles",
                                                GAMEMASTERS,
                                                super::registry::boolean(),
                                                effect,
                                            )],
                                        ),
                                    ]),
                                    Spec::exec(
                                        "infinite",
                                        GAMEMASTERS,
                                        effect,
                                        vec![
                                            Spec::arg_leaf(
                                                "amplifier",
                                                GAMEMASTERS,
                                                int(0, 255),
                                                effect,
                                            )
                                            .with_children(vec![Spec::arg_leaf(
                                                "hideParticles",
                                                GAMEMASTERS,
                                                super::registry::boolean(),
                                                effect,
                                            )]),
                                        ],
                                    ),
                                ]),
                            ]),
                    ],
                ),
                Spec::exec(
                    "clear",
                    GAMEMASTERS,
                    effect,
                    vec![
                        Spec::arg_leaf("targets", GAMEMASTERS, ent(false, false), effect)
                            .with_children(vec![Spec::arg_leaf(
                                "effect",
                                GAMEMASTERS,
                                super::registry::mob_effect(),
                                effect,
                            )]),
                    ],
                ),
            ],
        )
        .with_handler(effect),
        // gamemode <gamemode> [target]
        Spec::group(
            "gamemode",
            GAMEMASTERS,
            vec![
                Spec::arg_leaf(
                    "gamemode",
                    GAMEMASTERS,
                    super::registry::gamemode(),
                    gamemode,
                )
                .with_children(vec![Spec::arg_leaf(
                    "target",
                    GAMEMASTERS,
                    players(),
                    gamemode,
                )]),
            ],
        )
        .with_handler(gamemode),
        // defaultgamemode <gamemode>
        Spec::group(
            "defaultgamemode",
            GAMEMASTERS,
            vec![Spec::arg_leaf(
                "gamemode",
                GAMEMASTERS,
                super::registry::gamemode(),
                default_gamemode,
            )],
        )
        .with_handler(default_gamemode),
        // experience и алиас xp
        experience_spec("experience"),
        Spec::alias("xp", GAMEMASTERS, "experience"),
        // kill [targets]: корень исполняем (`/kill` — себя), как в ванили.
        Spec::exec(
            "kill",
            GAMEMASTERS,
            kill,
            vec![Spec::arg_leaf(
                "targets",
                GAMEMASTERS,
                ent(false, false),
                kill,
            )],
        ),
        // clear [targets] [item] [maxCount]: корень исполняем.
        Spec::exec(
            "clear",
            GAMEMASTERS,
            clear,
            vec![
                Spec::arg_leaf("targets", GAMEMASTERS, players(), clear).with_children(vec![
                    Spec::arg_leaf(
                        "item",
                        GAMEMASTERS,
                        super::registry::item_predicate(),
                        clear,
                    )
                    .with_children(vec![Spec::arg_leaf(
                        "maxCount",
                        GAMEMASTERS,
                        int(0, i32::MAX),
                        clear,
                    )]),
                ]),
            ],
        ),
        // teleport и алиас tp
        tp_spec("teleport"),
        Spec::alias("tp", GAMEMASTERS, "teleport"), // damage <target> <amount> [damageType]
        Spec::group(
            "damage",
            GAMEMASTERS,
            vec![
                args_group("target", GAMEMASTERS, single_entity(), damage).with_children(vec![
                    Spec::arg_leaf(
                        "amount",
                        GAMEMASTERS,
                        float(0.0, f64::from(f32::MAX)),
                        damage,
                    )
                    .with_children(vec![Spec::arg_leaf(
                        "damageType",
                        GAMEMASTERS,
                        super::registry::damage_type(),
                        damage,
                    )]),
                ]),
            ],
        ),
        // rotate <target> <rotation>
        Spec::group(
            "rotate",
            GAMEMASTERS,
            vec![
                args_group("target", GAMEMASTERS, single_entity(), rotate).with_children(vec![
                    Spec::arg_leaf("rotation", GAMEMASTERS, super::registry::rotation(), rotate),
                ]),
            ],
        ),
        // spawnpoint [targets] [pos] [rotation]
        Spec::exec(
            "spawnpoint",
            GAMEMASTERS,
            spawnpoint,
            vec![
                Spec::arg_leaf("targets", GAMEMASTERS, players(), spawnpoint).with_children(vec![
                    Spec::arg_leaf("pos", GAMEMASTERS, super::registry::block_pos(), spawnpoint)
                        .with_children(vec![Spec::arg_leaf(
                            "rotation",
                            GAMEMASTERS,
                            super::registry::rotation(),
                            spawnpoint,
                        )]),
                ]),
            ],
        ),
    ]
}

/// `/experience add|set|query`: узел повторяется для `xp` (алиас) и самого
/// `experience`, как в ванили.
fn experience_spec(name: &str) -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, arg, ent, int};
    let units = || {
        vec![
            Spec::literal_leaf("levels", GAMEMASTERS, xp),
            Spec::literal_leaf("points", GAMEMASTERS, xp),
        ]
    };
    Spec::group(
        name,
        GAMEMASTERS,
        vec![
            Spec::group(
                "add",
                GAMEMASTERS,
                vec![
                    arg("target", GAMEMASTERS, ent(true, false), xp).with_children(vec![
                        Spec::arg_leaf("amount", GAMEMASTERS, int(i32::MIN, i32::MAX), xp)
                            .with_children(units()),
                    ]),
                ],
            ),
            Spec::group(
                "set",
                GAMEMASTERS,
                vec![
                    arg("target", GAMEMASTERS, ent(true, false), xp).with_children(vec![
                        Spec::arg_leaf("amount", GAMEMASTERS, int(0, i32::MAX), xp)
                            .with_children(units()),
                    ]),
                ],
            ),
            Spec::group(
                "query",
                GAMEMASTERS,
                vec![arg("target", GAMEMASTERS, ent(true, true), xp).with_children(units())],
            ),
        ],
    )
    .with_handler(xp)
}

/// `/teleport`: ветки `<location>`, `<destination>` и `<targets> …` — как в
/// ванили, поэтому клиент принимает и `/tp ~ ~ ~`, и `/tp Alice`.
fn tp_spec(name: &str) -> super::dispatch::Spec {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, anchor, ent, vec3};
    let location = || {
        let facing_pos = Spec::arg_leaf("facingLocation", GAMEMASTERS, vec3(), teleport);
        let facing_entity = Spec::group(
            "entity",
            GAMEMASTERS,
            vec![
                Spec::arg_leaf("facingEntity", GAMEMASTERS, ent(false, true), teleport)
                    .with_children(vec![Spec::arg_leaf(
                        "facingAnchor",
                        GAMEMASTERS,
                        anchor(),
                        teleport,
                    )]),
            ],
        );
        let facing = Spec::group("facing", GAMEMASTERS, vec![facing_entity, facing_pos]);
        let rotation = Spec::arg_leaf(
            "rotation",
            GAMEMASTERS,
            super::registry::rotation(),
            teleport,
        );
        Spec::arg_leaf("location", GAMEMASTERS, vec3(), teleport)
            .with_children(vec![facing, rotation])
    };
    Spec::group(
        name,
        GAMEMASTERS,
        vec![
            // Поворот и `facing` бывают только вместе с целями.
            Spec::arg_leaf("location", GAMEMASTERS, vec3(), teleport),
            Spec::arg_leaf("destination", GAMEMASTERS, ent(false, true), teleport),
            args_group("targets", GAMEMASTERS, ent(false, false), teleport).with_children(vec![
                location(),
                Spec::arg_leaf("destination", GAMEMASTERS, ent(false, true), teleport),
            ]),
        ],
    )
    .with_handler(teleport)
}

#[cfg(test)]
mod tests {
    use super::read_teleport;

    fn player(name: &str) -> super::Target {
        super::Target {
            uuid: uuid::Uuid::nil(),
            name: name.into(),
            entity_id: 0,
            pos: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            game_mode: Some(0),
            tags: Vec::new(),
            label: None,
            away: None,
        }
    }

    fn feedback(o: super::Outcome) -> serde_json::Value {
        match o {
            super::Outcome::Feedback(v) => v,
            other => panic!("ожидался ответ: {other:?}"),
        }
    }

    #[test]
    fn clear_counts_only_players_with_items() {
        let (a, b, c) = (player("A"), player("B"), player("C"));
        let all = [a.clone(), b.clone(), c.clone()];
        // У одного из трёх: single с его именем, а не multiple на трёх.
        let v = feedback(super::clear_feedback(&all, &[0, 5, 0], false));
        assert_eq!(v["translate"], "commands.clear.success.single");
        assert_eq!(v["with"][0], 5);
        assert_eq!(v["with"][1]["text"], "B");
        // У двух: сумма и число игроков с находкой.
        let v = feedback(super::clear_feedback(&all, &[2, 3, 0], true));
        assert_eq!(v["translate"], "commands.clear.test.multiple");
        assert_eq!(v["with"][0], 5);
        assert_eq!(v["with"][1], 2);
        // Ни у кого: ключи без `commands.`, красным.
        let v = feedback(super::clear_feedback(&all, &[0, 0, 0], false));
        assert_eq!(v["translate"], "clear.failed.multiple");
        assert_eq!(v["with"][0], 3);
        assert_eq!(v["color"], "red");
        let v = feedback(super::clear_feedback(std::slice::from_ref(&a), &[0], true));
        assert_eq!(v["translate"], "clear.failed.single");
    }

    #[test]
    fn local_teleport_keeps_all_three_coordinates() {
        // Раньше первое слово съедалось, и `/tp ^ ^5 ^` не добирало тройки.
        let plan = read_teleport(&["^", "^5", "^"]).unwrap();
        assert!(plan.who.is_none());
        let super::Dest::Location {
            coords,
            facing,
            rotation,
        } = plan.dest
        else {
            panic!("ожидались координаты");
        };
        assert!(matches!(facing, super::Facing::None));
        assert!(rotation.is_none());
        assert!(
            coords
                .iter()
                .all(|c| matches!(c, super::args::Coord::Local(_)))
        );
        assert!(matches!(coords[1], super::args::Coord::Local(v) if (v - 5.0).abs() < 1e-6));
    }

    #[test]
    fn explicit_rotation_after_location() {
        let plan = read_teleport(&["@e", "1", "2", "3", "90", "20"]).unwrap();
        let super::Dest::Location {
            rotation, facing, ..
        } = plan.dest
        else {
            panic!("ожидались координаты");
        };
        assert!(matches!(facing, super::Facing::None));
        assert_eq!(rotation, Some(("90".to_owned(), "20".to_owned())));
    }

    #[test]
    fn facing_entity_is_not_a_rotation() {
        let plan = read_teleport(&["^", "^5", "^", "facing", "entity", "qtless", "eyes"]).unwrap();
        let super::Dest::Location { facing, .. } = plan.dest else {
            panic!("ожидались координаты");
        };
        match facing {
            super::Facing::Entity { token, eyes } => {
                assert_eq!(token, "qtless");
                assert!(eyes);
            }
            _ => panic!("ожидался facing entity"),
        }
    }

    #[test]
    fn named_destination_is_not_coordinates() {
        let plan = read_teleport(&["Alice"]).unwrap();
        assert!(matches!(plan.dest, super::Dest::Entity(name) if name == "Alice"));
        let plan = read_teleport(&["Bob", "Alice"]).unwrap();
        assert_eq!(plan.who.as_deref(), Some("Bob"));
    }
}
