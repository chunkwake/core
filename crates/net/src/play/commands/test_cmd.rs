//! `/test`: игровые тесты 26.3.
//!
//! `create` ставит `test_instance_block` у ног исполнителя. `clear*` и
//! `reset*` работают по уже поставленным блокам. `run` и `verify` берут
//! экземпляры из `test_instance/` датапака: шаблон ставится, функция
//! запускается от угла площадки. Block-based тест без функции отвечает
//! `running` и дальше каждый тик мира смотрит площадку, пока не появятся
//! `accept`/`fail` или не кончится `max_ticks`.

use super::Context;
use super::args::{self, resource_name};
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::world::failed;
use crate::play::PlayPlan;
use chunkwake_protocol::text::Parser;
use chunkwake_units::own_unit;
use chunkwake_world::BlockEntity;
use chunkwake_world::nbt::{Compound, Tag};
use chunkwake_worldgen::feature::{Heightmap, Level};
use chunkwake_worldgen::templates::{self, Mirror, PlaceError, Rotation};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const USAGE: &str = "/test <clearall|clearthat|clearthese|create|locate|pos|resetclosest|resetthat|resetthese|run|runclosest|runfailed|runmultiple|runthat|runthese|stop|verify>";
const MAX_AXIS: i32 = 48;
const DEFAULT_SIZE: i32 = 5;
const CLEAR_RADIUS: i32 = 200;
const THESE_RADIUS: i32 = 200;
const CLOSEST_RADIUS: i32 = 15;
const MARKER: &str = "minecraft:test_instance_block";

/// `/test …`
pub(super) fn gametest(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.first().map(String::as_str) {
        Some("clearall") => clear_radius(ctx, call, None),
        Some("clearthat") => clear_one(ctx, call, Area::That),
        Some("clearthese") => clear_one(ctx, call, Area::These),
        Some("create") => create(ctx, call),
        Some("locate") => locate(ctx, call),
        Some("pos") => pos(ctx, call),
        Some("resetclosest") => reset(ctx, call, Area::Closest),
        Some("resetthat") => reset(ctx, call, Area::That),
        Some("resetthese") => reset(ctx, call, Area::These),
        Some("run") => run_selector(ctx, call, false),
        Some("runclosest") => run_area(ctx, call, Area::Closest),
        Some("runfailed") => run_failed(ctx, call),
        Some("runmultiple") => run_selector(ctx, call, true),
        Some("runthat") => run_area(ctx, call, Area::That),
        Some("runthese") => run_area(ctx, call, Area::These),
        Some("stop") => stop_tests(ctx),
        Some("verify") => run_selector(ctx, call, false),
        _ => usage(USAGE),
    }
}

#[derive(Clone, Copy)]
enum Area {
    That,
    These,
    Closest,
}

#[derive(Clone)]
struct Marker {
    pos: [i32; 3],
    test: String,
    size: [i32; 3],
}

#[derive(Clone)]
struct TestDef {
    id: String,
    structure: Option<String>,
    function: Option<String>,
    required: bool,
    manual_only: bool,
    rotation: Rotation,
    /// Сколько тиков после `setup_ticks` площадка ещё может оставаться
    /// без `accept`/`fail`. В датапаке 26.3 поле `max_ticks`, иначе 100.
    max_ticks: i32,
    setup_ticks: i32,
}

fn create(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(id) = input.word() else {
        return usage(USAGE);
    };
    let id = resource_name(id);
    let nums = match ints(&mut input, 3) {
        Ok(nums) => nums,
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage(USAGE);
    }
    let (width, height, depth) = match nums.as_slice() {
        [] => (DEFAULT_SIZE, DEFAULT_SIZE, DEFAULT_SIZE),
        [width] => (*width, *width, *width),
        [width, _, _] => (*width, nums[1], nums[2]),
        _ => return usage(USAGE),
    };
    if !(1..=MAX_AXIS).contains(&width)
        || !(1..=MAX_AXIS).contains(&height)
        || !(1..=MAX_AXIS).contains(&depth)
    {
        return failed("commands.test.error.too_large", vec![json!(MAX_AXIS)]);
    }
    let origin = block_at(call.position(ctx));
    let Some(state) = ctx.plan.survival.placement.default_state(MARKER) else {
        return failed("commands.test.error.test_instance_not_found", Vec::new());
    };
    if ctx.plan.place_block(origin, state).is_none() {
        return failed("commands.test.error.too_large", vec![json!(MAX_AXIS)]);
    }
    let mut nbt = Compound::new();
    nbt.insert("test".into(), Tag::String(id.clone()));
    nbt.insert(
        "size".into(),
        Tag::List(vec![Tag::Int(width), Tag::Int(height), Tag::Int(depth)]),
    );
    ctx.plan.set_block_entity(
        origin,
        Some(BlockEntity {
            id: MARKER.into(),
            nbt,
        }),
    );
    Outcome::Feedback(translate(
        "commands.test.create.success",
        vec![json!({"text": id})],
    ))
}

fn ints(input: &mut args::Input<'_>, max: usize) -> Result<Vec<i32>, Outcome> {
    let mut out = Vec::new();
    while out.len() < max {
        let Some(token) = input.peek_word() else {
            break;
        };
        if token.parse::<i32>().is_err() {
            break;
        }
        let Some(value) = input.word().and_then(|t| args::int(t, i32::MIN, i32::MAX)) else {
            return Err(usage(USAGE));
        };
        out.push(value);
    }
    if out.len() == 2 {
        return Err(usage(USAGE));
    }
    Ok(out)
}

fn clear_radius(ctx: &Context<'_>, call: &Call<'_>, forced: Option<i32>) -> Outcome {
    let radius = match forced {
        Some(radius) => radius,
        None => match optional_int(call, i32::MIN, i32::MAX) {
            Ok(value) => value.unwrap_or(CLEAR_RADIUS),
            Err(outcome) => return outcome,
        },
    };
    let origin = block_at(call.position(ctx));
    let hits: Vec<_> = markers(ctx.plan)
        .into_iter()
        .filter(|m| chebyshev(m.pos, origin) <= radius)
        .collect();
    if hits.is_empty() {
        return failed("commands.test.clear.error.no_tests", Vec::new());
    }
    let air = ctx
        .plan
        .survival
        .placement
        .default_state("minecraft:air")
        .unwrap_or(0);
    for marker in &hits {
        let _ = ctx.plan.place_block(marker.pos, air);
    }
    counted("commands.test.clear.success", hits.len() as i32)
}

fn clear_one(ctx: &Context<'_>, call: &Call<'_>, area: Area) -> Outcome {
    let origin = block_at(call.position(ctx));
    let hits = pick(ctx, call, origin, area);
    if hits.is_empty() {
        return match area {
            Area::That => failed("commands.test.error.test_instance_not_found", Vec::new()),
            _ => failed("commands.test.clear.error.no_tests", Vec::new()),
        };
    }
    let air = ctx
        .plan
        .survival
        .placement
        .default_state("minecraft:air")
        .unwrap_or(0);
    for marker in &hits {
        let _ = ctx.plan.place_block(marker.pos, air);
    }
    counted("commands.test.clear.success", hits.len() as i32)
}

fn reset(ctx: &Context<'_>, call: &Call<'_>, area: Area) -> Outcome {
    let origin = block_at(call.position(ctx));
    let hits = pick(ctx, call, origin, area);
    if hits.is_empty() {
        return match area {
            Area::That => failed("commands.test.error.test_instance_not_found", Vec::new()),
            _ => failed("commands.test.reset.error.no_tests", Vec::new()),
        };
    }
    let defs = catalog(ctx.plan);
    for marker in &hits {
        if let Some(def) = defs.iter().find(|d| d.id == marker.test)
            && let Some(structure) = &def.structure
            && let Err(error) = place_structure(ctx, structure, marker.pos, def.rotation)
        {
            return error;
        }
    }
    counted("commands.test.reset.success", hits.len() as i32)
}

fn locate(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(pattern) = input.word() else {
        return usage(USAGE);
    };
    let origin = block_at(call.position(ctx));
    let hits: Vec<_> = markers(ctx.plan)
        .into_iter()
        .filter(|m| selector_match(pattern, &m.test))
        .collect();
    if hits.is_empty() {
        return if is_glob(pattern) {
            Outcome::Feedback(translate("commands.test.locate.done", vec![json!(0)]))
        } else {
            failed(
                "commands.test.error.non_existant_test",
                vec![json!({"text": resource_name(pattern)})],
            )
        };
    }
    let mut extra = Vec::new();
    for marker in &hits {
        let distance = chebyshev(marker.pos, origin);
        extra.push(translate(
            "commands.test.locate.found",
            vec![
                json!({"text": format!("{} {} {}", marker.pos[0], marker.pos[1], marker.pos[2])}),
                json!(distance),
            ],
        ));
        extra.push(json!({"text": " "}));
    }
    extra.push(translate(
        "commands.test.locate.done",
        vec![json!(hits.len() as i32)],
    ));
    Outcome::Feedback(json!({"text": "", "extra": extra}))
}

fn pos(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let var = input.word().unwrap_or("pos");
    let at = look_at(ctx, call).unwrap_or_else(|| block_at(call.position(ctx)));
    let Some(marker) = containing(&markers(ctx.plan), at) else {
        return missing_pos(at);
    };
    let rel = [
        at[0] - marker.pos[0],
        at[1] - marker.pos[1],
        at[2] - marker.pos[2],
    ];
    let copied = format!("{var} {} {} {}", rel[0], rel[1], rel[2]);
    let coords = json!({
        "translate": "commands.test.coordinates",
        "with": [rel[0], rel[1], rel[2]],
        "color": "green",
        "click_event": {"action": "copy_to_clipboard", "value": copied},
        "hover_event": {
            "action": "show_text",
            "value": {"translate": "commands.test.coordinates.copy"}
        }
    });
    Outcome::Feedback(translate(
        "commands.test.relative_position",
        vec![json!({"text": marker.test}), coords],
    ))
}

fn missing_pos(at: [i32; 3]) -> Outcome {
    failed(
        "commands.test.error.no_test_containing_pos",
        vec![json!(at[0]), json!(at[1]), json!(at[2])],
    )
}

fn run_selector(ctx: &Context<'_>, call: &Call<'_>, same_batch: bool) -> Outcome {
    let mut input = call.t();
    let Some(pattern) = input.word() else {
        return usage(USAGE);
    };
    let times = match optional_after(&mut input, 0, i32::MAX) {
        Ok(value) => value.unwrap_or(1),
        Err(outcome) => return outcome,
    };
    let until_failed = if same_batch {
        false
    } else {
        match optional_bool(&mut input) {
            Ok(value) => value.unwrap_or(false),
            Err(outcome) => return outcome,
        }
    };
    let rotation_steps = if same_batch {
        0
    } else {
        match optional_after(&mut input, i32::MIN, i32::MAX) {
            Ok(value) => value.unwrap_or(0),
            Err(outcome) => return outcome,
        }
    };
    let per_row = if same_batch {
        match optional_after(&mut input, i32::MIN, i32::MAX) {
            Ok(value) => value.unwrap_or(1).max(1),
            Err(outcome) => return outcome,
        }
    } else {
        match optional_after(&mut input, i32::MIN, i32::MAX) {
            Ok(value) => value.unwrap_or(8).max(1),
            Err(outcome) => return outcome,
        }
    };
    if input.word().is_some() {
        return usage(USAGE);
    }
    let catalog = catalog(ctx.plan);
    if catalog.is_empty() {
        return failed("commands.test.error.no_test_instances", Vec::new());
    }
    let glob = is_glob(pattern);
    let tests: Vec<_> = catalog
        .into_iter()
        .filter(|t| selector_match(pattern, &t.id))
        .filter(|t| !glob || !t.manual_only)
        .collect();
    if tests.is_empty() {
        return if glob {
            failed("commands.test.run.no_tests", Vec::new())
        } else {
            failed(
                "commands.test.error.non_existant_test",
                vec![json!({"text": resource_name(pattern)})],
            )
        };
    }
    if times <= 0 {
        return failed("commands.test.no_tests", Vec::new());
    }
    let repeat = if same_batch { 1 } else { times };
    let copies = if same_batch { times.max(1) } else { 1 };
    let mut required_failed = 0;
    let mut optional_failed = 0;
    let mut ran = 0;
    let mut running = false;
    let origin = block_at(call.position(ctx));
    for pass in 0..repeat {
        for (index, test) in tests.iter().enumerate() {
            for copy in 0..copies {
                let slot = index + (copy as usize) * tests.len();
                let at = grid(origin, slot, per_row);
                let rotation = rotate(test.rotation, rotation_steps.wrapping_add(pass));
                match run_one(ctx, call, test, at, rotation) {
                    Step::Fail => {
                        if test.required {
                            required_failed += 1;
                        } else {
                            optional_failed += 1;
                        }
                        ran += 1;
                        if until_failed {
                            return finish(ran, required_failed, optional_failed, false);
                        }
                    }
                    Step::Running => {
                        running = true;
                        ran += 1;
                    }
                    Step::Pass => ran += 1,
                }
            }
        }
    }
    finish(ran, required_failed, optional_failed, running)
}

fn run_area(ctx: &Context<'_>, call: &Call<'_>, area: Area) -> Outcome {
    let mut input = call.t();
    let times = match optional_after(&mut input, 0, i32::MAX) {
        Ok(value) => value.unwrap_or(1),
        Err(outcome) => return outcome,
    };
    let until_failed = match optional_bool(&mut input) {
        Ok(value) => value.unwrap_or(false),
        Err(outcome) => return outcome,
    };
    if input.word().is_some() {
        return usage(USAGE);
    }
    if times <= 0 {
        return failed("commands.test.no_tests", Vec::new());
    }
    let origin = block_at(call.position(ctx));
    let hits = pick(ctx, call, origin, area);
    if hits.is_empty() {
        return match area {
            Area::That => failed("commands.test.error.test_instance_not_found", Vec::new()),
            _ => failed("commands.test.run.no_tests", Vec::new()),
        };
    }
    let catalog = catalog(ctx.plan);
    let mut required_failed = 0;
    let mut ran = 0;
    let mut running = false;
    for _ in 0..times {
        for marker in &hits {
            let Some(test) = catalog.iter().find(|t| t.id == marker.test).cloned() else {
                return failed(
                    "commands.test.error.non_existant_test",
                    vec![json!({"text": marker.test.clone()})],
                );
            };
            match run_one(ctx, call, &test, marker.pos, test.rotation) {
                Step::Fail if test.required => {
                    required_failed += 1;
                    ran += 1;
                    if until_failed {
                        return finish(ran, required_failed, 0, false);
                    }
                }
                Step::Fail => ran += 1,
                Step::Running => {
                    running = true;
                    ran += 1;
                }
                Step::Pass => ran += 1,
            }
        }
    }
    finish(ran, required_failed, 0, running)
}

fn run_failed(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let only_required = match input.peek_word() {
        Some("true" | "false") => match optional_bool(&mut input) {
            Ok(value) => value.unwrap_or(false),
            Err(outcome) => return outcome,
        },
        _ => false,
    };
    let times = match optional_after(&mut input, 0, i32::MAX) {
        Ok(value) => value.unwrap_or(1),
        Err(_) => return usage(USAGE),
    };
    let until_failed = match optional_bool(&mut input) {
        Ok(value) => value.unwrap_or(false),
        Err(_) => return usage(USAGE),
    };
    let _rotation = match optional_after(&mut input, i32::MIN, i32::MAX) {
        Ok(value) => value.unwrap_or(0),
        Err(_) => return usage(USAGE),
    };
    if optional_after(&mut input, i32::MIN, i32::MAX).is_err() || input.word().is_some() {
        return usage(USAGE);
    }
    if times <= 0 {
        return failed("commands.test.no_tests", Vec::new());
    }
    // Провалы прошлого запуска лежат в NBT маркера (`failed`).
    let hits: Vec<_> = markers(ctx.plan)
        .into_iter()
        .filter(|m| marker_failed(ctx.plan, m.pos))
        .filter(|m| !only_required || catalog_required(ctx.plan, &m.test))
        .collect();
    if hits.is_empty() {
        return failed("commands.test.run.no_tests", Vec::new());
    }
    let catalog = catalog(ctx.plan);
    let mut required_failed = 0;
    let mut ran = 0;
    let mut running = false;
    for _ in 0..times {
        for marker in &hits {
            let Some(test) = catalog.iter().find(|t| t.id == marker.test).cloned() else {
                continue;
            };
            match run_one(ctx, call, &test, marker.pos, test.rotation) {
                Step::Fail if test.required => {
                    required_failed += 1;
                    ran += 1;
                    if until_failed {
                        return finish(ran, required_failed, 0, false);
                    }
                }
                Step::Fail => ran += 1,
                Step::Running => {
                    running = true;
                    ran += 1;
                }
                Step::Pass => ran += 1,
            }
        }
    }
    if ran == 0 {
        return failed("commands.test.run.no_tests", Vec::new());
    }
    finish(ran, required_failed, 0, running)
}

fn catalog_required(plan: &PlayPlan, id: &str) -> bool {
    catalog(plan)
        .into_iter()
        .find(|t| t.id == id)
        .is_none_or(|t| t.required)
}

enum Step {
    Pass,
    Fail,
    /// В площадке только `start` (или маркеров нет): ждём следующий тик.
    Running,
}

fn stop_tests(ctx: &Context<'_>) -> Outcome {
    let stopped = {
        let mut queued = ctx.plan.sim().game_tests.lock().unwrap();
        let stopped = queued.len() as i32;
        queued.clear();
        stopped
    };
    if stopped == 0 {
        // В 26.3 отдельного ключа для `stop` нет: пустая очередь — та же
        // ошибка, что «нечего запускать», а снятые площадки считаются
        // законченным прогоном.
        return failed("commands.test.no_tests", Vec::new());
    }
    counted("commands.test.summary", stopped)
}

fn run_one(
    ctx: &Context<'_>,
    call: &Call<'_>,
    test: &TestDef,
    at: [i32; 3],
    rotation: Rotation,
) -> Step {
    if let Some(structure) = &test.structure
        && place_structure(ctx, structure, at, rotation).is_err()
    {
        mark_failed(ctx.plan, at, true);
        return Step::Fail;
    }
    let Some(function) = &test.function else {
        let step = block_markers(ctx.plan, at);
        mark_failed(ctx.plan, at, matches!(step, Step::Fail));
        if matches!(step, Step::Running) {
            ctx.plan
                .enqueue_game_test(at, test.max_ticks, test.setup_ticks);
        }
        return step;
    };
    let line = format!(
        "execute positioned {} {} {} run function {function}",
        at[0], at[1], at[2]
    );
    let failed_run = match ctx.plan.run_command(call.source, &line) {
        Some(outcome) => outcome_failed(&outcome),
        None => true,
    };
    mark_failed(ctx.plan, at, failed_run);
    if failed_run { Step::Fail } else { Step::Pass }
}

/// `accept` без `fail` — успех. Один `fail` — провал. Только `start` ждёт тиков.
fn block_markers(plan: &PlayPlan, origin: [i32; 3]) -> Step {
    let fail_state = plan.parse_block_state("minecraft:test_block[mode=fail]");
    let accept_state = plan.parse_block_state("minecraft:test_block[mode=accept]");
    let mut saw_accept = false;
    for dy in 0..MAX_AXIS {
        for dz in 0..MAX_AXIS {
            for dx in 0..MAX_AXIS {
                let pos = [
                    origin[0].saturating_add(dx),
                    origin[1].saturating_add(dy),
                    origin[2].saturating_add(dz),
                ];
                let Some(state) = plan.block(pos) else {
                    continue;
                };
                if Some(state) == fail_state {
                    return Step::Fail;
                }
                if Some(state) == accept_state {
                    saw_accept = true;
                }
            }
        }
    }
    if saw_accept {
        Step::Pass
    } else {
        Step::Running
    }
}

#[own_unit]
impl PlayPlan {
    /// Площадка без `accept`/`fail` доживёт до тика мира.
    pub(crate) fn enqueue_game_test(&self, origin: [i32; 3], max_ticks: i32, setup_ticks: i32) {
        self.sim().game_test_report.lock().unwrap().take();
        self.sim()
            .game_tests
            .lock()
            .unwrap()
            .push((origin, max_ticks.max(0), setup_ticks.max(0)));
        self.mark_work();
    }

    /// Ключ последнего итога harness (`commands.test.summary` или `.failed`).
    pub fn game_test_report(&self) -> Option<String> {
        self.sim().game_test_report.lock().unwrap().clone()
    }

    /// Один тик ожидающих площадок этого измерения.
    pub(crate) fn tick_game_tests(&self) {
        let pending = {
            let mut queued = self.sim().game_tests.lock().unwrap();
            std::mem::take(&mut *queued)
        };
        if pending.is_empty() {
            return;
        }
        let mut keep = Vec::new();
        for (origin, mut ticks_left, mut setup_left) in pending {
            if setup_left > 0 {
                setup_left -= 1;
                keep.push((origin, ticks_left, setup_left));
                continue;
            }
            match block_markers(self, origin) {
                Step::Pass => self.finish_game_test(true),
                Step::Fail => {
                    mark_failed(self, origin, true);
                    self.finish_game_test(false);
                }
                Step::Running => {
                    ticks_left -= 1;
                    if ticks_left <= 0 {
                        mark_failed(self, origin, true);
                        self.finish_game_test(false);
                    } else {
                        keep.push((origin, ticks_left, setup_left));
                    }
                }
            }
        }
        if !keep.is_empty() {
            self.sim().game_tests.lock().unwrap().extend(keep);
            self.mark_work();
        }
    }

    fn finish_game_test(&self, passed: bool) {
        let key = if passed {
            "commands.test.summary"
        } else {
            "commands.test.summary.failed"
        };
        *self.sim().game_test_report.lock().unwrap() = Some(key.to_owned());
        let value = translate(key, vec![json!(1)]);
        if let Ok(text) = serde_json::to_string(&value) {
            self.broadcast_json(&text);
        }
    }
}

fn finish(ran: i32, required_failed: i32, optional_failed: i32, running: bool) -> Outcome {
    if ran == 0 {
        return failed("commands.test.no_tests", Vec::new());
    }
    if required_failed > 0 {
        return failed("commands.test.summary.failed", vec![json!(required_failed)]);
    }
    if running {
        return Outcome::Feedback(translate("commands.test.run.running", Vec::new()));
    }
    let mut value = translate("commands.test.summary", vec![json!(ran)]);
    if optional_failed > 0
        && let Some(object) = value.as_object_mut()
    {
        object.insert(
            "extra".into(),
            json!([
                {"text": " "},
                translate(
                    "commands.test.summary.optional_failed",
                    vec![json!(optional_failed)],
                )
            ]),
        );
    }
    Outcome::Feedback(value)
}

fn place_structure(
    ctx: &Context<'_>,
    id: &str,
    origin: [i32; 3],
    rotation: Rotation,
) -> Result<(), Outcome> {
    let mut level = Live { plan: ctx.plan };
    match templates::place_template(
        &ctx.plan.survival.data_dir,
        &palette(ctx),
        id,
        &mut level,
        origin,
        rotation,
        Mirror::None,
        1.0,
        ctx.plan.active_seed(),
        false,
    ) {
        Ok(_) => Ok(()),
        Err(PlaceError::Missing(_)) => Err(failed(
            "commands.test.error.structure_not_found",
            vec![json!({"text": id})],
        )),
        Err(PlaceError::Strict) => Err(failed(
            "commands.test.error.structure_not_found",
            vec![json!({"text": id})],
        )),
    }
}

fn grid(origin: [i32; 3], index: usize, per_row: i32) -> [i32; 3] {
    let per_row = per_row.max(1) as usize;
    let column = (index % per_row) as i32;
    let row = (index / per_row) as i32;
    [
        origin[0].saturating_add(column.saturating_mul(MAX_AXIS + 1)),
        origin[1],
        origin[2].saturating_add(row.saturating_mul(MAX_AXIS + 1)),
    ]
}

fn rotate(base: Rotation, steps: i32) -> Rotation {
    let order = [
        Rotation::None,
        Rotation::Clockwise90,
        Rotation::Clockwise180,
        Rotation::CounterClockwise90,
    ];
    let start = order.iter().position(|r| *r == base).unwrap_or(0) as i32;
    order[start.wrapping_add(steps).rem_euclid(4) as usize]
}

fn pick(ctx: &Context<'_>, call: &Call<'_>, origin: [i32; 3], area: Area) -> Vec<Marker> {
    let all = markers(ctx.plan);
    match area {
        Area::That => {
            let Some(at) = look_at(ctx, call) else {
                return Vec::new();
            };
            containing(&all, at).into_iter().collect()
        }
        Area::These => all
            .into_iter()
            .filter(|m| chebyshev(m.pos, origin) <= THESE_RADIUS)
            .collect(),
        Area::Closest => all
            .into_iter()
            .filter(|m| chebyshev(m.pos, origin) <= CLOSEST_RADIUS)
            .min_by_key(|m| chebyshev(m.pos, origin))
            .into_iter()
            .collect(),
    }
}

fn containing(all: &[Marker], at: [i32; 3]) -> Option<Marker> {
    all.iter()
        .find(|m| inside(m, at))
        .or_else(|| all.iter().find(|m| m.pos == at))
        .cloned()
}

fn inside(marker: &Marker, at: [i32; 3]) -> bool {
    let [sx, sy, sz] = marker.size;
    at[0] >= marker.pos[0]
        && at[1] >= marker.pos[1]
        && at[2] >= marker.pos[2]
        && at[0] < marker.pos[0].saturating_add(sx.max(1))
        && at[1] < marker.pos[1].saturating_add(sy.max(1))
        && at[2] < marker.pos[2].saturating_add(sz.max(1))
}

fn look_at(ctx: &Context<'_>, call: &Call<'_>) -> Option<[i32; 3]> {
    let (pos, yaw, pitch) = if let Some(origin) = ctx.execution_origin() {
        origin
    } else if let Some(uuid) = call.source.uuid
        && let Some(pose) = ctx.pose(uuid)
    {
        pose
    } else {
        return None;
    };
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    ray(ctx.plan, eye, yaw, pitch)
}

fn ray(plan: &PlayPlan, eye: [f64; 3], yaw: f32, pitch: f32) -> Option<[i32; 3]> {
    let yaw = f64::from(yaw).to_radians();
    let pitch = f64::from(pitch).to_radians();
    let dir = [
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    ];
    let mut at = eye;
    let mut last = None;
    for _ in 0..160 {
        at[0] += dir[0] * 0.05;
        at[1] += dir[1] * 0.05;
        at[2] += dir[2] * 0.05;
        let block = [
            at[0].floor() as i32,
            at[1].floor() as i32,
            at[2].floor() as i32,
        ];
        if last == Some(block) {
            continue;
        }
        last = Some(block);
        let name = plan.block_name_at(block).unwrap_or_default();
        if name != "minecraft:air" && name != "minecraft:cave_air" && name != "minecraft:void_air" {
            return Some(block);
        }
    }
    None
}

fn markers(plan: &PlayPlan) -> Vec<Marker> {
    let world = plan.dim_state().edited.read().unwrap();
    let mut out = Vec::new();
    for column in world.values() {
        for (pos, be) in &column.0.block_entities {
            if be.id != MARKER {
                continue;
            }
            let test = PlayPlan::test_instance_test_id(&be.nbt);
            let size = PlayPlan::test_instance_size(&be.nbt).unwrap_or([1, 1, 1]);
            out.push(Marker {
                pos: *pos,
                test,
                size,
            });
        }
    }
    out
}

fn marker_failed(plan: &PlayPlan, pos: [i32; 3]) -> bool {
    plan.block_entity(pos)
        .and_then(|be| be.nbt.get("failed").and_then(Tag::as_i64))
        .is_some_and(|v| v != 0)
}

fn mark_failed(plan: &PlayPlan, pos: [i32; 3], failed_run: bool) {
    let Some(mut be) = plan.block_entity(pos) else {
        return;
    };
    if be.id != MARKER {
        return;
    }
    be.nbt
        .insert("failed".into(), Tag::Int(i32::from(failed_run)));
    plan.set_block_entity(pos, Some(be));
}

/// Имена тестов для подсказок.
pub(super) fn names(plan: &PlayPlan) -> Vec<String> {
    catalog(plan).into_iter().map(|test| test.id).collect()
}

fn catalog(plan: &PlayPlan) -> Vec<TestDef> {
    let mut out = Vec::new();
    for root in data_roots(plan) {
        let data = root.join("data");
        let Ok(namespaces) = std::fs::read_dir(&data) else {
            continue;
        };
        for ns in namespaces.flatten() {
            let name = ns.file_name();
            let Some(ns_name) = name.to_str() else {
                continue;
            };
            walk_instances(&ns.path().join("test_instance"), ns_name, "", &mut out);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

fn walk_instances(dir: &Path, ns: &str, prefix: &str, out: &mut Vec<TestDef>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            let next = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            walk_instances(&path, ns, &next, out);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let rel = if prefix.is_empty() {
            stem.to_owned()
        } else {
            format!("{prefix}/{stem}")
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        out.push(TestDef {
            id: format!("{ns}:{rel}"),
            structure: value
                .get("structure")
                .and_then(Value::as_str)
                .map(str::to_owned),
            function: value
                .get("function")
                .and_then(Value::as_str)
                .map(str::to_owned),
            required: value
                .get("required")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            manual_only: value
                .get("manual_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            rotation: value
                .get("rotation")
                .and_then(Value::as_str)
                .and_then(Rotation::parse)
                .unwrap_or(Rotation::None),
            max_ticks: value
                .get("max_ticks")
                .and_then(Value::as_i64)
                .unwrap_or(100)
                .clamp(0, i32::MAX as i64) as i32,
            setup_ticks: value
                .get("setup_ticks")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, i32::MAX as i64) as i32,
        });
    }
}

fn selector_match(pattern: &str, id: &str) -> bool {
    let pattern = resource_name(pattern);
    let id = resource_name(id);
    glob(pattern.as_bytes(), id.as_bytes())
}

fn is_glob(pattern: &str) -> bool {
    pattern.contains('*') || pattern.contains('?')
}

fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (Some((&head, rest)), Some((&cur, tail))) = (pattern.split_first(), text.split_first())
    else {
        return pattern.is_empty() && text.is_empty() || pattern == b"*";
    };
    match head {
        b'*' => glob(rest, text) || glob(pattern, tail),
        b'?' => glob(rest, tail),
        byte if byte == cur => glob(rest, tail),
        _ => false,
    }
}

fn data_roots(plan: &PlayPlan) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = plan.world_dir.as_deref() {
        let merged = dir.join(".chunkwake-datapack-data");
        if merged.is_dir() {
            roots.push(merged);
        }
    }
    roots.push(plan.survival.data_dir.clone());
    roots
}

fn optional_int(call: &Call<'_>, min: i32, max: i32) -> Result<Option<i32>, Outcome> {
    let mut input = call.t();
    let value = optional_after(&mut input, min, max)?;
    if input.word().is_some() {
        return Err(usage(USAGE));
    }
    Ok(value)
}

fn optional_after(input: &mut args::Input<'_>, min: i32, max: i32) -> Result<Option<i32>, Outcome> {
    let Some(token) = input.peek_word() else {
        return Ok(None);
    };
    if token.parse::<i32>().is_err() {
        return Ok(None);
    }
    match input.word().and_then(|t| args::int(t, min, max)) {
        Some(value) => Ok(Some(value)),
        None => Err(usage(USAGE)),
    }
}

fn optional_bool(input: &mut args::Input<'_>) -> Result<Option<bool>, Outcome> {
    let Some(token) = input.peek_word() else {
        return Ok(None);
    };
    if token != "true" && token != "false" {
        return Ok(None);
    }
    match input.word() {
        Some("true") => Ok(Some(true)),
        Some("false") => Ok(Some(false)),
        _ => Err(usage(USAGE)),
    }
}

fn outcome_failed(outcome: &super::dispatch::Outcome) -> bool {
    let value = match outcome {
        Outcome::Feedback(value) | Outcome::Broadcast(value) => value,
        Outcome::Silent => return false,
    };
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

fn counted(key: &str, count: i32) -> Outcome {
    Outcome::Feedback(translate(key, vec![json!(count)]))
}

fn block_at(pos: [f64; 3]) -> [i32; 3] {
    [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ]
}

fn chebyshev(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0])
        .abs()
        .max((a[1] - b[1]).abs())
        .max((a[2] - b[2]).abs())
}

fn palette(ctx: &Context<'_>) -> templates::Palette {
    templates::Palette::new(
        &ctx.plan.survival.data_dir,
        &ctx.plan.survival.block_states,
        &|n| ctx.plan.survival.placement.default_state(n),
    )
}

struct Live<'a> {
    plan: &'a PlayPlan,
}

impl Level for Live<'_> {
    fn min_y(&self) -> i32 {
        self.plan.min_y()
    }
    fn height(&self) -> i32 {
        self.plan.template().height() as i32
    }
    fn get(&self, x: i32, y: i32, z: i32) -> u32 {
        self.plan.block([x, y, z]).unwrap_or(0)
    }
    fn set(&mut self, x: i32, y: i32, z: i32, state: u32) {
        let _ = self.plan.place_block([x, y, z], state);
    }
    fn can_write(&self, x: i32, z: i32) -> bool {
        x.abs() < 30_000_000 && z.abs() < 30_000_000
    }
    fn surface(&self, _kind: Heightmap, x: i32, z: i32) -> i32 {
        let min = self.min_y();
        let mut y = min + self.height() - 1;
        while y >= min {
            let name = self
                .plan
                .block_name_at([x, y, z])
                .unwrap_or_else(|| "minecraft:air".into());
            if name != "minecraft:air"
                && name != "minecraft:cave_air"
                && name != "minecraft:void_air"
            {
                return y + 1;
            }
            y -= 1;
        }
        min
    }
    fn sea_level(&self) -> i32 {
        self.plan.login.spawn.sea_level
    }
    fn biome(&self, _x: i32, _y: i32, _z: i32) -> u32 {
        0
    }
    fn set_block_entity(&mut self, x: i32, y: i32, z: i32, id: &str, nbt: Compound) {
        self.plan.set_block_entity(
            [x, y, z],
            Some(BlockEntity {
                id: id.to_owned(),
                nbt,
            }),
        );
    }
    fn add_entity(&mut self, nbt: Compound) {
        self.plan.queue_structure_entities(vec![nbt]);
    }
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, resource_location, word};
    let any = || Parser::Integer(i32::MIN, i32::MAX);
    let times = || Parser::Integer(0, i32::MAX);
    let tests = || Parser::ResourceSelector("minecraft:test_instance");
    let repeat = |rotation: bool| -> Spec {
        let until = if rotation {
            Spec::arg_leaf("untilFailed", GAMEMASTERS, Parser::Bool, gametest).with_children(vec![
                Spec::arg_leaf(
                    "rotationSteps",
                    GAMEMASTERS,
                    Parser::Integer(0, 3),
                    gametest,
                )
                .with_children(vec![Spec::arg_leaf(
                    "testsPerRow",
                    GAMEMASTERS,
                    any(),
                    gametest,
                )]),
            ])
        } else {
            Spec::arg_leaf("untilFailed", GAMEMASTERS, Parser::Bool, gametest)
        };
        Spec::arg_leaf("numberOfTimes", GAMEMASTERS, times(), gametest).with_children(vec![until])
    };
    let near =
        |name: &str| Spec::leaf(name, GAMEMASTERS, gametest).with_children(vec![repeat(false)]);
    vec![Spec::group(
        "test",
        GAMEMASTERS,
        vec![
            Spec::leaf("clearall", GAMEMASTERS, gametest).with_children(vec![Spec::arg_leaf(
                "radius",
                GAMEMASTERS,
                any(),
                gametest,
            )]),
            Spec::leaf("clearthat", GAMEMASTERS, gametest),
            Spec::leaf("clearthese", GAMEMASTERS, gametest),
            Spec::group(
                "create",
                GAMEMASTERS,
                vec![
                    Spec::arg_leaf("id", GAMEMASTERS, resource_location(), gametest).with_children(
                        vec![
                            Spec::arg_leaf("width", GAMEMASTERS, any(), gametest).with_children(
                                vec![Spec::arg(
                                    "height",
                                    GAMEMASTERS,
                                    any(),
                                    vec![Spec::arg_leaf("depth", GAMEMASTERS, any(), gametest)],
                                )],
                            ),
                        ],
                    ),
                ],
            ),
            Spec::group(
                "locate",
                GAMEMASTERS,
                vec![Spec::arg_leaf("tests", GAMEMASTERS, tests(), gametest)],
            ),
            Spec::leaf("pos", GAMEMASTERS, gametest).with_children(vec![Spec::arg_leaf(
                "var",
                GAMEMASTERS,
                word(),
                gametest,
            )]),
            Spec::leaf("resetclosest", GAMEMASTERS, gametest),
            Spec::leaf("resetthat", GAMEMASTERS, gametest),
            Spec::leaf("resetthese", GAMEMASTERS, gametest),
            Spec::group(
                "run",
                GAMEMASTERS,
                vec![
                    Spec::arg_leaf("tests", GAMEMASTERS, tests(), gametest)
                        .with_children(vec![repeat(true)]),
                ],
            ),
            near("runclosest"),
            Spec::exec(
                "runfailed",
                GAMEMASTERS,
                gametest,
                vec![
                    repeat(true),
                    Spec::arg_leaf("onlyRequiredTests", GAMEMASTERS, Parser::Bool, gametest)
                        .with_children(vec![repeat(true)]),
                ],
            ),
            Spec::group(
                "runmultiple",
                GAMEMASTERS,
                vec![
                    Spec::arg_leaf("tests", GAMEMASTERS, tests(), gametest).with_children(vec![
                        Spec::arg_leaf("amount", GAMEMASTERS, any(), gametest),
                    ]),
                ],
            ),
            near("runthat"),
            near("runthese"),
            Spec::leaf("stop", GAMEMASTERS, gametest),
            Spec::group(
                "verify",
                GAMEMASTERS,
                vec![Spec::arg_leaf("tests", GAMEMASTERS, tests(), gametest)],
            ),
        ],
    )]
}

#[cfg(test)]
mod tests {
    use super::glob;

    #[test]
    fn selector_star_matches_a_test_id() {
        assert!(glob(b"minecraft:*", b"minecraft:demo"));
        assert!(glob(b"minecraft:de?o", b"minecraft:demo"));
        assert!(!glob(b"minecraft:other", b"minecraft:demo"));
    }
}
